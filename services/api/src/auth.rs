//! Authentication.
//!
//! Two providers behind one contract:
//! - `local` (default this build): email/password with Argon2id hashes in the
//!   local store, HS256 JWTs signed with a server-only secret. Clearly a
//!   development provider; passwords are never stored in plaintext anywhere.
//! - `firebase`: clients authenticate with Firebase Authentication; this API
//!   verifies the Firebase ID token (RS256) against Google's public JWKS and
//!   checks `aud`/`iss`/`exp` at `POST /auth/session` only, then issues its
//!   own server session. Firebase tokens are never accepted directly on
//!   normal endpoints. Role comes from the server-side user record.
//!   Firebase Admin credentials never ship in desktop/admin clients.
//!
//! Server sessions (both modes): 15-minute HS256 access JWTs carrying
//! `sid`/`jti`/`auth_version`, plus an opaque 32-byte refresh token whose
//! SHA-256 hash only is stored server-side. Sessions expire absolutely
//! after 12 hours; refresh rotates the token and reuse of a rotated-out
//! token revokes the session. Legacy 12-hour tokens without `sid` are
//! rejected. Browser clients receive the refresh token as an HttpOnly
//! cookie; native/Tauri clients receive it in the JSON body.

use crate::models::Role;
use argon2::password_hash::{
    rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString,
};
use argon2::Argon2;
use jsonwebtoken::{
    decode, decode_header, Algorithm, DecodingKey, EncodingKey, Header, Validation,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::RwLock;

pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| e.to_string())
}

pub fn verify_password(password: &str, phc: &str) -> bool {
    match PasswordHash::new(phc) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

pub const PASSWORD_MAX_LEN: usize = 128;

pub fn password_issues(password: &str) -> Vec<&'static str> {
    let mut issues = Vec::new();
    if password.len() < 10 {
        issues.push("at least 10 characters");
    }
    if password.len() > PASSWORD_MAX_LEN {
        issues.push("at most 128 characters");
    }
    if !password.chars().any(|c| c.is_ascii_lowercase()) {
        issues.push("a lowercase letter");
    }
    if !password.chars().any(|c| c.is_ascii_uppercase()) {
        issues.push("an uppercase letter");
    }
    if !password.chars().any(|c| c.is_ascii_digit()) {
        issues.push("a number");
    }
    issues
}

pub fn valid_email(email: &str) -> bool {
    let email = email.trim();
    let mut parts = email.split('@');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(local), Some(domain), None) => {
            !local.is_empty()
                && domain.contains('.')
                && !domain.starts_with('.')
                && !domain.ends_with('.')
                && !email.contains(char::is_whitespace)
        }
        _ => false,
    }
}

pub const ACCESS_TOKEN_TTL_SECS: i64 = 900;
pub const SESSION_TTL_SECS: i64 = 12 * 3600;
pub const REFRESH_COOKIE_NAME: &str = "tetherlab_refresh";
/// Separate cookie for the admin web app so desktop and admin sessions in
/// the same browser never overwrite each other.
pub const ADMIN_REFRESH_COOKIE_NAME: &str = "tetherlab_admin_refresh";
/// One-time double-submit challenge cookie for unauthenticated Google web
/// login (Phase 6E). HttpOnly, Path=/auth, short Max-Age; the matching
/// value must be presented in the `x-tetherlab-google-challenge` header.
pub const GOOGLE_CHALLENGE_COOKIE_NAME: &str = "tetherlab_google_challenge";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: String,
    pub email: String,
    #[serde(default)]
    pub email_verified: bool,
    pub role: String,
    pub iss: String,
    pub iat: i64,
    pub exp: i64,
    /// Server session id. Absent on legacy tokens, which are rejected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jti: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_version: Option<u64>,
}

/// How the client stores its refresh token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientType {
    Browser,
    AdminBrowser,
    Native,
    Tauri,
}
impl ClientType {
    /// Absent means `native` (backwards compatibility); unknown is an error.
    pub fn parse(value: Option<&str>) -> Result<ClientType, String> {
        match value {
            None | Some("native") => Ok(ClientType::Native),
            Some("browser") => Ok(ClientType::Browser),
            Some("admin-browser") => Ok(ClientType::AdminBrowser),
            Some("tauri") => Ok(ClientType::Tauri),
            Some(other) => Err(format!("unknown client_type '{other}'")),
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            ClientType::Browser => "browser",
            ClientType::AdminBrowser => "admin-browser",
            ClientType::Native => "native",
            ClientType::Tauri => "tauri",
        }
    }
    pub fn from_stored(value: &str) -> ClientType {
        match value {
            "browser" => ClientType::Browser,
            "admin-browser" => ClientType::AdminBrowser,
            "tauri" => ClientType::Tauri,
            _ => ClientType::Native,
        }
    }
    /// Cookie-backed clients never receive the refresh token in JSON.
    pub fn is_cookie(&self) -> bool {
        matches!(self, ClientType::Browser | ClientType::AdminBrowser)
    }
    /// Refresh cookie name for cookie-backed clients.
    pub fn cookie_name(&self) -> Option<&'static str> {
        match self {
            ClientType::Browser => Some(REFRESH_COOKIE_NAME),
            ClientType::AdminBrowser => Some(ADMIN_REFRESH_COOKIE_NAME),
            ClientType::Native | ClientType::Tauri => None,
        }
    }
}

