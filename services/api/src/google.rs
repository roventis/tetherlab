//! Google sign-in (Phase 6E): ID-token verification against Google's JWKS.
//!
//! Verification is RS256-only against `https://www.googleapis.com/oauth2/v3/certs`
//! with an in-memory cache (TTL from `Cache-Control: max-age`, capped) and a
//! refresh when an unknown `kid` appears (key rotation). Claims are checked
//! fail-closed: issuer is one of Google's two fixed issuers, audience is
//! exactly the configured client ID for the client type, `azp` (when
//! present) equals the audience, expiry/issued-at are sane, `nonce` matches
//! when the flow supplied one, email is present and verified, and `sub` is
//! non-empty. Role/admin claims are never read: role comes from the
//! server-side user record only. Tokens are never logged.
//!
//! The JWKS source is injectable (`JwksProvider`) so tests use local RSA
//! keys; the test double is `#[cfg(test)]`-only and cannot ship.
//!
//! Desktop code exchange (also Phase 6E): the native app runs the
//! system-browser OAuth + PKCE flow and sends the resulting authorization
//! code to this server, which exchanges it at Google's token endpoint
//! using the desktop client secret held only in server configuration
//! (`GOOGLE_DESKTOP_CLIENT_SECRET`). The secret therefore never ships in
//! the native executable. Only the returned `id_token` is kept (Google
//! access/refresh tokens are discarded unread beyond JSON shape) and it
//! is verified exactly like a directly presented desktop ID token. The
//! token endpoint is injectable (`GoogleTokenExchanger`) so tests use a
//! `#[cfg(test)]`-only double; production always targets Google's fixed
//! HTTPS endpoint and there is no environment override for it. Codes,
//! verifiers, secrets and tokens are never logged, and Google error
//! bodies are never read into errors or logs.

use crate::auth::valid_email;
use futures_util::future::BoxFuture;
use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

pub const GOOGLE_JWKS_URL: &str = "https://www.googleapis.com/oauth2/v3/certs";
/// Fixed Google OAuth token endpoint for the desktop code exchange.
/// Deliberately not configurable: a configurable endpoint would be a
/// secret-exfiltration vector.
pub const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const TOKEN_EXCHANGE_TIMEOUT: Duration = Duration::from_secs(10);
/// Token-endpoint success bodies larger than this are rejected.
const MAX_TOKEN_RESPONSE_BYTES: usize = 64 * 1024;
pub const GOOGLE_ISSUERS: [&str; 2] = ["https://accounts.google.com", "accounts.google.com"];
/// ID tokens larger than this are rejected before any parsing work.
pub const MAX_ID_TOKEN_BYTES: usize = 16 * 1024;
const JWKS_FETCH_TIMEOUT: Duration = Duration::from_secs(5);
const JWKS_MIN_REFETCH_INTERVAL: Duration = Duration::from_secs(30);
const CLOCK_SKEW_SECS: i64 = 300;

#[derive(Clone, Default, PartialEq, Eq)]
pub struct GoogleConfig {
    pub enabled: bool,
    pub web_client_id: Option<String>,
    pub desktop_client_id: Option<String>,
    /// Desktop OAuth client secret, server-side only
    /// (`GOOGLE_DESKTOP_CLIENT_SECRET`). Never sent to any client, never
    /// in public config, never logged (see the redacting `Debug` impl).
    /// `None` disables only the desktop code-exchange endpoint; every
    /// other Google flow is unaffected.
    pub desktop_client_secret: Option<String>,
}

impl std::fmt::Debug for GoogleConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleConfig")
            .field("enabled", &self.enabled)
            .field("web_client_id", &self.web_client_id)
            .field("desktop_client_id", &self.desktop_client_id)
            .field(
                "desktop_client_secret",
                &self.desktop_client_secret.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

impl GoogleConfig {
    /// Login is usable only when explicitly enabled AND at least one
    /// client ID is configured (per-endpoint checks require the specific
    /// client ID for that flow).
    pub fn login_enabled(&self) -> bool {
        self.enabled && (self.web_client_id.is_some() || self.desktop_client_id.is_some())
    }

    /// Server-side desktop code exchange is usable only when Google
    /// login is enabled, the desktop client ID is configured, and the
    /// server holds the desktop client secret.
    pub fn desktop_exchange_enabled(&self) -> bool {
        self.enabled && self.desktop_client_id.is_some() && self.desktop_client_secret.is_some()
    }
}

fn parse_client_id(name: &str, value: Option<&str>) -> Result<Option<String>, String> {
    let Some(raw) = value else { return Ok(None) };
    let value = raw.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let valid = value.len() <= 255
        && value.ends_with(".apps.googleusercontent.com")
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if !valid {
        return Err(format!(
            "{name} is not a valid Google OAuth client ID; refusing to start"
        ));
    }
    Ok(Some(value.to_string()))
}

/// Desktop client secret shape check. Unset/blank = `None` (exchange
/// endpoint returns 503; other flows unaffected). A present but
/// malformed value refuses startup, consistent with client-ID parsing,
/// instead of failing every exchange at runtime. The value itself is
/// never echoed in the error.
fn parse_desktop_client_secret(value: Option<&str>) -> Result<Option<String>, String> {
    let Some(raw) = value else { return Ok(None) };
    let value = raw.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let valid = (8..=255).contains(&value.len())
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !valid {
        return Err("GOOGLE_DESKTOP_CLIENT_SECRET is malformed; refusing to start".to_string());
    }
    Ok(Some(value.to_string()))
}

/// Fail-closed Google config parsing, consistent with `AuthConfig` style:
/// - `GOOGLE_LOGIN_ENABLED`: unset/false/0 = disabled (default),
///   true/1 = enabled, anything else refuses startup.
/// - Client IDs are public identifiers (never secrets); a malformed ID
///   refuses startup instead of silently disabling or mis-audiencing.
/// - Enabled with no client ID at all refuses startup (the owner asked
///   for login but configured nothing usable). Enabled with only one of
///   web/desktop is allowed; the unconfigured flow returns 503.
/// - `GOOGLE_DESKTOP_CLIENT_SECRET` is server-only. Missing/blank is
///   allowed (only the desktop code-exchange endpoint returns 503);
///   malformed refuses startup without echoing the value.
pub fn parse_google_config(
    enabled: Option<&str>,
    web_client_id: Option<&str>,
    desktop_client_id: Option<&str>,
    desktop_client_secret: Option<&str>,
) -> Result<GoogleConfig, String> {
    let enabled = match enabled {
        None | Some("false") | Some("0") => false,
        Some("true") | Some("1") => true,
        Some(other) => {
            return Err(format!(
                "GOOGLE_LOGIN_ENABLED must be true or false, got '{other}'; refusing to start"
            ))
        }
    };
    let config = GoogleConfig {
        enabled,
        web_client_id: parse_client_id("GOOGLE_WEB_CLIENT_ID", web_client_id)?,
        desktop_client_id: parse_client_id("GOOGLE_DESKTOP_CLIENT_ID", desktop_client_id)?,
        desktop_client_secret: parse_desktop_client_secret(desktop_client_secret)?,
    };
    if config.enabled && config.web_client_id.is_none() && config.desktop_client_id.is_none() {
        return Err(
            "GOOGLE_LOGIN_ENABLED=true requires GOOGLE_WEB_CLIENT_ID and/or \
             GOOGLE_DESKTOP_CLIENT_ID; refusing to start"
                .into(),
        );
    }
    Ok(config)
}

/// One RSA signing key from a JWKS document (base64url modulus/exponent).
#[derive(Clone, Debug)]
pub struct JwksKey {
    pub kid: String,
    pub n: String,
    pub e: String,
}

pub struct JwksDocument {
    pub keys: Vec<JwksKey>,
    pub max_age: Duration,
}

/// Source of Google signing keys. Production fetches the real JWKS over
/// HTTPS; tests inject local keys. Implementations must not log tokens
/// (they never see them).
pub trait JwksProvider: Send + Sync {
    fn fetch(&self) -> BoxFuture<'_, Result<JwksDocument, String>>;
}

pub struct HttpJwksProvider {
    client: reqwest::Client,
}

impl HttpJwksProvider {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(JWKS_FETCH_TIMEOUT)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { client }
    }
}

impl Default for HttpJwksProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Deserialize)]
struct JwksWire {
    keys: Vec<JwkWire>,
}
#[derive(Deserialize)]
struct JwkWire {
    kid: Option<String>,
    kty: Option<String>,
    alg: Option<String>,
    #[serde(rename = "use")]
    use_: Option<String>,
    n: Option<String>,
    e: Option<String>,
}

fn parse_max_age(cache_control: Option<&str>) -> Duration {
    let secs = cache_control
        .and_then(|value| {
            value.split(',').find_map(|part| {
                part.trim()
                    .strip_prefix("max-age=")
                    .and_then(|v| v.trim().parse::<u64>().ok())
            })
        })
        .unwrap_or(3600);
    Duration::from_secs(secs.clamp(60, 86_400))
}

impl JwksProvider for HttpJwksProvider {
    fn fetch(&self) -> BoxFuture<'_, Result<JwksDocument, String>> {
        Box::pin(async move {
            let response = self
                .client
                .get(GOOGLE_JWKS_URL)
                .send()
                .await
                .map_err(|e| format!("JWKS fetch failed: {e}"))?;
            if !response.status().is_success() {
                return Err(format!("JWKS fetch failed: HTTP {}", response.status()));
            }
            let max_age = parse_max_age(
                response
                    .headers()
                    .get(reqwest::header::CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok()),
            );
            let wire: JwksWire = response
                .json()
                .await
                .map_err(|e| format!("JWKS document malformed: {e}"))?;
            let keys = wire
                .keys
                .into_iter()
                .filter(|k| {
                    k.kty.as_deref() == Some("RSA")
                        && k.alg.as_deref().map(|a| a == "RS256").unwrap_or(true)
                        && k.use_.as_deref().map(|u| u == "sig").unwrap_or(true)
                })
                .filter_map(|k| match (k.kid, k.n, k.e) {
                    (Some(kid), Some(n), Some(e))
                        if !kid.is_empty() && !n.is_empty() && !e.is_empty() =>
                    {
                        Some(JwksKey { kid, n, e })
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            if keys.is_empty() {
                return Err("JWKS document contains no usable RSA keys".into());
            }
            Ok(JwksDocument { keys, max_age })
        })
    }
}

/// Why verification failed. `Unavailable` (signing keys could not be
/// obtained) maps to 503 fail-closed; `Invalid` maps to 401.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GoogleVerifyError {
    Invalid(String),
    Unavailable(String),
}

impl std::fmt::Display for GoogleVerifyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GoogleVerifyError::Invalid(m) | GoogleVerifyError::Unavailable(m) => write!(f, "{m}"),
        }
    }
}

fn invalid(message: impl Into<String>) -> GoogleVerifyError {
    GoogleVerifyError::Invalid(message.into())
}

/// Verified Google identity. Only these fields are trusted, and only after
/// signature + claim validation. No role/admin information exists here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoogleIdentity {
    pub subject: String,
    pub email: String,
    pub email_verified: bool,
    pub name: Option<String>,
}

#[derive(Deserialize)]
struct GoogleClaims {
    sub: Option<String>,
    email: Option<String>,
    email_verified: Option<serde_json::Value>,
    name: Option<String>,
    aud: Option<String>,
    azp: Option<String>,
    iss: Option<String>,
    iat: Option<i64>,
    exp: Option<i64>,
    nonce: Option<String>,
}

struct KeyCache {
    keys: HashMap<String, (String, String)>, // kid -> (n, e)
    fetched_at: Option<Instant>,
    ttl: Duration,
    last_attempt: Option<Instant>,
    last_attempt_ok: bool,
}

pub struct GoogleVerifier {
    provider: Arc<dyn JwksProvider>,
    cache: RwLock<KeyCache>,
    fetch_lock: tokio::sync::Mutex<()>,
    /// Observable for tests/monitoring: number of JWKS fetches performed.
    pub fetch_count: AtomicUsize,
}

impl GoogleVerifier {
    pub fn new(provider: Arc<dyn JwksProvider>) -> Self {
        Self {
            provider,
            cache: RwLock::new(KeyCache {
                keys: HashMap::new(),
                fetched_at: None,
                ttl: Duration::from_secs(3600),
                last_attempt: None,
                last_attempt_ok: false,
            }),
            fetch_lock: tokio::sync::Mutex::new(()),
            fetch_count: AtomicUsize::new(0),
        }
    }

    pub fn production() -> Self {
        Self::new(Arc::new(HttpJwksProvider::new()))
    }

    async fn signing_key(&self, kid: &str) -> Result<(String, String), GoogleVerifyError> {
        {
            let cache = self.cache.read().unwrap();
            if let Some(pair) = cache.keys.get(kid) {
                let fresh = cache
                    .fetched_at
                    .map(|at| at.elapsed() < cache.ttl)
                    .unwrap_or(false);
                if fresh {
                    return Ok(pair.clone());
                }
            }
        }
        // Cache miss, unknown kid (possible rotation) or stale cache:
        // refresh once, serialized so concurrent logins share one fetch.
        let _guard = self.fetch_lock.lock().await;
        let (cached, may_fetch, last_ok) = {
            let cache = self.cache.read().unwrap();
            let fresh = cache
                .fetched_at
                .map(|at| at.elapsed() < cache.ttl)
                .unwrap_or(false);
            if fresh {
                if let Some(pair) = cache.keys.get(kid) {
                    return Ok(pair.clone());
                }
            }
            let may_fetch = cache
                .last_attempt
                .map(|at| at.elapsed() >= JWKS_MIN_REFETCH_INTERVAL)
                .unwrap_or(true);
            (
                cache.keys.get(kid).cloned(),
                may_fetch,
                cache.last_attempt_ok,
            )
        };
        if !may_fetch {
            // Recent fetch already answered this: a known kid is usable
            // (stale cache), an unknown kid after a successful fetch is
            // invalid, and after a failed fetch keys are unavailable.
            return match (cached, last_ok) {
                (Some(pair), _) => Ok(pair),
                (None, true) => Err(invalid("unknown signing key")),
                (None, false) => Err(GoogleVerifyError::Unavailable(
                    "Google signing keys unavailable".into(),
                )),
            };
        }
        self.fetch_count.fetch_add(1, Ordering::SeqCst);
        match self.provider.fetch().await {
            Ok(document) => {
                let mut cache = self.cache.write().unwrap();
                cache.keys = document
                    .keys
                    .into_iter()
                    .map(|k| (k.kid, (k.n, k.e)))
                    .collect();
                cache.fetched_at = Some(Instant::now());
                cache.ttl = document.max_age;
                cache.last_attempt = Some(Instant::now());
                cache.last_attempt_ok = true;
                cache
                    .keys
                    .get(kid)
                    .cloned()
                    .ok_or_else(|| invalid("unknown signing key"))
            }
            Err(detail) => {
                {
                    let mut cache = self.cache.write().unwrap();
                    cache.last_attempt = Some(Instant::now());
                    cache.last_attempt_ok = false;
                }
                // A previously cached key for this kid still verifies
                // signatures; only an unknown kid is unavailable.
                match cached {
                    Some(pair) => Ok(pair),
                    None => Err(GoogleVerifyError::Unavailable(format!(
                        "Google signing keys unavailable: {detail}"
                    ))),
                }
            }
        }
    }