/// 32 bytes of OS randomness, base64url-encoded (refresh/reset tokens).
pub fn random_opaque_token() -> String {
    use base64::Engine;
    use rand::RngCore;
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// SHA-256 hex of an opaque token; only this is ever stored.
pub fn hash_opaque_token(token: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// Cryptographically verified Firebase claims (signature checked by
/// `verify_firebase_token` before this shape is trusted). `role` custom
/// claims are deliberately not read: role comes from the server record.
#[derive(Clone, Debug, Deserialize)]
pub struct FirebaseClaims {
    pub sub: String,
    pub email: Option<String>,
    pub email_verified: Option<bool>,
    pub aud: String,
    pub iss: String,
    pub iat: i64,
    pub exp: i64,
}

/// Fail-closed claim checks beyond signature verification. Identity is the
/// immutable `sub`; an unverified (or missing) email can never bind or
/// create an account.
pub fn validate_firebase_claims(
    claims: &FirebaseClaims,
    project: &str,
    now: i64,
) -> Result<Claims, String> {
    if claims.sub.trim().is_empty() {
        return Err("token has no subject".into());
    }
    if claims.aud != project {
        return Err("token audience mismatch".into());
    }
    if claims.iss != format!("https://securetoken.google.com/{project}") {
        return Err("token issuer mismatch".into());
    }
    if claims.exp <= now {
        return Err("token expired".into());
    }
    if claims.iat > now + 300 {
        return Err("token issued in the future".into());
    }
    let email = claims
        .email
        .as_deref()
        .map(|e| e.trim().to_lowercase())
        .filter(|e| valid_email(e))
        .ok_or("token has no valid email")?;
    if claims.email_verified != Some(true) {
        return Err("email is not verified".into());
    }
    Ok(Claims {
        sub: claims.sub.clone(),
        email,
        email_verified: true,
        role: "user".to_string(),
        iss: claims.iss.clone(),
        iat: claims.iat,
        exp: claims.exp,
        sid: None,
        jti: None,
        auth_version: None,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CookieConfig {
    pub secure: bool,
    pub same_site: String, // strict | lax | none
    pub domain: Option<String>,
}

pub struct AuthConfig {
    pub mode: String, // local | firebase
    /// development | test | production (unset = production, fail-closed;
    /// development/test must be explicit).
    pub env: String,
    pub jwt_secret: String,
    pub firebase_project_id: Option<String>,
    pub cookie: CookieConfig,
    pub cors_origins: Vec<String>,
    pub trusted_proxy: bool,
    /// Test-only reset-token delivery adapter opt-in (still gated by
    /// build type and TETHERLAB_ENV=test at the route).
    pub test_reset_delivery: bool,
    /// Google sign-in config (Phase 6E). Disabled by default; client IDs
    /// are public identifiers, never secrets.
    pub google: crate::google::GoogleConfig,
    /// Google ID-token verifier (JWKS-backed; injectable in tests).
    pub google_verifier: std::sync::Arc<crate::google::GoogleVerifier>,
    /// Desktop authorization-code exchanger (Phase 6E). Production
    /// posts to Google's fixed token endpoint with the server-held
    /// desktop client secret; injectable in tests.
    pub google_token_exchanger: std::sync::Arc<dyn crate::google::GoogleTokenExchanger>,
    jwks_cache: RwLock<HashMap<String, (String, String)>>, // kid -> (n, e)
}

pub fn parse_env(value: Option<&str>) -> Result<String, String> {
    match value {
        // Fail closed: an unset environment is production, never a
        // permissive development default.
        None => Ok("production".to_string()),
        Some("development") | Some("test") | Some("production") => Ok(value.unwrap().to_string()),
        Some(other) => Err(format!(
            "unknown TETHERLAB_ENV '{other}'; refusing to start"
        )),
    }
}

/// Cookie configuration, fail-closed:
/// - TETHERLAB_COOKIE_SECURE true|false; default true in production,
///   false only in development/test; explicit false in production fails.
/// - TETHERLAB_COOKIE_SAMESITE strict|lax|none (default lax);
///   `none` requires Secure.
/// - TETHERLAB_COOKIE_DOMAIN optional bare hostname (no scheme/path/port).
pub fn parse_cookie_config(
    env: &str,
    secure: Option<&str>,
    same_site: Option<&str>,
    domain: Option<&str>,
) -> Result<CookieConfig, String> {
    let secure = match secure {
        None => env == "production",
        Some("true") => true,
        Some("false") => {
            if env == "production" {
                return Err("TETHERLAB_COOKIE_SECURE=false is not allowed in production".into());
            }
            false
        }
        Some(other) => {
            return Err(format!(
                "TETHERLAB_COOKIE_SECURE must be true or false, got '{other}'"
            ))
        }
    };
    let same_site = match same_site {
        None => "lax".to_string(),
        Some("strict") | Some("lax") | Some("none") => same_site.unwrap().to_string(),
        Some(other) => {
            return Err(format!(
                "TETHERLAB_COOKIE_SAMESITE must be strict, lax or none, got '{other}'"
            ))
        }
    };
    if same_site == "none" && !secure {
        return Err("TETHERLAB_COOKIE_SAMESITE=none requires Secure cookies".into());
    }
    let domain = match domain {
        None => None,
        Some(raw) => {
            let value = raw.trim();
            let host = value.strip_prefix('.').unwrap_or(value);
            let valid = !host.is_empty()
                && host.len() <= 253
                && !value.contains("://")
                && !value.contains('/')
                && !value.contains(':')
                && !value.contains(char::is_whitespace)
                && host.split('.').all(|label| {
                    !label.is_empty()
                        && label.len() <= 63
                        && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                        && !label.starts_with('-')
                        && !label.ends_with('-')
                });
            if !valid {
                return Err(format!(
                    "TETHERLAB_COOKIE_DOMAIN must be a bare hostname, got '{raw}'"
                ));
            }
            Some(value.to_string())
        }
    };
    Ok(CookieConfig {
        secure,
        same_site,
        domain,
    })
}

pub const DEFAULT_CORS_ORIGINS: &str = "http://127.0.0.1:5173,http://127.0.0.1:5174,http://localhost:5173,http://localhost:5174,tauri://localhost,http://tauri.localhost,https://tauri.localhost";

/// Strict CORS origin list: every entry must be a bare origin
/// (scheme://host[:port], or tauri://localhost); `*`, paths, credentials
/// and empty entries fail startup. Unset means the localhost defaults in
/// development/test only; in production unset is an empty allowlist
/// (fail closed — no browser origin is trusted until configured).
pub fn parse_cors_origins(value: Option<&str>, env: &str) -> Result<Vec<String>, String> {
    let raw = match value {
        Some(raw) => raw,
        None if matches!(env, "development" | "test") => DEFAULT_CORS_ORIGINS,
        None => return Ok(Vec::new()),
    };
    let mut origins = Vec::new();
    for entry in raw.split(',') {
        let origin = entry.trim();
        if origin.is_empty() {
            return Err("CORS_ORIGINS contains an empty entry".into());
        }
        if origin == "*" {
            return Err("CORS_ORIGINS must not contain '*' (credentials are enabled)".into());
        }
        let valid = match origin.split_once("://") {
            Some((scheme, rest)) => {
                matches!(scheme, "http" | "https" | "tauri")
                    && !rest.is_empty()
                    && !rest.contains('/')
                    && !rest.contains('@')
                    && !rest.contains(char::is_whitespace)
                    && match rest.rsplit_once(':') {
                        Some((host, port)) => !host.is_empty() && port.parse::<u16>().is_ok(),
                        None => true,
                    }
            }
            None => false,
        };
        if !valid {
            return Err(format!(
                "CORS_ORIGINS entry '{origin}' is not a bare origin"
            ));
        }
        origins.push(origin.to_string());
    }
    if origins.is_empty() {
        return Err("CORS_ORIGINS must not be empty".into());
    }
    Ok(origins)
}

pub fn parse_port(value: Option<&str>) -> Result<u16, String> {
    match value {
        None => Ok(8787),
        Some(raw) => raw
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .ok_or_else(|| format!("PORT must be a valid TCP port, got '{raw}'")),
    }
}

fn parse_bool_flag(name: &str, value: Option<&str>) -> Result<bool, String> {
    match value {
        None | Some("0") => Ok(false),
        Some("1") => Ok(true),
        Some(other) => Err(format!("{name} must be 0 or 1, got '{other}'")),
    }
}

/// Exact-match auth mode; unknown values fail closed instead of silently
/// falling back to local auth.
pub fn parse_auth_mode(value: Option<&str>) -> Result<String, String> {
    match value {
        None => Ok("local".to_string()),
        Some("local") => Ok("local".to_string()),
        Some("firebase") => Ok("firebase".to_string()),
        Some(other) => Err(format!("unknown AUTH_MODE '{other}'; refusing to start")),
    }
}

/// Resolve the JWT signing secret, fail-closed:
/// - A provided secret must be at least 32 characters in every environment.
/// - Production requires an explicitly provided secret; a secret file is
///   never generated or read there.
/// - Development/test only: fall back to a generated secret persisted next
///   to the data file (never in the repo) so local sessions survive
///   restarts.
pub fn resolve_jwt_secret(
    env: &str,
    provided: Option<&str>,
    data_dir: &std::path::Path,
) -> Result<String, String> {
    if let Some(secret) = provided {
        let secret = secret.trim();
        if secret.len() < 32 {
            return Err("JWT_SECRET must be at least 32 characters; refusing to start".into());
        }
        return Ok(secret.to_string());
    }
    if env == "production" {
        return Err(
            "JWT_SECRET is required in production (at least 32 characters); refusing to start"
                .into(),
        );
    }
    let path = data_dir.join(".jwt-secret");
    if let Ok(existing) = std::fs::read_to_string(&path) {
        if existing.trim().len() >= 32 {
            return Ok(existing.trim().to_string());
        }
    }
    Ok(generate_and_store_secret(data_dir, &path))
}

fn generate_and_store_secret(data_dir: &std::path::Path, path: &std::path::Path) -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 48];
    rand::rng().fill_bytes(&mut bytes);
    let secret = hex::encode(bytes);
    let _ = std::fs::create_dir_all(data_dir);
    let _ = std::fs::write(path, &secret);
    secret
}

impl AuthConfig {
    pub fn from_env(data_dir: &std::path::Path) -> Self {
        fn fail<T>(result: Result<T, String>) -> T {
            match result {
                Ok(v) => v,
                Err(e) => {
                    tracing::error!("{e}");
                    std::process::exit(2);
                }
            }
        }
        let mode = fail(parse_auth_mode(std::env::var("AUTH_MODE").ok().as_deref()));
        let env = fail(parse_env(std::env::var("TETHERLAB_ENV").ok().as_deref()));
        let cookie = fail(parse_cookie_config(
            &env,
            std::env::var("TETHERLAB_COOKIE_SECURE").ok().as_deref(),
            std::env::var("TETHERLAB_COOKIE_SAMESITE").ok().as_deref(),
            std::env::var("TETHERLAB_COOKIE_DOMAIN").ok().as_deref(),
        ));
        let cors_origins = fail(parse_cors_origins(
            std::env::var("CORS_ORIGINS").ok().as_deref(),
            &env,
        ));
        let trusted_proxy = fail(parse_bool_flag(
            "TRUSTED_PROXY",
            std::env::var("TRUSTED_PROXY").ok().as_deref(),
        ));
        let test_reset_delivery = fail(parse_bool_flag(
            "TETHERLAB_TEST_RESET_DELIVERY",
            std::env::var("TETHERLAB_TEST_RESET_DELIVERY")
                .ok()
                .as_deref(),
        ));
        let firebase_project_id = std::env::var("FIREBASE_PROJECT_ID")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        if mode == "firebase" && firebase_project_id.is_none() {
            tracing::error!(
                "AUTH_MODE=firebase requires a non-empty FIREBASE_PROJECT_ID; refusing to start"
            );
            std::process::exit(2);
        }
        // GOOGLE_DESKTOP_CLIENT_SECRET is server-only: it is read here,
        // held in memory, and used solely for the desktop code exchange
        // with Google. It is never logged or sent to any client.
        let google = fail(crate::google::parse_google_config(
            std::env::var("GOOGLE_LOGIN_ENABLED").ok().as_deref(),
            std::env::var("GOOGLE_WEB_CLIENT_ID").ok().as_deref(),
            std::env::var("GOOGLE_DESKTOP_CLIENT_ID").ok().as_deref(),
            std::env::var("GOOGLE_DESKTOP_CLIENT_SECRET")
                .ok()
                .as_deref(),
        ));
        let jwt_secret = fail(resolve_jwt_secret(
            &env,
            std::env::var("JWT_SECRET").ok().as_deref(),
            data_dir,
        ));
        Self {
            mode,
            env,
            jwt_secret,
            firebase_project_id,
            cookie,
            cors_origins,
            trusted_proxy,
            test_reset_delivery,
            google,
            google_verifier: std::sync::Arc::new(crate::google::GoogleVerifier::production()),
            google_token_exchanger: std::sync::Arc::new(
                crate::google::HttpGoogleTokenExchanger::production(),
            ),
            jwks_cache: RwLock::new(HashMap::new()),
        }
    }

    /// Test-only config with injectable Google settings, verifier and
    /// desktop code exchanger.
    #[cfg(test)]
    pub fn for_test_with_exchanger(
        google: crate::google::GoogleConfig,
        google_verifier: std::sync::Arc<crate::google::GoogleVerifier>,
        google_token_exchanger: std::sync::Arc<dyn crate::google::GoogleTokenExchanger>,
    ) -> Self {
        Self {
            mode: "local".into(),
            env: "test".into(),
            jwt_secret: "t".repeat(48),
            firebase_project_id: None,
            cookie: parse_cookie_config("test", None, None, None).unwrap(),
            cors_origins: parse_cors_origins(None, "test").unwrap(),
            trusted_proxy: false,
            test_reset_delivery: false,
            google,
            google_verifier,
            google_token_exchanger,
            jwks_cache: RwLock::new(HashMap::new()),
        }
    }

    fn same_site_attr(&self) -> &'static str {
        match self.cookie.same_site.as_str() {
            "strict" => "Strict",
            "none" => "None",
            _ => "Lax",
        }
    }

    /// Set-Cookie value for a refresh cookie (HttpOnly, scoped to /auth so
    /// it is only sent to auth endpoints). `name` selects the per-app
    /// cookie (desktop `tetherlab_refresh`, admin
    /// `tetherlab_admin_refresh`).
    pub fn refresh_cookie_named(
        &self,
        name: &str,
        refresh_token: &str,
        max_age_secs: i64,
    ) -> String {
        let mut cookie = format!(
            "{name}={refresh_token}; HttpOnly; Path=/auth; SameSite={}; Max-Age={}",
            self.same_site_attr(),
            max_age_secs.max(0)
        );
        if self.cookie.secure {
            cookie.push_str("; Secure");
        }
        if let Some(domain) = &self.cookie.domain {
            cookie.push_str(&format!("; Domain={domain}"));
        }
        cookie
    }

    pub fn clear_refresh_cookie_named(&self, name: &str) -> String {
        self.refresh_cookie_named(name, "", 0)
    }

    /// Issue a 15-minute access JWT bound to a server session.
    pub fn issue_access_token(
        &self,
        user_id: &str,
        email: &str,
        role: &Role,
        session_id: &str,
        auth_version: u64,
    ) -> Result<String, String> {
        let now = chrono::Utc::now().timestamp();
        let claims = Claims {
            sub: user_id.to_string(),
            email: email.to_string(),
            email_verified: false,
            role: role.as_str().to_string(),
            iss: "tetherlab-local".to_string(),
            iat: now,
            exp: now + ACCESS_TOKEN_TTL_SECS,
            sid: Some(session_id.to_string()),
            jti: Some(uuid::Uuid::new_v4().to_string()),
            auth_version: Some(auth_version),
        };
        jsonwebtoken::encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(self.jwt_secret.as_bytes()),
        )
        .map_err(|e| e.to_string())
    }

    /// Verify a server access JWT (both auth modes). Legacy tokens without
    /// `sid`/`jti`/`auth_version` are rejected; session state itself is
    /// checked against the store by the caller.
    pub fn verify_access_token(&self, token: &str) -> Result<Claims, String> {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.set_issuer(&["tetherlab-local"]);
        validation.validate_exp = true;
        validation.required_spec_claims = ["sub", "iss", "exp", "iat"]
            .iter()
            .map(|c| c.to_string())
            .collect();
        let claims = decode::<Claims>(
            token,
            &DecodingKey::from_secret(self.jwt_secret.as_bytes()),
            &validation,
        )
        .map(|d| d.claims)
        .map_err(|e| e.to_string())?;
        if claims.sid.as_deref().unwrap_or("").is_empty()
            || claims.jti.as_deref().unwrap_or("").is_empty()
            || claims.auth_version.is_none()
        {
            return Err("legacy token without session binding".into());
        }
        Ok(claims)
    }

    /// Verify a Firebase ID token against Google's JWKS.
    /// https://firebase.google.com/docs/auth/admin/verify-id-tokens
    pub async fn verify_firebase_token(&self, token: &str) -> Result<Claims, String> {
        let project = self
            .firebase_project_id
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .ok_or("FIREBASE_PROJECT_ID is not configured on the server")?;
        let header = decode_header(token).map_err(|e| e.to_string())?;
        if header.alg != Algorithm::RS256 {
            return Err("unexpected token algorithm".into());
        }
        let kid = header.kid.ok_or("token has no kid")?;
        let (n, e) = self.firebase_key(&kid).await?;
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_audience(&[project]);
        validation.set_issuer(&[format!("https://securetoken.google.com/{project}")]);
        validation.validate_exp = true;
        validation.required_spec_claims = ["sub", "iss", "aud", "exp", "iat"]
            .iter()
            .map(|c| c.to_string())
            .collect();
        let data = decode::<FirebaseClaims>(
            token,
            &DecodingKey::from_rsa_components(&n, &e).map_err(|err| err.to_string())?,
            &validation,
        )
        .map_err(|err| err.to_string())?;
        validate_firebase_claims(&data.claims, project, chrono::Utc::now().timestamp())
    }

    async fn firebase_key(&self, kid: &str) -> Result<(String, String), String> {
        if let Some(pair) = self.jwks_cache.read().unwrap().get(kid) {
            return Ok(pair.clone());
        }
        // Official Firebase key source: x509 certificate map (kid -> PEM),
        // NOT a JWKS. https://firebase.google.com/docs/auth/admin/verify-id-tokens
        // Note: manual verification does not check revocation/disabled users;
        // that requires Admin SDK/REST with a service account.
        let url = "https://www.googleapis.com/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com";
        let body: serde_json::Value = reqwest::get(url)
            .await
            .map_err(|e| e.to_string())?
            .json()
            .await
            .map_err(|e| e.to_string())?;
        let certs = body.as_object().ok_or("malformed x509 key map")?;
        let mut cache = self.jwks_cache.write().unwrap();
        for (k, pem) in certs {
            if let Some(pem) = pem.as_str() {
                if let Ok(pair) = rsa_components_from_cert_pem(pem) {
                    cache.insert(k.clone(), pair);
                }
            }
        }
        cache
            .get(kid)
            .cloned()
            .ok_or_else(|| "signing key not found".to_string())
    }
}

/// Bounded sliding-window rate limiter. Deterministic: callers pass `now`
/// (unix seconds). Entries older than the window are pruned. At capacity a
/// new key is rejected (fail closed) rather than evicting an unexpired
/// counter, so flooding with fresh keys cannot reset someone else's limit.
/// There is no permanent lockout: limits only span the window.
/// Test-only reference implementation of the window semantics. The
/// production limiter is DB-backed (`Database::rate_check_many`, Phase 6D)
/// so limits are shared across processes on the same host.
#[cfg(test)]
pub struct RateLimiter {
    entries: HashMap<String, Vec<i64>>,
    cap: usize,
}

#[cfg(test)]
impl RateLimiter {
    pub fn new(cap: usize) -> Self {
        Self {
            entries: HashMap::new(),
            cap: cap.max(1),
        }
    }

    fn prune_key(&mut self, key: &str, window_secs: i64, now: i64) {
        if let Some(stamps) = self.entries.get_mut(key) {
            stamps.retain(|t| now - *t < window_secs);
            if stamps.is_empty() {
                self.entries.remove(key);
            }
        }
    }

    /// Drop entries whose stamps have all left the window. Unexpired
    /// counters are never evicted to make room.
    fn prune_expired(&mut self, window_secs: i64, now: i64) {
        self.entries
            .retain(|_, stamps| stamps.iter().any(|t| now - *t < window_secs));
    }

    /// Atomically check-and-record against several (key, limit) pairs over
    /// a 60-second window. If any limit is exceeded, or a new key would
    /// exceed the capacity with only unexpired counters present, nothing
    /// is recorded and the call fails closed.
    pub fn check_many(&mut self, checks: &[(&str, u32)], now: i64) -> bool {
        self.check_many_window(checks, 60, now)
    }

    pub fn check_many_window(
        &mut self,
        checks: &[(&str, u32)],
        window_secs: i64,
        now: i64,
    ) -> bool {
        for (key, limit) in checks {
            self.prune_key(key, window_secs, now);
            let used = self.entries.get(*key).map(|v| v.len() as u32).unwrap_or(0);
            if used >= *limit {
                return false;
            }
        }
        let mut new_keys: Vec<&str> = Vec::new();
        for (key, _) in checks {
            if !self.entries.contains_key(*key) && !new_keys.contains(key) {
                new_keys.push(key);
            }
        }
        if self.entries.len() + new_keys.len() > self.cap {
            self.prune_expired(window_secs, now);
            if self.entries.len() + new_keys.len() > self.cap {
                return false;
            }
        }
        for (key, _) in checks {
            self.entries.entry(key.to_string()).or_default().push(now);
        }
        true
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Extract RSA (modulus, exponent) as base64url from an x509 certificate PEM
/// by walking the DER structure to SubjectPublicKeyInfo. Minimal ASN.1 TLV
/// reader; rejects anything unexpected instead of guessing.
pub fn rsa_components_from_cert_pem(pem: &str) -> Result<(String, String), String> {
    use base64::Engine;
    let b64: String = pem
        .lines()
        .filter(|l| !l.starts_with("-----"))
        .collect::<Vec<_>>()
        .join("");
    let der = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| e.to_string())?;
    // Certificate ::= SEQUENCE { tbsCertificate SEQUENCE { ... } }
    let (_, cert_body) = read_tlv(&der)?;
    let (_, tbs_body) = read_tlv(cert_body)?;
    // tbs children: [0] version (optional), serial, signature, issuer,
    // validity, subject, subjectPublicKeyInfo
    let mut rest = tbs_body;
    let mut children = Vec::new();
    while !rest.is_empty() {
        let (tag, body, next) = read_tlv_full(rest)?;
        children.push((tag, body));
        rest = next;
    }
    let spki_index = if children.first().map(|(t, _)| *t) == Some(0xa0) {
        6
    } else {
        5
    };
    let spki = children
        .get(spki_index)
        .ok_or("certificate has no subjectPublicKeyInfo")?
        .1;
    // SPKI ::= SEQUENCE { algorithm SEQUENCE, subjectPublicKey BIT STRING }
    let mut rest = spki;
    let mut spki_children = Vec::new();
    while !rest.is_empty() {
        let (tag, body, next) = read_tlv_full(rest)?;
        spki_children.push((tag, body));
        rest = next;
    }
    let bit_string = spki_children
        .get(1)
        .filter(|(t, _)| *t == 0x03)
        .ok_or("SPKI has no BIT STRING")?
        .1;
    if bit_string.first() != Some(&0) {
        return Err("unexpected BIT STRING padding".into());
    }
    // RSAPublicKey ::= SEQUENCE { modulus INTEGER, publicExponent INTEGER }
    let (_, rsa_body) = read_tlv(&bit_string[1..])?;
    let mut rest = rsa_body;
    let mut ints = Vec::new();
    while !rest.is_empty() {
        let (tag, body, next) = read_tlv_full(rest)?;
        if tag != 0x02 {
            return Err("RSAPublicKey contains a non-INTEGER".into());
        }
        ints.push(body);
        rest = next;
    }
    if ints.len() != 2 {
        return Err("RSAPublicKey must have modulus and exponent".into());
    }
    let encode = |bytes: &[u8]| {
        let trimmed = match bytes.iter().position(|b| *b != 0) {
            Some(i) => &bytes[i..],
            None => bytes,
        };
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(trimmed)
    };
    Ok((encode(ints[0]), encode(ints[1])))
}

fn read_tlv(input: &[u8]) -> Result<(u8, &[u8]), String> {
    let (tag, body, _) = read_tlv_full(input)?;
    Ok((tag, body))
}

fn read_tlv_full(input: &[u8]) -> Result<(u8, &[u8], &[u8]), String> {
    if input.len() < 2 {
        return Err("truncated DER".into());
    }
    let tag = input[0];
    let first_len = input[1];
    let (len, header) = if first_len & 0x80 == 0 {
        (first_len as usize, 2)
    } else {
        let n = (first_len & 0x7f) as usize;
        if n == 0 || n > 4 || input.len() < 2 + n {
            return Err("unsupported DER length".into());
        }
        let mut len = 0usize;
        for i in 0..n {
            len = (len << 8) | input[2 + i] as usize;
        }
        (len, 2 + n)
    };
    if input.len() < header + len {
        return Err("truncated DER body".into());
    }
    Ok((tag, &input[header..header + len], &input[header + len..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_hash_roundtrip() {
        let hash = hash_password("Correct-Horse-1").unwrap();
        assert!(verify_password("Correct-Horse-1", &hash));
        assert!(!verify_password("wrong-password", &hash));
        assert!(!hash.contains("Correct-Horse-1"));
    }

    #[test]
    fn x509_rsa_extraction_matches_openssl() {
        // Self-signed RSA-2048 test cert; openssl modulus B1DC2CD8...E7AD, e=65537.
        let pem = "-----BEGIN CERTIFICATE-----\nMIIDEzCCAfugAwIBAgIUdVwwyzYAYsSqf0glmgTVjnRYnvUwDQYJKoZIhvcNAQEL\nBQAwGTEXMBUGA1UEAwwOdGV0aGVybGFiLXRlc3QwHhcNMjYxMjE1MTUzNjE2WhcN\nMjYxMjE2MTUzNjE2WjAZMRcwFQYDVQQDDA50ZXRoZXJsYWItdGVzdDCCASIwDQYJ\nKoZIhvcNAQEBBQADggEPADCCAQoCggEBALHcLNj/WaPZ1h29Ngp6z02rYZ+KVDEp\nMSLPy+x5UIn66Zl5Gp0GKoVflImST0k2lwUntJBJx+vuIcYhLdAthrdC9Y/k8qil\n5ZzhKi3qGGC7PdFyAsdR8rVygVSn/rOw/EwazDaKhFYc9ztOSbQULYZuMgClhODc\nhtfBvkWIGMZaJ2jcihRCXv3KVw0HKTO07HrHeA+gi8Ljad2RWHKWK7FXIpZYFmIo\ni4oSK4ef5zEBS5fxBWFdwCVHb6gE7OVtgzNXiRQGvzwxna5HMovy9Fu4gdnqCkEy\nyonWvtryi+V0aRuMP76GxoiTwOgJqrTauR9SWhlcHYQm8u4CXMHq560CAwEAAaNT\nMFEwHQYDVR0OBBYEFHuvY3gk8PUN3jcZDXvRLIU7/5B/MB8GA1UdIwQYMBaAFHuv\nY3gk8PUN3jcZDXvRLIU7/5B/MA8GA1UdEwEB/wQFMAMBAf8wDQYJKoZIhvcNAQEL\nBQADggEBABycto4H6cjb7ytXNTFJOgn3YT/TFQrH0WuxWhW504kpNiR8BOenILB1\nhe9rRiNxMlM4ASQys4V8aYfj9iU1cIWENlI4YKAA+yZ86lUREraBIZA9HWJLHrPT\n4WpT4HrW2E6Faxgmtc89m+60v891J/LT1Qs5PnBw5U9VEESwiR++eOGtw5iyyFJ+\nhgVJwR5Lh+iqdAzZ2bvc2jeVG17/cxRzx5ahEKZSTaEJrPfu0aCbB+nBusGuwG/0\nLTVkG0InvY3MUvSX+s3MqFrfrpPWE/LKriTfVklSZR26rK4kyHEJ5Q66KV1HFCQr\nw8roHoFfHsuCYGoTwxzHn2QdUYEvSa4=\n-----END CERTIFICATE-----";
        let (n, e) = rsa_components_from_cert_pem(pem).unwrap();
        use base64::Engine;
        let modulus = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(n)
            .unwrap();
        assert_eq!(hex::encode(&modulus[..4]), "b1dc2cd8");
        assert_eq!(hex::encode(&modulus[modulus.len() - 2..]), "e7ad");
        assert_eq!(e, "AQAB"); // 65537
    }

    #[test]
    fn auth_mode_fails_closed() {
        assert_eq!(parse_auth_mode(None).unwrap(), "local");
        assert_eq!(parse_auth_mode(Some("firebase")).unwrap(), "firebase");
        assert!(parse_auth_mode(Some("Firebase")).is_err());
        assert!(parse_auth_mode(Some("local ")).is_err());
        assert!(parse_auth_mode(Some("")).is_err());
    }

    #[test]
    fn password_policy() {
        assert!(password_issues("LongEnough1").is_empty());
        assert!(!password_issues("short").is_empty());
        // 128 is the maximum; 129 is rejected even if otherwise strong.
        let max_ok = format!("Aa1{}", "x".repeat(125));
        assert_eq!(max_ok.len(), 128);
        assert!(password_issues(&max_ok).is_empty());
        let too_long = format!("Aa1{}", "x".repeat(126));
        assert_eq!(too_long.len(), 129);
        assert!(password_issues(&too_long).iter().any(|i| i.contains("128")));
    }

    #[test]
    fn email_validation() {
        assert!(valid_email("a@b.co"));
        assert!(!valid_email("nope"));
        assert!(!valid_email("a@b"));
    }

    fn fb_claims() -> FirebaseClaims {
        FirebaseClaims {
            sub: "uid-123".into(),
            email: Some("User@Example.com".into()),
            email_verified: Some(true),
            aud: "proj".into(),
            iss: "https://securetoken.google.com/proj".into(),
            iat: 1_000,
            exp: 2_000,
        }
    }

    #[test]
    fn firebase_claims_verified_identity_accepted() {
        let c = validate_firebase_claims(&fb_claims(), "proj", 1_500).unwrap();
        assert_eq!(c.sub, "uid-123");
        assert_eq!(c.email, "user@example.com");
        assert!(c.email_verified);
        assert_eq!(c.role, "user");
    }

    #[test]
    fn firebase_claims_reject_unverified_missing_and_mismatched() {
        let mut c = fb_claims();
        c.email_verified = Some(false);
        assert!(validate_firebase_claims(&c, "proj", 1_500).is_err());
        c.email_verified = None;
        assert!(validate_firebase_claims(&c, "proj", 1_500).is_err());
        let mut c = fb_claims();
        c.email = None;
        assert!(validate_firebase_claims(&c, "proj", 1_500).is_err());
        let mut c = fb_claims();
        c.sub = "  ".into();
        assert!(validate_firebase_claims(&c, "proj", 1_500).is_err());
        let mut c = fb_claims();
        c.aud = "other".into();
        assert!(validate_firebase_claims(&c, "proj", 1_500).is_err());
        let mut c = fb_claims();
        c.iss = "https://securetoken.google.com/other".into();
        assert!(validate_firebase_claims(&c, "proj", 1_500).is_err());
        assert!(validate_firebase_claims(&fb_claims(), "proj", 2_000).is_err());
        assert!(validate_firebase_claims(&fb_claims(), "wrong", 1_500).is_err());
    }

    #[tokio::test]
    async fn firebase_missing_config_and_bad_alg_fail_closed() {
        let cfg = AuthConfig {
            mode: "firebase".into(),
            env: "test".into(),
            jwt_secret: "x".repeat(32),
            firebase_project_id: None,
            cookie: parse_cookie_config("test", None, None, None).unwrap(),
            cors_origins: parse_cors_origins(None, "test").unwrap(),
            trusted_proxy: false,
            test_reset_delivery: false,
            google: crate::google::GoogleConfig::default(),
            google_verifier: std::sync::Arc::new(crate::google::GoogleVerifier::production()),
            google_token_exchanger: std::sync::Arc::new(
                crate::google::HttpGoogleTokenExchanger::production(),
            ),
            jwks_cache: RwLock::new(HashMap::new()),
        };
        assert!(cfg.verify_firebase_token("a.b.c").await.is_err());
        let cfg = AuthConfig {
            firebase_project_id: Some("proj".into()),
            ..cfg
        };
        // Malformed token: rejected before any network/key fetch.
        assert!(cfg.verify_firebase_token("not-a-jwt").await.is_err());
    }

    #[test]
    fn env_and_cookie_config_fail_closed() {
        assert_eq!(parse_env(None).unwrap(), "production");
        assert_eq!(parse_env(Some("production")).unwrap(), "production");
        assert!(parse_env(Some("staging")).is_err());
        assert!(parse_env(Some("")).is_err());
        // Secure default: on in production, off only in dev/test.
        assert!(
            parse_cookie_config("production", None, None, None)
                .unwrap()
                .secure
        );
        assert!(
            !parse_cookie_config("development", None, None, None)
                .unwrap()
                .secure
        );
        assert!(
            !parse_cookie_config("test", Some("false"), None, None)
                .unwrap()
                .secure
        );
        assert!(parse_cookie_config("production", Some("false"), None, None).is_err());
        assert!(parse_cookie_config("development", Some("yes"), None, None).is_err());
        // SameSite.
        assert_eq!(
            parse_cookie_config("test", None, None, None)
                .unwrap()
                .same_site,
            "lax"
        );
        assert!(parse_cookie_config("test", None, Some("none"), None).is_err());
        assert!(parse_cookie_config("test", Some("true"), Some("none"), None).is_ok());
        assert!(parse_cookie_config("production", None, Some("none"), None).is_ok());
        assert!(parse_cookie_config("test", None, Some("Strict"), None).is_err());
        // Domain: bare hostname only.
        assert!(parse_cookie_config("test", None, None, Some("example.com")).is_ok());
        assert!(parse_cookie_config("test", None, None, Some(".example.com")).is_ok());
        for bad in [
            "https://example.com",
            "example.com/path",
            "example.com:8443",
            "exa mple.com",
            "",
            "-bad.com",
        ] {
            assert!(
                parse_cookie_config("test", None, None, Some(bad)).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn cors_and_port_parsing_strict() {
        // Unset: localhost defaults only in development/test, empty
        // (fail closed) in production.
        assert!(parse_cors_origins(None, "development").unwrap().len() >= 7);
        assert!(parse_cors_origins(None, "test").unwrap().len() >= 7);
        assert!(parse_cors_origins(None, "production").unwrap().is_empty());
        assert_eq!(
            parse_cors_origins(
                Some("https://app.example.com, tauri://localhost"),
                "production"
            )
            .unwrap()
            .len(),
            2
        );
        for bad in [
            "*",
            "https://example.com/path",
            "example.com",
            "https://",
            "https://a.com,,https://b.com",
            "ftp://a.com",
            "https://user@a.com",
            "https://a.com:notaport",
        ] {
            assert!(
                parse_cors_origins(Some(bad), "production").is_err(),
                "{bad}"
            );
        }
        assert_eq!(parse_port(None).unwrap(), 8787);
        assert_eq!(parse_port(Some("9000")).unwrap(), 9000);
        for bad in ["", "0", "65536", "abc", "-1"] {
            assert!(parse_port(Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn client_type_parsing() {
        assert_eq!(ClientType::parse(None).unwrap(), ClientType::Native);
        assert_eq!(
            ClientType::parse(Some("browser")).unwrap(),
            ClientType::Browser
        );
        assert_eq!(ClientType::parse(Some("tauri")).unwrap(), ClientType::Tauri);
        assert_eq!(
            ClientType::parse(Some("admin-browser")).unwrap(),
            ClientType::AdminBrowser
        );
        assert_eq!(ClientType::AdminBrowser.as_str(), "admin-browser");
        assert_eq!(
            ClientType::from_stored("admin-browser"),
            ClientType::AdminBrowser
        );
        assert!(ClientType::Browser.is_cookie());
        assert!(ClientType::AdminBrowser.is_cookie());
        assert!(!ClientType::Native.is_cookie());
        assert!(!ClientType::Tauri.is_cookie());
        assert_eq!(ClientType::Browser.cookie_name(), Some("tetherlab_refresh"));
        assert_eq!(
            ClientType::AdminBrowser.cookie_name(),
            Some("tetherlab_admin_refresh")
        );
        assert_eq!(ClientType::Native.cookie_name(), None);
        assert!(ClientType::parse(Some("mobile")).is_err());
        assert!(ClientType::parse(Some("")).is_err());
    }

    #[test]
    fn opaque_tokens_are_random_and_hashed() {
        let a = random_opaque_token();
        let b = random_opaque_token();
        assert_ne!(a, b);
        assert_eq!(a.len(), 43); // 32 bytes base64url, no padding
        assert_eq!(hash_opaque_token(&a).len(), 64);
        assert_ne!(hash_opaque_token(&a), hash_opaque_token(&b));
        assert!(!hash_opaque_token(&a).contains(&a));
    }

    #[test]
    fn access_token_carries_session_and_legacy_rejected() {
        let cfg = AuthConfig {
            mode: "local".into(),
            env: "test".into(),
            jwt_secret: "x".repeat(48),
            firebase_project_id: None,
            cookie: parse_cookie_config("test", None, None, None).unwrap(),
            cors_origins: parse_cors_origins(None, "test").unwrap(),
            trusted_proxy: false,
            test_reset_delivery: false,
            google: crate::google::GoogleConfig::default(),
            google_verifier: std::sync::Arc::new(crate::google::GoogleVerifier::production()),
            google_token_exchanger: std::sync::Arc::new(
                crate::google::HttpGoogleTokenExchanger::production(),
            ),
            jwks_cache: RwLock::new(HashMap::new()),
        };
        let token = cfg
            .issue_access_token("u1", "a@example.com", &Role::Admin, "sid-1", 3)
            .unwrap();
        let claims = cfg.verify_access_token(&token).unwrap();
        assert_eq!(claims.sid.as_deref(), Some("sid-1"));
        assert_eq!(claims.auth_version, Some(3));
        assert!(claims.jti.is_some());
        assert_eq!(claims.exp - claims.iat, ACCESS_TOKEN_TTL_SECS);
        // Legacy 12h token without sid: same secret/issuer, still rejected.
        let now = chrono::Utc::now().timestamp();
        let legacy = Claims {
            sub: "u1".into(),
            email: "a@example.com".into(),
            email_verified: false,
            role: "admin".into(),
            iss: "tetherlab-local".into(),
            iat: now,
            exp: now + 12 * 3600,
            sid: None,
            jti: None,
            auth_version: None,
        };
        let legacy_token = jsonwebtoken::encode(
            &Header::new(Algorithm::HS256),
            &legacy,
            &EncodingKey::from_secret(cfg.jwt_secret.as_bytes()),
        )
        .unwrap();
        assert!(cfg.verify_access_token(&legacy_token).is_err());
        // Cookie shape.
        let cookie = cfg.refresh_cookie_named(REFRESH_COOKIE_NAME, "tok", SESSION_TTL_SECS);
        assert!(cookie.contains("tetherlab_refresh=tok"));
        assert!(cookie.contains("HttpOnly"));
        assert!(cookie.contains("Path=/auth"));
        assert!(cookie.contains("SameSite=Lax"));
        assert!(cookie.contains("Max-Age=43200"));
        assert!(cfg
            .clear_refresh_cookie_named(REFRESH_COOKIE_NAME)
            .contains("Max-Age=0"));
        let admin_cookie =
            cfg.refresh_cookie_named(ADMIN_REFRESH_COOKIE_NAME, "tok", SESSION_TTL_SECS);
        assert!(admin_cookie.contains("tetherlab_admin_refresh=tok"));
        assert!(admin_cookie.contains("HttpOnly"));
        assert!(cfg
            .clear_refresh_cookie_named(ADMIN_REFRESH_COOKIE_NAME)
            .contains("tetherlab_admin_refresh=;"));
    }

    #[test]
    fn rate_limiter_window_and_atomic_multi_key() {
        let mut rl = RateLimiter::new(100);
        for i in 0..3 {
            assert!(rl.check_many(&[("a", 3), ("ip", 10)], 1_000 + i));
        }
        // Fourth exceeds account limit; IP counter must not be consumed.
        assert!(!rl.check_many(&[("a", 3), ("ip", 10)], 1_003));
        assert!(rl.check_many(&[("b", 3), ("ip", 10)], 1_004));
        // Window slides: after 60s the oldest stamps expire, no lockout.
        assert!(rl.check_many(&[("a", 3), ("ip", 10)], 1_061));
        assert!(rl.check_many(&[("a", 3), ("ip", 10)], 1_200));
    }

    #[test]
    fn rate_limiter_is_bounded_and_never_evicts_unexpired() {
        let mut rl = RateLimiter::new(5);
        for i in 0..5 {
            assert!(rl.check_many(&[(format!("k{i}").as_str(), 10)], 2_000));
        }
        assert_eq!(rl.len(), 5);
        // At cap with only unexpired counters, a new key fails closed
        // instead of evicting someone else's counter.
        assert!(!rl.check_many(&[("fresh", 10)], 2_001));
        assert_eq!(rl.len(), 5);
        // Existing keys still work at cap.
        assert!(rl.check_many(&[("k0", 10)], 2_001));
        // A multi-key check mixing an existing and a new key at cap is
        // rejected atomically: the existing counter is not consumed.
        let mut rl = RateLimiter::new(2);
        assert!(rl.check_many(&[("a", 2)], 3_000));
        assert!(rl.check_many(&[("b", 2)], 3_000));
        assert!(!rl.check_many(&[("a", 2), ("c", 2)], 3_001));
        assert!(rl.check_many(&[("a", 2)], 3_002));
        assert!(!rl.check_many(&[("a", 2)], 3_003));
        // Once counters expire, new keys are admitted again.
        assert!(rl.check_many(&[("c", 2)], 3_000 + 61));
        assert!(rl.len() <= 2);
    }

    #[test]
    fn jwt_secret_fail_closed_in_production() {
        let dir = std::env::temp_dir().join(format!("tetherlab-jwt-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        // Production: missing or short secret refuses; no file generated.
        assert!(resolve_jwt_secret("production", None, &dir).is_err());
        assert!(resolve_jwt_secret("production", Some("short"), &dir).is_err());
        assert!(resolve_jwt_secret("production", Some(""), &dir).is_err());
        assert!(!dir.join(".jwt-secret").exists());
        let provided = "p".repeat(32);
        assert_eq!(
            resolve_jwt_secret("production", Some(&provided), &dir).unwrap(),
            provided
        );
        // Short provided secrets fail in every environment.
        assert!(resolve_jwt_secret("development", Some("short"), &dir).is_err());
        assert!(resolve_jwt_secret("test", Some("short"), &dir).is_err());
        // Development/test only: generated file secret, stable on re-read.
        let generated = resolve_jwt_secret("development", None, &dir).unwrap();
        assert!(generated.len() >= 32);
        assert!(dir.join(".jwt-secret").exists());
        assert_eq!(resolve_jwt_secret("test", None, &dir).unwrap(), generated);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