    /// Verify a Google ID token for exactly `expected_audience` (the
    /// configured client ID for this client type). When `expected_nonce`
    /// is supplied the token must carry the same nonce.
    pub async fn verify(
        &self,
        token: &str,
        expected_audience: &str,
        expected_nonce: Option<&str>,
    ) -> Result<GoogleIdentity, GoogleVerifyError> {
        self.verify_at(
            token,
            expected_audience,
            expected_nonce,
            chrono::Utc::now().timestamp(),
        )
        .await
    }

    async fn verify_at(
        &self,
        token: &str,
        expected_audience: &str,
        expected_nonce: Option<&str>,
        now: i64,
    ) -> Result<GoogleIdentity, GoogleVerifyError> {
        if token.len() > MAX_ID_TOKEN_BYTES {
            return Err(invalid("ID token too large"));
        }
        if token.trim().is_empty() || token.matches('.').count() != 2 {
            return Err(invalid("malformed ID token"));
        }
        let header = decode_header(token).map_err(|_| invalid("malformed ID token"))?;
        if header.alg != Algorithm::RS256 {
            return Err(invalid("unexpected token algorithm"));
        }
        let kid = header
            .kid
            .filter(|k| !k.trim().is_empty())
            .ok_or_else(|| invalid("ID token has no kid"))?;
        let (n, e) = self.signing_key(&kid).await?;
        let decoding_key = DecodingKey::from_rsa_components(&n, &e)
            .map_err(|_| invalid("unusable signing key"))?;
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_audience(&[expected_audience]);
        validation.set_issuer(&GOOGLE_ISSUERS);
        validation.validate_exp = true;
        validation.leeway = 60;
        validation.required_spec_claims = ["sub", "iss", "aud", "exp", "iat"]
            .iter()
            .map(|c| c.to_string())
            .collect();
        // Signature, iss, aud and exp are verified by jsonwebtoken here;
        // the remaining claim checks below are explicit and fail-closed.
        // Note: jsonwebtoken validates exp against the real clock, so
        // `now` below only gates the iat/lifetime sanity checks.
        let claims = decode::<GoogleClaims>(token, &decoding_key, &validation)
            .map(|data| data.claims)
            .map_err(|_| invalid("ID token verification failed"))?;
        validate_claims(&claims, expected_audience, expected_nonce, now)
    }
}

fn validate_claims(
    claims: &GoogleClaims,
    expected_audience: &str,
    expected_nonce: Option<&str>,
    now: i64,
) -> Result<GoogleIdentity, GoogleVerifyError> {
    let subject = claims
        .sub
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 255)
        .ok_or_else(|| invalid("ID token has no subject"))?
        .to_string();
    if claims.aud.as_deref() != Some(expected_audience) {
        return Err(invalid("ID token audience mismatch"));
    }
    if let Some(azp) = claims.azp.as_deref() {
        if azp != expected_audience {
            return Err(invalid("ID token authorized party mismatch"));
        }
    }
    match claims.iss.as_deref() {
        Some(iss) if GOOGLE_ISSUERS.contains(&iss) => {}
        _ => return Err(invalid("ID token issuer mismatch")),
    }
    let (iat, exp) = match (claims.iat, claims.exp) {
        (Some(iat), Some(exp)) => (iat, exp),
        _ => return Err(invalid("ID token missing iat/exp")),
    };
    if exp <= now {
        return Err(invalid("ID token expired"));
    }
    if iat > now + CLOCK_SKEW_SECS {
        return Err(invalid("ID token issued in the future"));
    }
    if exp <= iat || exp - iat > 2 * 3600 {
        return Err(invalid("ID token lifetime is not sane"));
    }
    if let Some(expected) = expected_nonce {
        if claims.nonce.as_deref() != Some(expected) {
            return Err(invalid("ID token nonce mismatch"));
        }
    }
    let email = claims
        .email
        .as_deref()
        .map(|e| e.trim().to_lowercase())
        .filter(|e| valid_email(e))
        .ok_or_else(|| invalid("ID token has no valid email"))?;
    // Google sends a JSON boolean; some older tokens send the string
    // "true". Anything else (false, missing, other types) is unverified.
    let email_verified = match &claims.email_verified {
        Some(serde_json::Value::Bool(true)) => true,
        Some(serde_json::Value::String(s)) if s == "true" => true,
        _ => false,
    };
    if !email_verified {
        return Err(invalid("Google email is not verified"));
    }
    let name = claims
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty() && n.len() <= 120)
        .map(str::to_string);
    Ok(GoogleIdentity {
        subject,
        email,
        email_verified,
        name,
    })
}

/* ---------------- desktop code exchange ---------------- */

/// One desktop authorization-code exchange. Carries the server-held
/// client secret, so it deliberately has no `Debug` impl and must never
/// be logged.
pub struct DesktopExchangeRequest {
    pub code: String,
    pub code_verifier: String,
    pub redirect_uri: String,
    pub client_id: String,
    pub client_secret: String,
}

/// Why a code exchange failed. Payload-free on purpose: Google's error
/// body (which can echo request details) is never read into an error,
/// a log line, or a client response. `Invalid` (Google rejected the
/// code/verifier/redirect/client) maps to 401; `Unavailable`
/// (transport failure, timeout, Google 5xx/429, malformed success
/// body) maps to 503.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoogleTokenError {
    Invalid,
    Unavailable,
}

/// Source of the desktop code exchange. Production posts to Google's
/// fixed token endpoint; tests inject a `#[cfg(test)]`-only double.
/// Returns only the ID token: Google access/refresh tokens are
/// discarded by the implementation, never returned or stored.
pub trait GoogleTokenExchanger: Send + Sync {
    fn exchange(
        &self,
        request: DesktopExchangeRequest,
    ) -> BoxFuture<'_, Result<String, GoogleTokenError>>;
}

pub struct HttpGoogleTokenExchanger {
    client: reqwest::Client,
    endpoint: String,
}

impl HttpGoogleTokenExchanger {
    pub fn production() -> Self {
        Self::with_endpoint(GOOGLE_TOKEN_URL.to_string())
    }

    fn with_endpoint(endpoint: String) -> Self {
        // Redirects are never followed: a redirect must not be able to
        // bounce the secret-bearing form body to another host.
        // Client construction failure is fatal at startup (fail closed)
        // rather than silently falling back to a default client without
        // the timeout/redirect policy.
        let client = reqwest::Client::builder()
            .timeout(TOKEN_EXCHANGE_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("build Google token exchange client");
        Self { client, endpoint }
    }

    /// Test-only endpoint injection (local mock token server). There is
    /// no production or environment route to a different endpoint.
    #[cfg(test)]
    pub(crate) fn for_test(endpoint: String) -> Self {
        Self::with_endpoint(endpoint)
    }
}

fn form_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// `application/x-www-form-urlencoded` body for the token request.
/// Built manually (reqwest is compiled without its `form` feature);
/// every value is percent-encoded, so codes containing `/` etc. are
/// transmitted exactly.
fn build_token_exchange_form(request: &DesktopExchangeRequest) -> String {
    format!(
        "grant_type=authorization_code&code={}&client_id={}&client_secret={}&redirect_uri={}&code_verifier={}",
        form_encode(&request.code),
        form_encode(&request.client_id),
        form_encode(&request.client_secret),
        form_encode(&request.redirect_uri),
        form_encode(&request.code_verifier),
    )
}

fn token_error_for_status(status: reqwest::StatusCode) -> Option<GoogleTokenError> {
    if status.is_success() {
        None
    } else if matches!(status.as_u16(), 400 | 401 | 403) {
        // invalid_grant / invalid_client / redirect mismatch etc. The
        // error body is deliberately not read.
        Some(GoogleTokenError::Invalid)
    } else {
        Some(GoogleTokenError::Unavailable)
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    // Only the ID token is deserialized; access_token / refresh_token /
    // scope / expires_in are ignored by serde and dropped with the body.
    id_token: Option<String>,
}

fn parse_token_response(body: &[u8]) -> Result<String, GoogleTokenError> {
    let parsed: TokenResponse =
        serde_json::from_slice(body).map_err(|_| GoogleTokenError::Unavailable)?;
    parsed
        .id_token
        .filter(|t| !t.is_empty() && t.len() <= MAX_ID_TOKEN_BYTES)
        .ok_or(GoogleTokenError::Unavailable)
}

impl GoogleTokenExchanger for HttpGoogleTokenExchanger {
    fn exchange(
        &self,
        request: DesktopExchangeRequest,
    ) -> BoxFuture<'_, Result<String, GoogleTokenError>> {
        Box::pin(async move {
            let mut response = self
                .client
                .post(&self.endpoint)
                .header(
                    reqwest::header::CONTENT_TYPE,
                    "application/x-www-form-urlencoded",
                )
                .header(reqwest::header::ACCEPT, "application/json")
                .body(build_token_exchange_form(&request))
                .send()
                .await
                .map_err(|_| GoogleTokenError::Unavailable)?;
            if let Some(error) = token_error_for_status(response.status()) {
                return Err(error);
            }
            // Bounded read: a token response is a few KB; anything
            // larger is not a token response.
            let mut body = Vec::new();
            loop {
                match response.chunk().await {
                    Ok(Some(chunk)) => {
                        if body.len() + chunk.len() > MAX_TOKEN_RESPONSE_BYTES {
                            return Err(GoogleTokenError::Unavailable);
                        }
                        body.extend_from_slice(&chunk);
                    }
                    Ok(None) => break,
                    Err(_) => return Err(GoogleTokenError::Unavailable),
                }
            }
            parse_token_response(&body)
        })
    }
}

/// Local RSA keys + token minting for tests. `#[cfg(test)]` only: this
/// code (and these throwaway keys) never exists in a production build.
#[cfg(test)]
pub mod test_support {
    use super::*;
    use jsonwebtoken::{encode, EncodingKey, Header};
    use serde::Serialize;

    pub const WEB_CLIENT_ID: &str = "111111111111-webtest.apps.googleusercontent.com";
    pub const DESKTOP_CLIENT_ID: &str = "222222222222-desktoptest.apps.googleusercontent.com";
    pub const KID_1: &str = "test-key-1";
    pub const KID_2: &str = "test-key-2";
    const N_1: &str = "t3GsswOhdVzcpSSWtA3YgLb81q3nPu-maeg1ivD9tVb9ObRgiKi5U_TlhXbJZY4t8XS8JJpkcUVmty7zfbeUjQV3tzP94C-cZII7bVTMIiL-0DbhBTFscOq47lh9poOdMwAQ6KfI66mxmua7D02evb29l7SJQOEDv-k43scPZkQBZKLP8GWjzNBJOcLzjyHSTxPXl2CTTIO-92uNTsxQUYJBe7nu9lqbZcLStbadLRrvxrHyHcSxEOoRpf7qmPnatZWhy6KEZizxG3nqNxFXL-4DmV6QmrKp6DwIDNmA79A555LJp-8jgfmzigAwKqmO4gE-Tj4ZDgfDlt3koL30UQ";
    const N_2: &str = "koG6Z6tRkavU3Y-IUKNW1xgGUubRkj8-LibV266kgY_E3oojr9XYpfg5JXxmeaWHGvUw_A4MuDSWnN9_-DRP-fS1_zJOUTznRZQgn1UPLiWU1VVc6B_GpIJuN6RXe55NXe1APhxzW8T7xw7B90vf4s3p6WX3a2SBgshnxQ96RSvu-ccvaFFDszOE8YANfWuhfBSnvOKtwVBnZqFFkQVzollj5C5mEYFQJq-MCAgdTIN5bCb77flrjvgCn1BNRk61bF9HV8gPHPAmG4o1dpOUFcJv_oH-EzUIQT1w43XrIZjq2eCeyh5me8VJ2Ew_THpoC-BqtquXpDOtqTXPbbriUw";
    const E: &str = "AQAB";
    const KEY_1_PEM: &str = "-----BEGIN PRIVATE KEY-----
MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC3cayzA6F1XNyl
JJa0DdiAtvzWrec+76Zp6DWK8P21Vv05tGCIqLlT9OWFdsllji3xdLwkmmRxRWa3
LvN9t5SNBXe3M/3gL5xkgjttVMwiIv7QNuEFMWxw6rjuWH2mg50zABDop8jrqbGa
5rsPTZ69vb2XtIlA4QO/6Tjexw9mRAFkos/wZaPM0Ek5wvOPIdJPE9eXYJNMg773
a41OzFBRgkF7ue72WptlwtK1tp0tGu/GsfIdxLEQ6hGl/uqY+dq1laHLooRmLPEb
eeo3EVcv7gOZXpCasqnoPAgM2YDv0Dnnksmn7yOB+bOKADAqqY7iAT5OPhkOB8OW
3eSgvfRRAgMBAAECggEABRGGOsT7KU25R/PQmSV3yaikqD7SUJYZBDyW/CGH9QJ0
CSvfbe8xfa0ayVr8mgp5YP4/c4hzhYCsI5wPvLW9jD7uLZjpZxARs2I4x57L7BaI
8VJO2dChhSYrGWTHBfqFdaMHFJKMNdywrE27NeNIY0gyjJY/o5QEAUGtoVQhLAth
e4tUU/NL8mGhIj0KQCIavslb244FsRdf04BQaDOBLOUUtSlzotHjbcsp4bItlUyY
5vQ4FZmixgmcZudi5jzRhU5a4LJXzCjim9MU+ewBLXqPJzay0eOFEbPptlOApI2F
9yPvj4QN/Z9yHGi82AftyUk+wfIkvnbPEzGPTeOM9QKBgQDkfBx+ePWSvjhQUinw
lcglP7xde9/WZ+eUBKP5rtIKF10avdth+ZpdqWWrDnJCyutOEXt69iRZs5IliB4X
U0hPRJxXg2UN2O0rY6FvoxQoTVmthOBO0Tu5X4ibv/UVOzyZ+5yL2b5o6N7gaxp1
5KsOO8+s1YQZ2skr6pafhi3HnQKBgQDNiQPhPl/JkLig4Vo9zE59Lv7iI2/hCMsd
7ID4rC8YrqzJ9qU3GOG2aVOfWYAv5xdSUSKqyITBTYaD0CZ7UVOQBLszBKplRJck
Kg1Pxn+7RpIgUWCZJWsR3iGIeLBl5qvwac1a1IAurfeNnl71b/rsWUeU6Ij7i2LZ
sjJ82WiTRQKBgQCpw6WQOuOL0pYY59ONlFyPgJm+g+m+bplcG06Sl9gr80wUMHiu
hTyy1shZnnQ7OHY5HTg4FmbP12KBTG+/OPwDGaFoTJJrBYDCulYaknrJrx8wlAft
x/yuMVNZFflNeyP97TtVlcWqQUxIRov0iKCoBLy7WDG83BiY7sZXZOTi6QKBgGPP
z/SIZ9fo0eA+z6YHG26rbde/wcsUjB8CBTe91jk0SnDhuCXjjWkaCSPvQNMCdE7j
W+R38BA3Z8WHRcjJG71qrsX91AnNn2BOk5xUFx+JC9lp63EzvKU2rC4r/e3ecU0U
9EbRv1Xr4bYCXLbwJHi2eo6TxkHx1JVHdkEvCxvJAoGATQuyqLGvJczLylh7qf5M
CcEcxXDAAs1CYWjNWazeVkoKjojbkDi5+CIpwDw78ufCUyfaxPqBYGbEpvtAGSCQ
7/nr3UMqa/JMiuASJqOD1LU+hvvvqRULMzzOu3NKDOmCh8YgCHjsFyynGqeYYzsS
/zjQmHWkOXhRZ7bXDuiZFek=
-----END PRIVATE KEY-----";
    const KEY_2_PEM: &str = "-----BEGIN PRIVATE KEY-----\nMIIEvAIBADANBgkqhkiG9w0BAQEFAASCBKYwggSiAgEAAoIBAQCSgbpnq1GRq9Td\nj4hQo1bXGAZS5tGSPz4uJtXbrqSBj8TeiiOv1dil+DklfGZ5pYca9TD8Dgy4NJac\n33/4NE/59LX/Mk5RPOdFlCCfVQ8uJZTVVVzoH8akgm43pFd7nk1d7UA+HHNbxPvH\nDsH3S9/izenpZfdrZIGCyGfFD3pFK+75xy9oUUOzM4TxgA19a6F8FKe84q3BUGdm\noUWRBXOiWWPkLmYRgVAmr4wICB1Mg3lsJvvt+WuO+AKfUE1GTrVsX0dXyA8c8CYb\nijV2k5QVwm/+gf4TNQhBPXDjdeshmOrZ4J7KHmZ7xUnYTD9MemgL4Gq2q5ekM62p\nNc9tuuJTAgMBAAECggEAA+k1pi3THB3nrVB3FZv+pfhMturVfl900/uSau5jEthZ\nK42pfTiqs2eIcwE6pRWvoR8ZgykG2uYAfUiUHHadCfGn6BuaLp3/GILnSgmVwagc\nLIO+Wq36egrHUXHwKeskapT6SY4t4C3GgN5afDUI0X+otmPT8oh40ppx9rc+jtke\ni1vohiOhrqcD88ghj2lAcEd0WZZPOABfg8xcK17Ixj8zqt0nzrM5+N4qrrKEyBkv\n4IU1zQOTNm+HMRMyHWiWtcVZbPG62HdpRx/enpAl2KpI0kgqrMOshluvDG90wtUf\nfvDTZyKWuS+y3WgljmfQGkaCfNlpedtxF3cgwh0BfQKBgQDJsbbPac0dX18jnfFf\nA/iWeSIGldIAV9jfIwDy3jWTAPLTs5pZ77xox2QJrId5z41j0A6363hWEfUKuAnG\nkCbD59IF13JzBjgengESZZpPzvgD5+XlQkMTIMFpe46/F7a9VcixfU01SDlugtQJ\n1ZLCc7CfdxmaDmnSaLc+5HJWTQKBgQC59BQyVUQC3+jHDb82VVWBwHUigAJK41gk\nhFJDFLY/vSIYMQsPTJCjwVBnYUDFDZxQ6ktJdtpPgXB508HaP9IIJVtnEIR3HMD+\nHsRdKw3WxxnOjpmdnlaD8Be8LRQjlSGQDulFd9azPwtfq/KLRyXodAcA0ygAeOae\nBwdZHbGrHwKBgHDszDLCxPG+FRFm+9475fGxrohLV8GTbbw45+4S1aIRtOMsuq3C\nGRX9FRiJfWyI9Vu+AI+fCcf+09iFhAulZ97lq2RT5SNbhw41XtpDAqvOcHQXYVMD\nz3QlMcTyRdDd4RWOswgU5KaBYo5qN3euGTY/+dK+pxnnGf6RXI+c7hs9AoGATjQy\nUkC9y5+zXBOR+R3GSj1QhePkEu6t4R2tIv0Q8JlwP1BQ4GxI4DWqxO+Ht9fTh8wh\nQZI0mf9L+FBwVINGp5peaGfv7dAv8i+qUayLs2okllQukrVGmVJeCQvETnqnlNhQ\njqCpsNSwydmctaqEbNBvKY+kYR53jrpSAs6UK+0CgYBa1bmu+n5+Noe2mLcu1+t0\ntR6dM8C/5hm60dzslGJlq40PGKSYhJBxx9cPbzvTFoTpAFUHUP1SvbPgIXJ0mm4b\nevfd8gqt6cR3qtAwbpKXqkBFPy2ZpyJ+SqNuLMdGEmQ6tJVPR474IhXmlnVgug76\nUgVfSCEhCLtnGRCx6on9dA==\n-----END PRIVATE KEY-----";

    pub fn jwks_key(kid: &str) -> JwksKey {
        JwksKey {
            kid: kid.to_string(),
            n: if kid == KID_2 { N_2 } else { N_1 }.to_string(),
            e: E.to_string(),
        }
    }

    /// Injectable JWKS double: serves a fixed key set, or fails.
    pub struct StaticJwksProvider {
        pub keys: Vec<JwksKey>,
        pub fail: bool,
    }
    impl JwksProvider for StaticJwksProvider {
        fn fetch(&self) -> BoxFuture<'_, Result<JwksDocument, String>> {
            let result = if self.fail {
                Err("test JWKS unavailable".to_string())
            } else {
                Ok(JwksDocument {
                    keys: self.keys.clone(),
                    max_age: Duration::from_secs(3600),
                })
            };
            Box::pin(async move { result })
        }
    }

    pub fn verifier_with(kids: &[&str]) -> GoogleVerifier {
        GoogleVerifier::new(Arc::new(StaticJwksProvider {
            keys: kids.iter().map(|k| jwks_key(k)).collect(),
            fail: false,
        }))
    }
    pub fn verifier_unavailable() -> GoogleVerifier {
        GoogleVerifier::new(Arc::new(StaticJwksProvider {
            keys: vec![],
            fail: true,
        }))
    }

    /// Fake server-side desktop client secret for tests. Shaped like a
    /// real `GOCSPX-` secret so config parsing accepts it.
    pub const DESKTOP_CLIENT_SECRET: &str = "GOCSPX-test-desktop-secret-0001";

    /// What a `StaticTokenExchanger` was asked to exchange, captured so
    /// tests can assert the secret/code/verifier went only to the
    /// (mock) Google endpoint, exactly as presented.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct CapturedExchange {
        pub code: String,
        pub code_verifier: String,
        pub redirect_uri: String,
        pub client_id: String,
        pub client_secret: String,
    }

    /// Injectable token-endpoint double: returns a fixed result and
    /// records every request. `#[cfg(test)]` only; cannot ship.
    pub struct StaticTokenExchanger {
        result: Result<String, GoogleTokenError>,
        pub captured: Arc<std::sync::Mutex<Vec<CapturedExchange>>>,
    }

    impl StaticTokenExchanger {
        pub fn success(id_token: String) -> Self {
            Self {
                result: Ok(id_token),
                captured: Arc::new(std::sync::Mutex::new(Vec::new())),
            }
        }
        pub fn failure(error: GoogleTokenError) -> Self {
            Self {
                result: Err(error),
                captured: Arc::new(std::sync::Mutex::new(Vec::new())),
            }
        }
    }

    impl GoogleTokenExchanger for StaticTokenExchanger {
        fn exchange(
            &self,
            request: DesktopExchangeRequest,
        ) -> BoxFuture<'_, Result<String, GoogleTokenError>> {
            self.captured.lock().unwrap().push(CapturedExchange {
                code: request.code,
                code_verifier: request.code_verifier,
                redirect_uri: request.redirect_uri,
                client_id: request.client_id,
                client_secret: request.client_secret,
            });
            let result = self.result.clone();
            Box::pin(async move { result })
        }
    }

    #[derive(Serialize)]
    pub struct TestClaims {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub sub: Option<String>,
        pub email: Option<String>,
        pub email_verified: Option<serde_json::Value>,
        pub name: Option<String>,
        pub aud: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub azp: Option<String>,
        pub iss: String,
        pub iat: i64,
        pub exp: i64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub nonce: Option<String>,
        /// Promotion-attempt claims: must be ignored by the verifier and
        /// by account creation.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub role: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hd: Option<String>,
    }

    impl TestClaims {
        pub fn valid(aud: &str, sub: &str, email: &str) -> Self {
            let now = chrono::Utc::now().timestamp();
            Self {
                sub: Some(sub.to_string()),
                email: Some(email.to_string()),
                email_verified: Some(serde_json::json!(true)),
                name: Some("Test User".to_string()),
                aud: aud.to_string(),
                azp: None,
                iss: GOOGLE_ISSUERS[0].to_string(),
                iat: now - 10,
                exp: now + 3600,
                nonce: None,
                role: None,
                hd: None,
            }
        }
    }

    pub fn mint(claims: &TestClaims, kid: &str) -> String {
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some(kid.to_string());
        let pem = if kid == KID_2 { KEY_2_PEM } else { KEY_1_PEM };
        encode(
            &header,
            claims,
            &EncodingKey::from_rsa_pem(pem.as_bytes()).unwrap(),
        )
        .unwrap()
    }

    pub fn mint_hs256(claims: &TestClaims) -> String {
        let mut header = Header::new(Algorithm::HS256);
        header.kid = Some(KID_1.to_string());
        encode(
            &header,
            claims,
            &EncodingKey::from_secret(b"test-hmac-secret"),
        )
        .unwrap()
    }

    pub fn mint_none(claims: &TestClaims) -> String {
        use base64::Engine;
        let enc = |v: serde_json::Value| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string())
        };
        format!(
            "{}.{}.",
            enc(serde_json::json!({"alg":"none","kid":KID_1,"typ":"JWT"})),
            enc(serde_json::to_value(claims).unwrap())
        )
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    #[test]
    fn google_config_fail_closed() {
        // Disabled by default; IDs alone do not enable.
        let cfg = parse_google_config(None, None, None, None).unwrap();
        assert!(!cfg.enabled && !cfg.login_enabled());
        let cfg = parse_google_config(None, Some(WEB_CLIENT_ID), None, None).unwrap();
        assert!(!cfg.login_enabled());
        // Enabled with a valid ID.
        let cfg = parse_google_config(Some("true"), Some(WEB_CLIENT_ID), None, None).unwrap();
        assert!(cfg.login_enabled());
        assert_eq!(cfg.web_client_id.as_deref(), Some(WEB_CLIENT_ID));
        // Enabled with nothing usable refuses startup.
        assert!(parse_google_config(Some("true"), None, None, None).is_err());
        assert!(parse_google_config(Some("1"), Some("  "), Some(""), None).is_err());
        // Garbage enabled value and malformed IDs refuse startup.
        assert!(parse_google_config(Some("yes"), Some(WEB_CLIENT_ID), None, None).is_err());
        assert!(parse_google_config(Some("true"), Some("not-a-client-id"), None, None).is_err());
        assert!(parse_google_config(
            Some("true"),
            Some("x.apps.googleusercontent.com.evil.com"),
            None,
            None
        )
        .is_err());
        assert!(
            !parse_google_config(Some("false"), None, None, None)
                .unwrap()
                .enabled
        );
    }

    #[tokio::test]
    async fn valid_token_both_issuers_and_rotation() {
        let verifier = verifier_with(&[KID_1, KID_2]);
        for iss in GOOGLE_ISSUERS {
            let mut claims = TestClaims::valid(WEB_CLIENT_ID, "sub-1", "User@Example.com");
            claims.iss = iss.to_string();
            let identity = verifier
                .verify(&mint(&claims, KID_1), WEB_CLIENT_ID, None)
                .await
                .unwrap();
            assert_eq!(identity.subject, "sub-1");
            assert_eq!(identity.email, "user@example.com");
            assert!(identity.email_verified);
        }
        // Rotation: token signed by the second key verifies against the
        // same JWKS document.
        let claims = TestClaims::valid(DESKTOP_CLIENT_ID, "sub-2", "two@example.com");
        let identity = verifier
            .verify(&mint(&claims, KID_2), DESKTOP_CLIENT_ID, None)
            .await
            .unwrap();
        assert_eq!(identity.subject, "sub-2");
        // Cache: repeated verification does not refetch.
        let fetches = verifier.fetch_count.load(Ordering::SeqCst);
        let _ = verifier
            .verify(&mint(&claims, KID_2), DESKTOP_CLIENT_ID, None)
            .await
            .unwrap();
        assert_eq!(verifier.fetch_count.load(Ordering::SeqCst), fetches);
    }

    #[tokio::test]
    async fn rejects_bad_signature_unknown_kid_and_algorithms() {
        let verifier = verifier_with(&[KID_1]);
        let claims = TestClaims::valid(WEB_CLIENT_ID, "sub-1", "a@example.com");
        // Tampered signature: flip a character in the signature segment.
        let valid = mint(&claims, KID_1);
        let (head, sig) = valid.rsplit_once('.').unwrap();
        let mut sig_chars: Vec<char> = sig.chars().collect();
        sig_chars[0] = if sig_chars[0] == 'A' { 'B' } else { 'A' };
        let forged = format!("{head}.{}", sig_chars.into_iter().collect::<String>());
        assert!(matches!(
            verifier.verify(&forged, WEB_CLIENT_ID, None).await,
            Err(GoogleVerifyError::Invalid(_))
        ));
        // Unknown kid.
        let unknown = mint(&claims, KID_2);
        assert!(matches!(
            verifier.verify(&unknown, WEB_CLIENT_ID, None).await,
            Err(GoogleVerifyError::Invalid(_))
        ));
        // alg=none and HS256 confusion.
        assert!(verifier
            .verify(&mint_none(&claims), WEB_CLIENT_ID, None)
            .await
            .is_err());
        assert!(verifier
            .verify(&mint_hs256(&claims), WEB_CLIENT_ID, None)
            .await
            .is_err());
        // Malformed and oversized.
        for bad in ["", "abc", "a.b", "a.b.c.d", "!.!.!"] {
            assert!(
                verifier.verify(bad, WEB_CLIENT_ID, None).await.is_err(),
                "{bad}"
            );
        }
        let oversized = format!("{}.{}", "a".repeat(MAX_ID_TOKEN_BYTES), "b.c");
        assert!(matches!(
            verifier.verify(&oversized, WEB_CLIENT_ID, None).await,
            Err(GoogleVerifyError::Invalid(_))
        ));
    }

    #[tokio::test]
    async fn rejects_wrong_iss_aud_azp_nonce_and_time_claims() {
        let verifier = verifier_with(&[KID_1]);
        let base = || TestClaims::valid(WEB_CLIENT_ID, "sub-1", "a@example.com");
        // Wrong issuer.
        let mut c = base();
        c.iss = "https://evil.example.com".into();
        assert!(verifier
            .verify(&mint(&c, KID_1), WEB_CLIENT_ID, None)
            .await
            .is_err());
        // Wrong audience, and web token presented as desktop (client-type
        // confusion): audience is exact per client type.
        let c = base();
        assert!(verifier
            .verify(&mint(&c, KID_1), DESKTOP_CLIENT_ID, None)
            .await
            .is_err());
        let mut c = base();
        c.aud = "999999999999-other.apps.googleusercontent.com".into();
        assert!(verifier
            .verify(&mint(&c, KID_1), WEB_CLIENT_ID, None)
            .await
            .is_err());
        // azp present but different from aud.
        let mut c = base();
        c.azp = Some(DESKTOP_CLIENT_ID.into());
        assert!(verifier
            .verify(&mint(&c, KID_1), WEB_CLIENT_ID, None)
            .await
            .is_err());
        // azp equal to aud is fine.
        let mut c = base();
        c.azp = Some(WEB_CLIENT_ID.into());
        assert!(verifier
            .verify(&mint(&c, KID_1), WEB_CLIENT_ID, None)
            .await
            .is_ok());
        // Nonce mismatch / missing nonce when one is required.
        let mut c = base();
        c.nonce = Some("expected-nonce".into());
        assert!(verifier
            .verify(&mint(&c, KID_1), WEB_CLIENT_ID, Some("expected-nonce"))
            .await
            .is_ok());
        assert!(verifier
            .verify(&mint(&c, KID_1), WEB_CLIENT_ID, Some("other-nonce"))
            .await
            .is_err());
        assert!(verifier
            .verify(&mint(&base(), KID_1), WEB_CLIENT_ID, Some("expected-nonce"))
            .await
            .is_err());
        // Expired.
        let mut c = base();
        let now = chrono::Utc::now().timestamp();
        c.iat = now - 7200;
        c.exp = now - 3600;
        assert!(verifier
            .verify(&mint(&c, KID_1), WEB_CLIENT_ID, None)
            .await
            .is_err());
        // Future iat beyond clock skew.
        let mut c = base();
        c.iat = now + 3600;
        c.exp = now + 7200;
        assert!(verifier
            .verify(&mint(&c, KID_1), WEB_CLIENT_ID, None)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn rejects_missing_subject_and_unverified_email() {
        let verifier = verifier_with(&[KID_1]);
        let mut c = TestClaims::valid(WEB_CLIENT_ID, "sub-1", "a@example.com");
        c.sub = None;
        assert!(verifier
            .verify(&mint(&c, KID_1), WEB_CLIENT_ID, None)
            .await
            .is_err());
        let mut c = TestClaims::valid(WEB_CLIENT_ID, "  ", "a@example.com");
        c.sub = Some("  ".into());
        assert!(verifier
            .verify(&mint(&c, KID_1), WEB_CLIENT_ID, None)
            .await
            .is_err());
        for verified in [
            Some(serde_json::json!(false)),
            None,
            Some(serde_json::json!("false")),
            Some(serde_json::json!(1)),
        ] {
            let mut c = TestClaims::valid(WEB_CLIENT_ID, "sub-1", "a@example.com");
            c.email_verified = verified;
            assert!(
                verifier
                    .verify(&mint(&c, KID_1), WEB_CLIENT_ID, None)
                    .await
                    .is_err(),
                "unverified email must be rejected"
            );
        }
        let mut c = TestClaims::valid(WEB_CLIENT_ID, "sub-1", "a@example.com");
        c.email = None;
        assert!(verifier
            .verify(&mint(&c, KID_1), WEB_CLIENT_ID, None)
            .await
            .is_err());
    }

    #[tokio::test]
    async fn jwks_unavailable_fails_closed() {
        let verifier = verifier_unavailable();
        let claims = TestClaims::valid(WEB_CLIENT_ID, "sub-1", "a@example.com");
        assert!(matches!(
            verifier
                .verify(&mint(&claims, KID_1), WEB_CLIENT_ID, None)
                .await,
            Err(GoogleVerifyError::Unavailable(_))
        ));
    }

    #[test]
    fn desktop_secret_config_missing_ok_malformed_refuses_and_never_echoes() {
        // Missing/blank secret: config loads, login stays enabled, only
        // the exchange is unavailable.
        for secret in [None, Some(""), Some("   ")] {
            let cfg =
                parse_google_config(Some("true"), None, Some(DESKTOP_CLIENT_ID), secret).unwrap();
            assert!(cfg.login_enabled());
            assert!(!cfg.desktop_exchange_enabled());
            assert_eq!(cfg.desktop_client_secret, None);
        }
        // Present and well-formed: exchange enabled; Debug redacts it.
        let cfg = parse_google_config(
            Some("true"),
            None,
            Some(DESKTOP_CLIENT_ID),
            Some(DESKTOP_CLIENT_SECRET),
        )
        .unwrap();
        assert!(cfg.desktop_exchange_enabled());
        let debug = format!("{cfg:?}");
        assert!(!debug.contains(DESKTOP_CLIENT_SECRET), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
        // Secret alone (no desktop ID / disabled) enables nothing.
        let cfg = parse_google_config(
            Some("true"),
            Some(WEB_CLIENT_ID),
            None,
            Some(DESKTOP_CLIENT_SECRET),
        )
        .unwrap();
        assert!(!cfg.desktop_exchange_enabled());
        // Malformed shapes refuse startup and never echo the value.
        for bad in [
            "short",
            "has spaces in it ok",
            "bad!chars#here",
            "line\nbreak-secret",
            &"x".repeat(256),
        ] {
            let err = parse_google_config(Some("true"), None, Some(DESKTOP_CLIENT_ID), Some(bad))
                .unwrap_err();
            assert!(!err.contains(bad.trim()), "error echoed secret: {err}");
        }
    }

    fn exchange_request() -> DesktopExchangeRequest {
        DesktopExchangeRequest {
            code: "4/0AY0e-g7_code.value~1".into(),
            code_verifier: "v".repeat(64),
            redirect_uri: "http://127.0.0.1:54321/callback".into(),
            client_id: DESKTOP_CLIENT_ID.into(),
            client_secret: DESKTOP_CLIENT_SECRET.into(),
        }
    }

    #[test]
    fn token_exchange_form_and_response_parsing() {
        // Form body: exact fields, values percent-encoded (code `/`,
        // redirect URI `:`/`/`), grant type fixed.
        let form = build_token_exchange_form(&exchange_request());
        assert_eq!(
            form,
            format!(
                "grant_type=authorization_code&code=4%2F0AY0e-g7_code.value~1\
                 &client_id={DESKTOP_CLIENT_ID}&client_secret={DESKTOP_CLIENT_SECRET}\
                 &redirect_uri=http%3A%2F%2F127.0.0.1%3A54321%2Fcallback\
                 &code_verifier={}",
                "v".repeat(64)
            )
        );
        // Only id_token is kept; Google access/refresh tokens discarded.
        let body = br#"{"access_token":"ya29.google-access","refresh_token":"1//google-refresh","expires_in":3599,"scope":"openid email","token_type":"Bearer","id_token":"header.payload.signature"}"#;
        assert_eq!(
            parse_token_response(body).unwrap(),
            "header.payload.signature"
        );
        // Missing/empty/oversized/malformed id_token: unavailable.
        for body in [
            &br#"{"access_token":"ya29.x"}"#[..],
            br#"{"id_token":""}"#,
            br#"{"id_token":123}"#,
            b"not json",
            b"",
        ] {
            assert_eq!(
                parse_token_response(body),
                Err(GoogleTokenError::Unavailable)
            );
        }
        let oversized = format!(r#"{{"id_token":"{}"}}"#, "a".repeat(MAX_ID_TOKEN_BYTES + 1));
        assert_eq!(
            parse_token_response(oversized.as_bytes()),
            Err(GoogleTokenError::Unavailable)
        );
        // Status mapping: Google rejection vs transient failure.
        assert_eq!(token_error_for_status(reqwest::StatusCode::OK), None);
        for status in [400, 401, 403] {
            assert_eq!(
                token_error_for_status(reqwest::StatusCode::from_u16(status).unwrap()),
                Some(GoogleTokenError::Invalid)
            );
        }
        for status in [404, 429, 500, 503] {
            assert_eq!(
                token_error_for_status(reqwest::StatusCode::from_u16(status).unwrap()),
                Some(GoogleTokenError::Unavailable)
            );
        }
    }

    /// One-shot local mock of Google's token endpoint: captures the raw
    /// request and replies with the given status/body.
    async fn mock_token_server(
        status: u16,
        body: String,
    ) -> (String, Arc<std::sync::Mutex<String>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let captured = Arc::new(std::sync::Mutex::new(String::new()));
        let sink = captured.clone();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw);
                if let Some((head, rest)) = text.split_once("\r\n\r\n") {
                    let content_length = head
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if rest.len() >= content_length {
                        break;
                    }
                }
            }
            *sink.lock().unwrap() = String::from_utf8_lossy(&raw).into_owned();
            let reason = if status == 200 { "OK" } else { "Bad Request" };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        (format!("http://127.0.0.1:{port}/token"), captured)
    }

    #[tokio::test]
    async fn http_exchanger_posts_form_and_keeps_only_id_token() {
        let (endpoint, captured) = mock_token_server(
            200,
            r#"{"access_token":"ya29.google-access","refresh_token":"1//google-refresh","id_token":"the.id.token"}"#
                .to_string(),
        )
        .await;
        let exchanger = HttpGoogleTokenExchanger::for_test(endpoint);
        let id_token = exchanger.exchange(exchange_request()).await.unwrap();
        assert_eq!(id_token, "the.id.token");
        let request = captured.lock().unwrap().clone();
        assert!(request.starts_with("POST /token HTTP/1.1"), "{request}");
        assert!(
            request
                .to_ascii_lowercase()
                .contains("content-type: application/x-www-form-urlencoded"),
            "{request}"
        );
        let body = request.split("\r\n\r\n").nth(1).unwrap();
        assert!(body.contains("grant_type=authorization_code"), "{body}");
        assert!(body.contains("code=4%2F0AY0e-g7_code.value~1"), "{body}");
        assert!(
            body.contains(&format!("client_id={DESKTOP_CLIENT_ID}")),
            "{body}"
        );
        assert!(
            body.contains(&format!("client_secret={DESKTOP_CLIENT_SECRET}")),
            "secret goes to Google's token endpoint only"
        );
        assert!(
            body.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A54321%2Fcallback"),
            "{body}"
        );
        assert!(
            body.contains(&format!("code_verifier={}", "v".repeat(64))),
            "{body}"
        );
    }

    #[tokio::test]
    async fn http_exchanger_google_error_is_sanitized() {
        // Google's error body echoes sensitive detail; none of it may
        // surface in the returned error.
        let (endpoint, _captured) = mock_token_server(
            400,
            format!(
                r#"{{"error":"invalid_grant","error_description":"code 4/0AY0e-g7_code.value~1 secret {DESKTOP_CLIENT_SECRET} rejected"}}"#
            ),
        )
        .await;
        let exchanger = HttpGoogleTokenExchanger::for_test(endpoint);
        let err = exchanger.exchange(exchange_request()).await.unwrap_err();
        assert_eq!(err, GoogleTokenError::Invalid);
        let rendered = format!("{err:?}");
        assert!(!rendered.contains(DESKTOP_CLIENT_SECRET));
        assert!(!rendered.contains("invalid_grant"));
        // Transport failure (nothing listening): unavailable, sanitized.
        let exchanger = HttpGoogleTokenExchanger::for_test("http://127.0.0.1:1/token".to_string());
        assert_eq!(
            exchanger.exchange(exchange_request()).await,
            Err(GoogleTokenError::Unavailable)
        );
    }
}
