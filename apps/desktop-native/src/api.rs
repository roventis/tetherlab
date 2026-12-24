//! Native Rust API client. Preserves the existing Rust/Axum contract:
//! JSON, Bearer auth, idempotency-key header, `{error:{code,message}}`.
//!
//! Phase 6C session model: login/register/Firebase `session_sync` send
//! `{client_type:"native"}` and return `{token,user,expires_in:900,
//! refresh_token}`. The access token (15 min) is held in memory only; the
//! rotating refresh token is persisted by the app in the OS keyring through
//! the persister callback (see `session.rs` for the storage migration).
//! Refresh is serialized behind a mutex with a stale-token double-check so
//! concurrent 401s rotate exactly once — presenting a rotated-out refresh
//! token again would trip the server's reuse detection and revoke the
//! session family. A 401 is retried once, after one refresh, only for GET
//! requests and requests carrying an idempotency key; other mutations are
//! never replayed (they instead get a proactive refresh before sending
//! when the access token is known to be expired). SSE authenticates with
//! the `Authorization` header only, never a query-string token.

use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::models::*;

#[derive(Debug, Clone)]
pub struct ApiError {
    pub status: u16,
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}
impl std::error::Error for ApiError {}

impl ApiError {
    pub fn network() -> Self {
        Self {
            status: 0,
            code: "network_unreachable".into(),
            message:
                "Cannot reach the TETHERLAB server. Check your internet connection, then reload."
                    .into(),
        }
    }
    /// Transport failure with the reqwest failure class kept in the
    /// message (timeout/connect/redirect/body) so a login-page banner
    /// is diagnosable instead of a bare "check your internet".
    pub fn network_from(error: &reqwest::Error) -> Self {
        let kind = if error.is_timeout() {
            "timeout"
        } else if error.is_connect() {
            "connection failed"
        } else if error.is_redirect() {
            "too many redirects"
        } else if error.is_body() || error.is_decode() {
            "connection interrupted"
        } else {
            "network error"
        };
        Self {
            status: 0,
            code: "network_unreachable".into(),
            message: format!(
                "Cannot reach the TETHERLAB server ({kind}). Check your internet connection, then reload."
            ),
        }
    }
    fn local(message: impl Into<String>) -> Self {
        Self {
            status: 0,
            code: "client_error".into(),
            message: message.into(),
        }
    }
    fn session_expired() -> Self {
        Self {
            status: 401,
            code: "session_expired".into(),
            message: "Your session has expired. Sign in again.".into(),
        }
    }
    /// Definitive server rejection of the refresh token (expired, revoked,
    /// reuse-detected, or a pre-6C access token presented as a refresh
    /// token). Network/5xx/429 failures are not definitive: the stored
    /// refresh token is kept so a later launch can retry.
    fn is_definitive_auth_rejection(&self) -> bool {
        matches!(self.status, 400 | 401 | 403)
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

pub fn new_idempotency_key() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn percent_encode(value: &str) -> String {
    let mut out = String::new();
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

pub fn query_string(params: &[(&str, Option<String>)]) -> String {
    let parts: Vec<String> = params
        .iter()
        .filter_map(|(key, value)| {
            value
                .as_ref()
                .filter(|v| !v.is_empty())
                .map(|v| format!("{}={}", percent_encode(key), percent_encode(v)))
        })
        .collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!("?{}", parts.join("&"))
    }
}

/// Paths that never carry the session access token and never trigger a
/// refresh: public reads and the unauthenticated auth endpoints (login,
/// register, refresh itself, forgot/reset, logout-by-refresh-token).
fn is_auth_exempt(path: &str) -> bool {
    let path = path.split('?').next().unwrap_or(path);
    matches!(
        path,
        "/health"
            | "/config/public"
            | "/auth/login"
            | "/auth/register"
            | "/auth/refresh"
            | "/auth/forgot-password"
            | "/auth/reset-password"
            | "/auth/logout"
            | "/auth/google"
    )
}

#[derive(Default)]
struct SessionState {
    access_token: Option<String>,
    refresh_token: Option<String>,
    access_expires_at: Option<Instant>,
    /// Bumped whenever the session is adopted or cleared, so an in-flight
    /// refresh/logout for a previous session cannot overwrite or clear a
    /// newer sign-in.
    generation: u64,
}

/// Persists the current refresh token (`None` removes it). Returns whether
/// persistence succeeded; on failure the app clears the keyring entry so a
/// rotated-out token is never presented again (reuse would revoke the
/// session family server-side).
type RefreshPersister = Arc<dyn Fn(Option<&str>) -> bool + Send + Sync>;
type SessionExpiredCallback = Arc<dyn Fn() + Send + Sync>;

/// Allowlisted device info for admin (OS, device name, app version,
/// CPU/arch, RAM, screen, timezone/language). No serials/MAC/fingerprinting.
pub fn device_info() -> serde_json::Value {
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    #[cfg(windows)]
    let (ram_mb, screen, os_version) = {
        use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
        let mut status = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        let ram = if unsafe { GlobalMemoryStatusEx(&mut status) } != 0 {
            Some((status.ullTotalPhys / (1024 * 1024)) as i64)
        } else { None };
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        let screen = if w > 0 && h > 0 { Some(format!("{w}x{h}")) } else { None };
        (ram, screen, env("OS").map(|_| "Windows".to_string()))
    };
    #[cfg(not(windows))]
    let (ram_mb, screen, os_version): (Option<i64>, Option<String>, Option<String>) = (None, None, None);
    serde_json::json!({
        "os": if cfg!(windows) { "Windows" } else { std::env::consts::OS },
        "os_version": os_version,
        "device_name": env("COMPUTERNAME").or_else(|| env("HOSTNAME")),
        "app_version": env!("CARGO_PKG_VERSION"),
        "cpu": env("PROCESSOR_IDENTIFIER"),
        "arch": std::env::consts::ARCH,
        "ram_mb": ram_mb,
        "screen": screen,
        "timezone": env("TZ"),
        "language": env("LANG").or_else(|| env("LANGUAGE")),
    })
}

/* ---------------- Google login via Supabase (PKCE) ----------------
   Public client config only: project URL + publishable key. The
   Google client secret lives only in Supabase, never in the app. */
pub const SUPABASE_URL: &str = "https://xgnihnwkkwfukhvmxerz.supabase.co";
pub const SUPABASE_PUBLISHABLE_KEY: &str = "sb_publishable_hmsC5MlMb2ah_wXnwgJ6eg__R47ZVNt";

fn base64url(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[n as usize & 63] as char);
        }
    }
    out
}

/// PKCE pair for one Google sign-in attempt. Verifier stays in memory
/// only for the attempt; challenge goes in the authorize URL.
#[derive(Clone, Debug)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

pub fn new_pkce() -> Pkce {
    use sha2::Digest;
    let mut raw = Vec::with_capacity(32);
    raw.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    raw.extend_from_slice(uuid::Uuid::new_v4().as_bytes());
    let verifier = base64url(&raw);
    let digest = sha2::Sha256::digest(verifier.as_bytes());
    Pkce {
        challenge: base64url(&digest),
        verifier,
    }
}

/// Supabase PKCE authorize URL. `flow_type=pkce` and uppercase `S256`
/// are both required: with lowercase `s256` (v0.1.38) Supabase ignored
/// the challenge, ran the implicit flow, and redirected with fragment
/// tokens to the Site URL instead of `redirect_to` with `?code=`.
/// SECURITY: never log this URL or any callback URL — callbacks can
/// carry tokens in the fragment.
pub fn google_authorize_url(redirect_to: &str, challenge: &str) -> String {
    format!(
        "{SUPABASE_URL}/auth/v1/authorize?provider=google&flow_type=pkce&redirect_to={}&code_challenge={}&code_challenge_method=S256",
        percent_encode(redirect_to),
        percent_encode(challenge)
    )
}

/// What a Google redirect brought back: normally a PKCE auth code;
/// an implicit-flow access token is accepted as a fallback so a
/// misconfigured redirect still completes sign-in instead of stranding
/// the user on a web page. Never log either value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthCallback {
    Code(String),
    AccessToken(String),
}

/// Parse `code` (PKCE, query) or `access_token` (implicit fallback,
/// fragment or query) / `error_description` / `error` from a redirect
/// URL, request target, or bare query/fragment string.
/// SECURITY: the input may contain live tokens — never log it.
pub fn parse_auth_callback(input: &str) -> Result<AuthCallback, String> {
    // Collect params from both the query and the fragment parts.
    let mut params: Vec<(&str, &str)> = Vec::new();
    let mut rest = input;
    if let Some((_, after)) = rest.split_once('?') {
        rest = after;
    } else if let Some((_, after)) = rest.split_once('#') {
        rest = after;
    }
    for part in rest.split('#') {
        for pair in part.split('&') {
            if let Some((key, value)) = pair.split_once('=') {
                params.push((key, value));
            }
        }
    }
    let get = |name: &str| {
        params
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| percent_decode(value))
            .filter(|value| !value.is_empty())
    };
    if let Some(code) = get("code") {
        return Ok(AuthCallback::Code(code));
    }
    if let Some(token) = get("access_token") {
        return Ok(AuthCallback::AccessToken(token));
    }
    let error = get("error_description")
        .or_else(|| get("error"))
        .map(|e| e.replace('+', " "));
    Err(match error {
        Some(e) if e.contains("access_denied") || e.to_lowercase().contains("cancel") => {
            "Google sign-in was cancelled.".to_string()
        }
        Some(e) => format!("Google sign-in failed: {e}"),
        None => "Google sign-in did not return a code. Try again.".to_string(),
    })
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[derive(Clone)]
pub struct ApiClient {
    base_url: String,
    http: reqwest::Client,
    session: Arc<RwLock<SessionState>>,
    refresh_lock: Arc<tokio::sync::Mutex<()>>,
    persister: Arc<RwLock<Option<RefreshPersister>>>,
    on_session_expired: Arc<RwLock<Option<SessionExpiredCallback>>>,
    /// InfinityFree anti-bot challenge cookie (`__test=...`), solved in
    /// memory only. The free host serves an AES JS challenge to
    /// non-browser clients; without this cookie every API call returns
    /// the challenge HTML instead of JSON. Re-solved on demand.
    challenge_cookie: Arc<RwLock<Option<String>>>,
}

impl ApiClient {
    pub fn new(base_url: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(5))
            .tcp_nodelay(true)
            .pool_max_idle_per_host(4)
            .pool_idle_timeout(Duration::from_secs(90))
            .build()
            .expect("build HTTP client");
        Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            http,
            session: Arc::new(RwLock::new(SessionState::default())),
            refresh_lock: Arc::new(tokio::sync::Mutex::new(())),
            persister: Arc::new(RwLock::new(None)),
            on_session_expired: Arc::new(RwLock::new(None)),
            challenge_cookie: Arc::new(RwLock::new(None)),
        }
    }

    pub fn base(&self) -> &str {
        &self.base_url
    }

    /// Register the keyring persister invoked on every refresh-token
    /// rotation, adoption, and clear.
    pub fn set_refresh_persister<F>(&self, persister: F)
    where
        F: Fn(Option<&str>) -> bool + Send + Sync + 'static,
    {
        *self.persister.write().expect("persister lock") = Some(Arc::new(persister));
    }

    /// Register a callback fired when the server definitively rejects the
    /// refresh token (session expired/revoked/reuse). The app uses it to
    /// return to the sign-in screen. Not fired for explicit logout or
    /// password change, which the app handles itself.
    pub fn set_on_session_expired<F>(&self, callback: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        *self.on_session_expired.write().expect("callback lock") = Some(Arc::new(callback));
    }

    fn persist_refresh(&self, refresh_token: Option<&str>) -> bool {
        let persister = self.persister.read().expect("persister lock").clone();
        match persister {
            Some(persister) => persister(refresh_token),
            None => true,
        }
    }

    fn notify_session_expired(&self) {
        let callback = self
            .on_session_expired
            .read()
            .expect("callback lock")
            .clone();
        if let Some(callback) = callback {
            callback();
        }
    }

    /// Current access token (memory only; never persisted).
    pub fn token(&self) -> Option<String> {
        self.session
            .read()
            .expect("session lock")
            .access_token
            .clone()
    }

    pub fn refresh_token(&self) -> Option<String> {
        self.session
            .read()
            .expect("session lock")
            .refresh_token
            .clone()
    }

    pub fn has_session(&self) -> bool {
        let state = self.session.read().expect("session lock");
        state.access_token.is_some() || state.refresh_token.is_some()
    }

    /// Set/clear the in-memory access token only. Prefer
    /// [`Self::adopt_auth`] / [`Self::clear_session`]; this remains for
    /// tests and explicit-token callers.
    pub fn set_token(&self, token: Option<String>) {
        let mut state = self.session.write().expect("session lock");
        state.access_token = token;
        state.access_expires_at = None;
        state.generation += 1;
    }

    /// Load the persisted refresh token at boot (access token starts
    /// empty; call [`Self::refresh_session`] to mint one).
    pub fn set_refresh_token(&self, refresh_token: Option<String>) {
        let mut state = self.session.write().expect("session lock");
        state.access_token = None;
        state.access_expires_at = None;
        state.refresh_token = refresh_token;
        state.generation += 1;
    }

    /// Adopt a login/register/session-sync response: access token in
    /// memory, refresh token persisted via the persister. Returns `true`
    /// when a refresh token was present and persisted (session survives
    /// restart); `false` means the session is memory-only.
    pub fn adopt_auth(&self, auth: &AuthResponse) -> bool {
        let refresh_token = auth.refresh_token.clone().filter(|token| !token.is_empty());
        {
            let mut state = self.session.write().expect("session lock");
            state.access_token = Some(auth.token.clone());
            state.access_expires_at = Some(expiry_instant(auth.expires_in));
            state.refresh_token = refresh_token.clone();
            state.generation += 1;
        }
        let persisted = self.persist_refresh(refresh_token.as_deref());
        refresh_token.is_some() && persisted
    }

    /// Clear the local session (memory + persisted refresh token).
    pub fn clear_session(&self) {
        {
            let mut state = self.session.write().expect("session lock");
            state.access_token = None;
            state.refresh_token = None;
            state.access_expires_at = None;
            state.generation += 1;
        }
        self.persist_refresh(None);
    }

    /// Clear only if the session has not been replaced since `generation`
    /// was captured. Returns whether this call cleared it.
    fn clear_session_if_generation(&self, generation: u64) -> bool {
        {
            let mut state = self.session.write().expect("session lock");
            if state.generation != generation {
                return false;
            }
            state.access_token = None;
            state.refresh_token = None;
            state.access_expires_at = None;
            state.generation += 1;
        }
        self.persist_refresh(None);
        true
    }

    fn generation(&self) -> u64 {
        self.session.read().expect("session lock").generation
    }

    fn access_expired_or_missing(&self) -> bool {
        let state = self.session.read().expect("session lock");
        match (&state.access_token, state.access_expires_at) {
            (None, _) => true,
            (Some(_), Some(expires_at)) => expires_at <= Instant::now() + Duration::from_secs(30),
            (Some(_), None) => false,
        }
    }

    /// Rotate the refresh token once, serialized. `stale_access` is the
    /// access token the caller found wanting (expired or 401-rejected);
    /// if another task already rotated past it, this returns immediately
    /// without presenting any refresh token again. On definitive server
    /// rejection the local session is cleared, the persisted entry
    /// removed, and the session-expired callback fired. On network/5xx
    /// failure the stored refresh token is kept for a later retry.
    /// Returns the user when the server echoes one in the refresh
    /// response.
    async fn refresh_if_stale(&self, stale_access: Option<&str>) -> ApiResult<Option<User>> {
        let _guard = self.refresh_lock.lock().await;
        let (refresh_token, generation) = {
            let state = self.session.read().expect("session lock");
            if let Some(stale) = stale_access {
                if state.access_token.as_deref() != Some(stale) && state.access_token.is_some() {
                    // Another task already refreshed past the stale token.
                    return Ok(None);
                }
            }
            match &state.refresh_token {
                Some(token) => (token.clone(), state.generation),
                None => return Err(ApiError::session_expired()),
            }
        };
        let body = serde_json::to_vec(&serde_json::json!({"refresh_token": refresh_token}))
            .map_err(|e| ApiError::local(format!("Invalid request: {e}")))?;
        let result: ApiResult<RefreshResponse> = self
            .send_once(
                reqwest::Method::POST,
                "/auth/refresh",
                Some(&body),
                None,
                None,
            )
            .await;
        match result {
            Ok(response) => {
                let Some(new_refresh) = response.refresh_token.clone().filter(|t| !t.is_empty())
                else {
                    // Rotation contract broken: the presented token may
                    // already be rotated out server-side, so keeping it
                    // risks a reuse revocation on next use. Drop the
                    // session and require sign-in.
                    if self.clear_session_if_generation(generation) {
                        self.notify_session_expired();
                    }
                    return Err(ApiError::local(
                        "Invalid API response: refresh response missing refresh_token",
                    ));
                };
                let adopted = {
                    let mut state = self.session.write().expect("session lock");
                    if state.generation != generation {
                        false
                    } else {
                        state.access_token = Some(response.token.clone());
                        state.access_expires_at = Some(expiry_instant(response.expires_in));
                        state.refresh_token = Some(new_refresh.clone());
                        true
                    }
                };
                if adopted {
                    // If persisting fails the persister clears the keyring
                    // entry, so the rotated-out token is never replayed.
                    self.persist_refresh(Some(&new_refresh));
                }
                Ok(response.user)
            }
            Err(error) => {
                if error.is_definitive_auth_rejection()
                    && self.clear_session_if_generation(generation)
                {
                    self.notify_session_expired();
                }
                Err(error)
            }
        }
    }

    /// Refresh the session now (boot restore, SSE reconnect). Serialized
    /// with any concurrent 401-driven refresh.
    pub async fn refresh_session(&self) -> ApiResult<Option<User>> {
        let stale = self.token();
        self.refresh_if_stale(stale.as_deref()).await
    }

    async fn send_once<T: DeserializeOwned>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&[u8]>,
        idempotency_key: Option<&str>,
        bearer: Option<&str>,
    ) -> ApiResult<T> {
        // At most three attempts: an attempt may be answered by the
        // host's anti-bot JS challenge (the request never reaches the
        // API, so replaying it after solving the challenge is safe even
        // for mutations); a transport failure on a GET is retried once
        // with the challenge cookie cleared (stale cookie / transient
        // free-host hiccup must not strand the login page).
        let mut transport_retried = false;
        for attempt in 0..=2 {
            let mut request = self
                .http
                .request(method.clone(), format!("{}{}", self.base_url, path))
                .header("content-type", "application/json")
                .header(
                    "user-agent",
                    concat!("TETHERLAB/", env!("CARGO_PKG_VERSION"), " (native)"),
                );
            if let Some(token) = bearer {
                request = request.bearer_auth(token);
            }
            if let Some(key) = idempotency_key {
                request = request.header("idempotency-key", key);
            }
            if let Some(cookie) = self
                .challenge_cookie
                .read()
                .expect("challenge cookie lock")
                .clone()
            {
                request = request.header("cookie", cookie);
            }
            if let Some(body) = body {
                request = request.body(body.to_vec());
            }
            let response = match request.send().await {
                Ok(response) => response,
                Err(error) => {
                    if method == reqwest::Method::GET && !transport_retried && attempt < 2 {
                        transport_retried = true;
                        *self
                            .challenge_cookie
                            .write()
                            .expect("challenge cookie lock") = None;
                        tokio::time::sleep(Duration::from_millis(800)).await;
                        continue;
                    }
                    return Err(ApiError::network_from(&error));
                }
            };
            let status = response.status().as_u16();
            let text = response
                .text()
                .await
                .map_err(|e| ApiError::network_from(&e))?;
            if attempt < 2 {
                if let Some(cookie) = solve_host_challenge(&text) {
                    *self
                        .challenge_cookie
                        .write()
                        .expect("challenge cookie lock") = Some(cookie);
                    continue;
                }
            }
            if !(200..300).contains(&status) {
                let parsed: Option<serde_json::Value> = serde_json::from_str(&text).ok();
                // Canonical `{error:{code,message}}`; a flat
                // `{code,message}` is also accepted so the machine
                // code (e.g. `insufficient_holding`) is never lost —
                // the UI maps codes to human copy.
                let error = parsed
                    .as_ref()
                    .and_then(|v| v.get("error").or(Some(v)));
                return Err(ApiError {
                    status,
                    code: error
                        .and_then(|e| e.get("code"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("http_error")
                        .to_owned(),
                    message: error
                        .and_then(|e| e.get("message"))
                        .and_then(|v| v.as_str())
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("Request failed ({status})")),
                });
            }
            if text.trim().is_empty() {
                return serde_json::from_str("null")
                    .map_err(|e| ApiError::local(format!("Invalid API response: {e}")));
            }
            return serde_json::from_str(&text)
                .map_err(|e| ApiError::local(format!("Invalid API response: {e}")));
        }
        Err(ApiError::network())
    }

    pub async fn request<T, B>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&B>,
        idempotency_key: Option<&str>,
    ) -> ApiResult<T>
    where
        T: DeserializeOwned,
        B: Serialize + ?Sized,
    {
        let body_bytes = match body {
            Some(body) => Some(
                serde_json::to_vec(body)
                    .map_err(|e| ApiError::local(format!("Invalid request: {e}")))?,
            ),
            None => None,
        };
        let exempt = is_auth_exempt(path);
        let retry_eligible = method == reqwest::Method::GET
            || method == reqwest::Method::HEAD
            || idempotency_key.is_some();

        // Proactive refresh: never send a mutation with a known-expired
        // (or missing) access token when a refresh token is available.
        // This is the one refresh for this request; a subsequent 401 is
        // returned as-is rather than refreshing a second time.
        let mut refreshed = false;
        if !exempt && self.refresh_token().is_some() && self.access_expired_or_missing() {
            refreshed = true;
            let stale = self.token();
            let _ = self.refresh_if_stale(stale.as_deref()).await;
        }

        let bearer = if exempt { None } else { self.token() };
        let result = self
            .send_once(
                method.clone(),
                path,
                body_bytes.as_deref(),
                idempotency_key,
                bearer.as_deref(),
            )
            .await;

        // One serialized refresh + one retry, idempotent/GET only. If the
        // refresh fails (session already cleared + callback fired on
        // definitive rejection), the original 401 is surfaced below.
        if let Err(error) = &result {
            if error.status == 401
                && !exempt
                && retry_eligible
                && !refreshed
                && self.refresh_token().is_some()
                && self.refresh_if_stale(bearer.as_deref()).await.is_ok()
            {
                let bearer = self.token();
                return self
                    .send_once(
                        method,
                        path,
                        body_bytes.as_deref(),
                        idempotency_key,
                        bearer.as_deref(),
                    )
                    .await;
            }
        }
        result
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> ApiResult<T> {
        self.request::<T, serde_json::Value>(reqwest::Method::GET, path, None, None)
            .await
    }

    async fn post<T: DeserializeOwned, B: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &B,
        key: Option<&str>,
    ) -> ApiResult<T> {
        self.request(reqwest::Method::POST, path, Some(body), key)
            .await
    }

    pub async fn health(&self) -> ApiResult<Health> {
        self.get("/health").await
    }
    pub async fn public_config(&self) -> ApiResult<PublicConfig> {
        self.get("/config/public").await
    }
    pub async fn register(
        &self,
        full_name: &str,
        email: &str,
        password: &str,
    ) -> ApiResult<AuthResponse> {
        self.post(
            "/auth/register",
            &serde_json::json!({
                "full_name": full_name, "email": email, "password": password,
                "client_type": "native", "device": device_info()
            }),
            None,
        )
        .await
    }
    pub async fn login(&self, email: &str, password: &str) -> ApiResult<AuthResponse> {
        self.post(
            "/auth/login",
            &serde_json::json!({
                "email": email, "password": password, "client_type": "native",
                "device": device_info()
            }),
            None,
        )
        .await
    }
    /// Complete Google sign-in: exchange the PKCE auth code at
    /// Supabase for a Supabase access token (or use an implicit-flow
    /// token directly as fallback), then exchange that at the
    /// TETHERLAB API (`POST /auth/google`) for a normal server session.
    /// The Supabase token is used once and never stored or logged.
    pub async fn google_exchange(
        &self,
        callback: &AuthCallback,
        verifier: &str,
    ) -> ApiResult<AuthResponse> {
        let fail = || ApiError {
            status: 401,
            code: "google_auth_failed".into(),
            message: "Google sign-in could not be completed. Try again.".into(),
        };
        let supabase_token = match callback {
            AuthCallback::AccessToken(token) => token.clone(),
            AuthCallback::Code(code) => {
                let response = self
                    .http
                    .post(format!("{SUPABASE_URL}/auth/v1/token?grant_type=pkce"))
                    .header("apikey", SUPABASE_PUBLISHABLE_KEY)
                    .bearer_auth(SUPABASE_PUBLISHABLE_KEY)
                    .json(&serde_json::json!({
                        "auth_code": code,
                        "code_verifier": verifier,
                    }))
                    .send()
                    .await
                    .map_err(|e| ApiError::network_from(&e))?;
                if !response.status().is_success() {
                    // Surface Supabase's error_code (never the code or
                    // token) so a failure screenshot is diagnosable:
                    // flow_state_not_found, bad_code_verifier, etc.
                    let status = response.status().as_u16();
                    let body: serde_json::Value =
                        response.json().await.unwrap_or(serde_json::Value::Null);
                    let code = body
                        .get("error_code")
                        .or_else(|| body.get("error"))
                        .and_then(|v| v.as_str())
                        .filter(|c| {
                            !c.is_empty()
                                && c.len() <= 64
                                && c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
                        })
                        .unwrap_or("unknown")
                        .to_string();
                    return Err(ApiError {
                        status,
                        code: format!("supabase_pkce_{code}"),
                        message: format!(
                            "Google sign-in failed at token exchange ({code}). Tap Continue with Google to try again."
                        ),
                    });
                }
                let value: serde_json::Value =
                    response.json().await.map_err(|_| fail())?;
                value
                    .get("access_token")
                    .and_then(|v| v.as_str())
                    .filter(|t| !t.is_empty())
                    .map(str::to_owned)
                    .ok_or_else(fail)?
            }
        };
        self.post(
            "/auth/google",
            &serde_json::json!({
                "supabase_access_token": supabase_token,
                "client_type": "native",
                "device": device_info()
            }),
            None,
        )
        .await
        .map_err(|error| {
            // Live API older than the Google endpoint answers
            // 404 "route not found" — never show that raw.
            if error.status == 404 {
                ApiError {
                    status: 404,
                    code: "server_update_pending".into(),
                    message: "Server update pending. Google sign-in will work once the server is updated — try again later.".into(),
                }
            } else if error.code.is_empty() || error.code == "unauthorized" {
                error
            } else {
                // Append the server error code (no tokens/secrets) so
                // the exact failure stage is visible in a screenshot:
                // google_verify_unreachable, google_token_rejected…
                let code = error.code.clone();
                ApiError {
                    message: format!("{} [{code}]", error.message),
                    ..error
                }
            }
        })
    }
    /// Exchange a Firebase ID token for a server session
    /// (`POST /auth/session`, Firebase token as Bearer, native client
    /// type). The Firebase refresh token is never stored by this client;
    /// only the returned server refresh token is persisted (via
    /// [`Self::adopt_auth`]).
    pub async fn session_sync(&self, firebase_id_token: &str) -> ApiResult<AuthResponse> {
        let body = serde_json::to_vec(&serde_json::json!({"client_type": "native"}))
            .map_err(|e| ApiError::local(format!("Invalid request: {e}")))?;
        self.send_once(
            reqwest::Method::POST,
            "/auth/session",
            Some(&body),
            None,
            Some(firebase_id_token),
        )
        .await
    }
    /// Generic by design: the server response does not reveal whether the
    /// account exists.
    pub async fn forgot_password(&self, email: &str) -> ApiResult<MessageEnvelope> {
        self.post(
            "/auth/forgot-password",
            &serde_json::json!({"email": email}),
            None,
        )
        .await
    }
    /// Complete a password reset. On success the server revokes existing
    /// sessions, so any local session is cleared too.
    pub async fn reset_password(
        &self,
        token: &str,
        new_password: &str,
    ) -> ApiResult<MessageEnvelope> {
        let generation = self.generation();
        let result = self
            .post::<serde_json::Value, _>(
                "/auth/reset-password",
                &serde_json::json!({"token": token, "new_password": new_password}),
                None,
            )
            .await
            .map(|value| MessageEnvelope {
                message: value
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_owned(),
            });
        if result.is_ok() {
            self.clear_session_if_generation(generation);
        }
        result
    }
    /// Revoke this session server-side by refresh token. The local
    /// session is cleared regardless of the server result; a newer
    /// sign-in that replaced this session is left untouched.
    pub async fn logout(&self) -> ApiResult<()> {
        let (refresh_token, generation) = {
            let state = self.session.read().expect("session lock");
            (state.refresh_token.clone(), state.generation)
        };
        let result = match refresh_token {
            Some(refresh_token) => {
                let body = serde_json::to_vec(&serde_json::json!({"refresh_token": refresh_token}))
                    .map_err(|e| ApiError::local(format!("Invalid request: {e}")))?;
                self.send_once::<serde_json::Value>(
                    reqwest::Method::POST,
                    "/auth/logout",
                    Some(&body),
                    None,
                    None,
                )
                .await
                .map(|_| ())
            }
            None => Ok(()),
        };
        self.clear_session_if_generation(generation);
        result
    }
    /// Revoke every session for the account (Bearer access token). The
    /// local session is cleared regardless of the server result.
    pub async fn logout_all(&self) -> ApiResult<()> {
        let generation = self.generation();
        let result = self
            .post::<serde_json::Value, _>("/auth/logout-all", &serde_json::json!({}), None)
            .await
            .map(|_| ());
        self.clear_session_if_generation(generation);
        result
    }
    pub async fn me(&self) -> ApiResult<UserEnvelope> {
        self.get("/auth/me").await
    }
    pub async fn update_me(&self, full_name: &str) -> ApiResult<UserEnvelope> {
        self.request(
            reqwest::Method::PATCH,
            "/auth/me",
            Some(&serde_json::json!({"full_name": full_name})),
            None,
        )
        .await
    }
    /// On success the server revokes all sessions (including this one),
    /// so the local session is cleared and the app returns to sign-in.
    pub async fn change_password(&self, current: &str, new: &str) -> ApiResult<MessageEnvelope> {
        let generation = self.generation();
        let result = self
            .post(
                "/auth/change-password",
                &serde_json::json!({"current_password": current, "new_password": new}),
                None,
            )
            .await;
        if result.is_ok() {
            self.clear_session_if_generation(generation);
        }
        result
    }

    pub async fn products(&self, query: &str) -> ApiResult<Paginated<Product>> {
        self.get(&format!("/catalogue/products{query}")).await
    }
    pub async fn networks(&self) -> ApiResult<Items<NetworkConfig>> {
        self.get("/networks").await
    }
    pub async fn dashboard(&self, range: &str) -> ApiResult<DashboardStats> {
        self.get(&format!("/dashboard?range={}", percent_encode(range)))
            .await
    }
    pub async fn announcements(&self) -> ApiResult<Items<Announcement>> {
        self.get("/announcements").await
    }
    pub async fn run_simulation(
        &self,
        product_id: &str,
        key: &str,
        duration_days: i64,
    ) -> ApiResult<SimulationEnvelope> {
        self.post(
            "/simulations",
            &serde_json::json!({"product_id": product_id, "duration_days": duration_days}),
            Some(key),
        )
        .await
    }
    pub async fn simulations(&self, query: &str) -> ApiResult<Paginated<SimulationRun>> {
        self.get(&format!("/simulations{query}")).await
    }
    pub async fn testnet_records(&self) -> ApiResult<Items<TestnetRecord>> {
        self.get("/testnet/records").await
    }
    pub async fn wallet(&self) -> ApiResult<WalletEnvelope> {
        self.get("/wallet").await
    }
    /// Resolve a receiver by email before sending. Errors keep their
    /// server code in `ApiError.code`: `receiver_not_found` (404),
    /// `self_transfer` (422).
    pub async fn lookup_receiver(&self, email: &str) -> ApiResult<TransferLookup> {
        self.post(
            "/transfers/lookup",
            &serde_json::json!({"email": email.trim()}),
            None,
        )
        .await
    }
    /// Send F USDT to another TETHERLAB user. `source` is `"holding"`
    /// (with `network`, e.g. `"TRC20"`) or `"balance"` (buying balance,
    /// `network: None`). `key` is the Idempotency-Key: generate one per
    /// user attempt with [`new_idempotency_key`] and reuse the SAME key
    /// on retry so a replay cannot double-send. Error codes:
    /// `insufficient_holding`, `insufficient_balance`, `daily_limit`,
    /// `self_transfer` (422), `receiver_not_found` (404).
    pub async fn send_transfer(
        &self,
        receiver_email: &str,
        amount: f64,
        source: &str,
        network: Option<&str>,
        key: &str,
    ) -> ApiResult<SendTransferResponse> {
        let request = SendTransferRequest {
            receiver_email: receiver_email.trim().to_owned(),
            amount,
            source: source.to_owned(),
            network: network.map(|n| n.to_owned()),
        };
        self.post("/transfers/send", &request, Some(key)).await
    }
    /// Recent transfers, newest first (first page). Older servers
    /// without the route return an error — callers that only decorate
    /// a page should treat that as an empty list.
    pub async fn transfers(&self) -> ApiResult<Paginated<Transfer>> {
        self.transfers_page("?page=1&page_size=20").await
    }
    pub async fn transfers_page(&self, query: &str) -> ApiResult<Paginated<Transfer>> {
        self.get(&format!("/transfers{query}")).await
    }
    pub async fn ledger(&self, query: &str) -> ApiResult<Paginated<LedgerEntry>> {
        self.get(&format!("/wallet/ledger{query}")).await
    }
    pub async fn credit_requests(&self, query: &str) -> ApiResult<Paginated<CreditRequest>> {
        self.get(&format!("/wallet/credit-requests{query}")).await
    }
    #[allow(clippy::too_many_arguments)]
    pub async fn request_credits(
        &self,
        amount: i64,
        reason: &str,
        tx_hash: &str,
        screenshot_base64: &str,
        screenshot_mime: &str,
        key: &str,
    ) -> ApiResult<CreditRequestEnvelope> {
        self.post(
            "/wallet/credit-requests",
            &serde_json::json!({"amount": amount, "reason": reason, "tx_hash": tx_hash,
                "screenshot_base64": screenshot_base64, "screenshot_mime": screenshot_mime}),
            Some(key),
        )
        .await
    }
    pub async fn notifications(&self, query: &str) -> ApiResult<Paginated<NotificationItem>> {
        self.get(&format!("/notifications{query}")).await
    }
    pub async fn mark_notification_read(&self, id: &str) -> ApiResult<OkEnvelope> {
        self.post(
            &format!("/notifications/{}/read", percent_encode(id)),
            &serde_json::json!({}),
            None,
        )
        .await
    }
    pub async fn mark_all_notifications_read(&self) -> ApiResult<OkEnvelope> {
        self.post("/notifications/read-all", &serde_json::json!({}), None)
            .await
    }
    pub async fn plans(&self) -> ApiResult<Items<SubscriptionPlan>> {
        self.get("/payments/plans").await
    }
    pub async fn subscription_plans(&self) -> ApiResult<Items<SubscriptionPlan>> {
        self.get("/subscription/plans").await
    }
    pub async fn subscription(&self) -> ApiResult<SubscriptionState> {
        self.get("/subscription").await
    }
    pub async fn purchase_subscription(&self, plan_id: &str, key: &str) -> ApiResult<PurchaseEnvelope> {
        self.post("/subscription/purchase", &serde_json::json!({"plan_id": plan_id}), Some(key)).await
    }
    pub async fn messages(&self) -> ApiResult<MessagesState> {
        self.get("/messages").await
    }
    pub async fn send_message(&self, body: &str) -> ApiResult<MessageEnvelope2> {
        self.post("/messages", &serde_json::json!({"body": body}), None).await
    }
    pub async fn read_messages(&self) -> ApiResult<OkEnvelope> {
        self.post("/messages/read", &serde_json::json!({}), None).await
    }
    pub async fn invoices(&self, query: &str) -> ApiResult<Paginated<PaymentInvoice>> {
        self.get(&format!("/payments/invoices{query}")).await
    }
    pub async fn create_invoice(
        &self,
        plan_id: &str,
        network: &str,
        key: &str,
    ) -> ApiResult<InvoiceEnvelope> {
        self.post(
            "/payments/invoices",
            &serde_json::json!({"plan_id": plan_id, "network": network}),
            Some(key),
        )
        .await
    }
    /// Development-only: asks the local API's labelled test-double provider
    /// to deliver a signed test webhook through the real verification path.
    /// Compiled out of release builds unless the `dev-tools` feature is on,
    /// so a production binary cannot approve a test payment. Backend
    /// payment verification itself is unchanged.
    #[cfg(any(debug_assertions, feature = "dev-tools"))]
    pub async fn simulate_verified_test_webhook(
        &self,
        invoice_id: &str,
    ) -> ApiResult<InvoiceEnvelope> {
        self.post(
            &format!(
                "/payments/invoices/{}/simulate-verified-webhook",
                percent_encode(invoice_id)
            ),
            &serde_json::json!({}),
            None,
        )
        .await
    }

    /// Firebase Auth REST, only when the API reports auth_mode=firebase.
    /// The web API key is a public client identifier; privileged operations
    /// still go through the Rust API with ID-token verification. The
    /// returned Firebase refresh token is deliberately not stored: the ID
    /// token is exchanged once via [`Self::session_sync`] for a server
    /// session whose refresh token is the only persisted credential.
    pub async fn firebase_auth(
        &self,
        api_key: &str,
        endpoint: &str,
        body: serde_json::Value,
    ) -> ApiResult<serde_json::Value> {
        let url = format!(
            "https://identitytoolkit.googleapis.com/v1/accounts:{endpoint}?key={}",
            percent_encode(api_key)
        );
        let response = self
            .http
            .post(url)
            .json(&body)
            .send()
            .await
            .map_err(|_| ApiError::network())?;
        let status = response.status().as_u16();
        let value: serde_json::Value = response
            .json()
            .await
            .map_err(|_| ApiError::local("Invalid Firebase authentication response"))?;
        if !(200..300).contains(&status) {
            return Err(ApiError {
                status,
                code: "firebase_auth".into(),
                message: value
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("Firebase authentication failed")
                    .to_owned(),
            });
        }
        Ok(value)
    }

    /// SSE stream. Authenticates with the `Authorization` header only
    /// (never a query-string token). Refreshes proactively when the
    /// access token is known-expired, and on a 401 refreshes once
    /// (serialized with other refreshes) and reconnects once. Calls
    /// `on_update` for each `update` event. Returns when the stream
    /// ends/errors; caller owns reconnect/polling policy and abort.
    pub async fn events<F: FnMut() + Send>(&self, mut on_update: F) -> ApiResult<()> {
        // Ensure the host anti-bot cookie is solved before streaming;
        // the stream itself cannot replay a challenge response.
        let _ = self.health().await;
        for attempt in 0..=1 {
            if attempt == 0 && self.refresh_token().is_some() && self.access_expired_or_missing() {
                let stale = self.token();
                let _ = self.refresh_if_stale(stale.as_deref()).await;
            }
            let bearer = self.token();
            let mut request = self
                .http
                .get(format!("{}/events", self.base_url))
                .header("accept", "text/event-stream");
            if let Some(token) = &bearer {
                request = request.bearer_auth(token);
            }
            if let Some(cookie) = self
                .challenge_cookie
                .read()
                .expect("challenge cookie lock")
                .clone()
            {
                request = request.header("cookie", cookie);
            }
            let response = request.send().await.map_err(|_| ApiError::network())?;
            let status = response.status().as_u16();
            if status == 401 && attempt == 0 && self.refresh_token().is_some() {
                // Reconnect once with a rotated access token. A definitive
                // refresh rejection clears the session and fires the
                // expired callback inside refresh_if_stale.
                match self.refresh_if_stale(bearer.as_deref()).await {
                    Ok(_) => continue,
                    Err(error) => return Err(error),
                }
            }
            if !response.status().is_success() {
                return Err(ApiError {
                    status,
                    code: "sse_error".into(),
                    message: "Realtime connection failed".into(),
                });
            }
            let mut stream = response.bytes_stream();
            let mut buffer = String::new();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|_| ApiError::network())?;
                buffer.push_str(&String::from_utf8_lossy(&chunk));
                while let Some(pos) = buffer.find("\n\n") {
                    let event: String = buffer.drain(..pos + 2).collect();
                    if event.lines().any(|line| line.trim() == "event: update") {
                        on_update();
                    }
                }
                if buffer.len() > 64 * 1024 {
                    buffer.clear();
                }
            }
            return Ok(());
        }
        Ok(())
    }
}

/// Solve the InfinityFree/iFastNet anti-bot JS challenge served to
/// non-browser clients of our own live host. The page embeds
/// `a=toNumbers("<key>"),b=toNumbers("<iv>"),c=toNumbers("<cipher>")`
/// and sets `document.cookie="__test="+toHex(slowAES.decrypt(c,2,a,b))`
/// (AES-128-CBC, no padding). Returns the `name=value` cookie pair, or
/// `None` when the body is not a challenge page. This only lets the
/// official native client reach its own server; API auth/RBAC are
/// unchanged and still enforced server-side.
fn solve_host_challenge(body: &str) -> Option<String> {
    if !body.contains("slowAES.decrypt") {
        return None;
    }
    let mut hexes = Vec::new();
    let mut rest = body;
    while let Some(pos) = rest.find("toNumbers(\"") {
        rest = &rest[pos + "toNumbers(\"".len()..];
        let end = rest.find('"')?;
        hexes.push(&rest[..end]);
        rest = &rest[end..];
        if hexes.len() == 3 {
            break;
        }
    }
    if hexes.len() != 3 {
        return None;
    }
    let key = decode_hex_16(hexes[0])?;
    let iv = decode_hex_16(hexes[1])?;
    let cipher = decode_hex_16(hexes[2])?;
    let plain = aes128_cbc_decrypt_block(&key, &iv, &cipher);
    let name = body
        .split("document.cookie=\"")
        .nth(1)?
        .split('=')
        .next()?
        .trim();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    let value: String = plain.iter().map(|b| format!("{b:02x}")).collect();
    Some(format!("{name}={value}"))
}

fn decode_hex_16(hex: &str) -> Option<[u8; 16]> {
    if hex.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// Minimal AES-128 single-block CBC decrypt (challenge payload only).
/// S-boxes are generated from GF(2^8) arithmetic to avoid table typos.
fn aes128_cbc_decrypt_block(key: &[u8; 16], iv: &[u8; 16], cipher: &[u8; 16]) -> [u8; 16] {
    fn gf_mul(mut a: u8, mut b: u8) -> u8 {
        let mut p = 0u8;
        for _ in 0..8 {
            if b & 1 != 0 {
                p ^= a;
            }
            let hi = a & 0x80;
            a <<= 1;
            if hi != 0 {
                a ^= 0x1b;
            }
            b >>= 1;
        }
        p
    }
    fn gf_inv(a: u8) -> u8 {
        if a == 0 {
            return 0;
        }
        // a^254 in GF(2^8)
        let mut result = 1u8;
        let mut base = a;
        let mut exp = 254u16;
        while exp > 0 {
            if exp & 1 == 1 {
                result = gf_mul(result, base);
            }
            base = gf_mul(base, base);
            exp >>= 1;
        }
        result
    }
    let mut sbox = [0u8; 256];
    let mut inv_sbox = [0u8; 256];
    for (i, slot) in sbox.iter_mut().enumerate() {
        let inv = gf_inv(i as u8);
        let s = inv
            ^ inv.rotate_left(1)
            ^ inv.rotate_left(2)
            ^ inv.rotate_left(3)
            ^ inv.rotate_left(4)
            ^ 0x63;
        *slot = s;
        inv_sbox[s as usize] = i as u8;
    }
    // Key expansion: 11 round keys, column-major state.
    let mut w = [[0u8; 4]; 44];
    for i in 0..4 {
        w[i] = [key[4 * i], key[4 * i + 1], key[4 * i + 2], key[4 * i + 3]];
    }
    let mut rcon = 1u8;
    for i in 4..44 {
        let mut temp = w[i - 1];
        if i % 4 == 0 {
            temp = [
                sbox[temp[1] as usize] ^ rcon,
                sbox[temp[2] as usize],
                sbox[temp[3] as usize],
                sbox[temp[0] as usize],
            ];
            rcon = gf_mul(rcon, 2);
        }
        for j in 0..4 {
            w[i][j] = w[i - 4][j] ^ temp[j];
        }
    }
    let mut state = *cipher; // state[r + 4c]
    let add_round_key = |state: &mut [u8; 16], round: usize| {
        for c in 0..4 {
            for r in 0..4 {
                state[r + 4 * c] ^= w[round * 4 + c][r];
            }
        }
    };
    add_round_key(&mut state, 10);
    for round in (1..10).rev() {
        // InvShiftRows
        let old = state;
        for r in 0..4 {
            for c in 0..4 {
                state[r + 4 * c] = old[r + 4 * ((c + 4 - r) % 4)];
            }
        }
        // InvSubBytes
        for b in state.iter_mut() {
            *b = inv_sbox[*b as usize];
        }
        add_round_key(&mut state, round);
        // InvMixColumns
        for c in 0..4 {
            let col = [
                state[4 * c],
                state[4 * c + 1],
                state[4 * c + 2],
                state[4 * c + 3],
            ];
            state[4 * c] =
                gf_mul(col[0], 14) ^ gf_mul(col[1], 11) ^ gf_mul(col[2], 13) ^ gf_mul(col[3], 9);
            state[4 * c + 1] =
                gf_mul(col[0], 9) ^ gf_mul(col[1], 14) ^ gf_mul(col[2], 11) ^ gf_mul(col[3], 13);
            state[4 * c + 2] =
                gf_mul(col[0], 13) ^ gf_mul(col[1], 9) ^ gf_mul(col[2], 14) ^ gf_mul(col[3], 11);
            state[4 * c + 3] =
                gf_mul(col[0], 11) ^ gf_mul(col[1], 13) ^ gf_mul(col[2], 9) ^ gf_mul(col[3], 14);
        }
    }
    let old = state;
    for r in 0..4 {
        for c in 0..4 {
            state[r + 4 * c] = old[r + 4 * ((c + 4 - r) % 4)];
        }
    }
    for b in state.iter_mut() {
        *b = inv_sbox[*b as usize];
    }
    add_round_key(&mut state, 0);
    for i in 0..16 {
        state[i] ^= iv[i];
    }
    state
}

/// Access-token expiry instant from `expires_in` seconds (900 per the
/// Phase 6C contract when the field is absent).
fn expiry_instant(expires_in: Option<u64>) -> Instant {
    Instant::now() + Duration::from_secs(expires_in.unwrap_or(900))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn host_challenge_solver_matches_live_vector() {
        // Captured from https://tetherlab.gt.tc/api/health 2026-12-19;
        // AES-128-CBC decrypt verified against openssl + live server.
        let body = r#"<html><body><script>var a=toNumbers("f655ba9d09a112d4968c63579db590b4"),b=toNumbers("98344c2eee86c3994890592585b49f80"),c=toNumbers("11ad96f702dbe70e11f85fcb7314c8dd");document.cookie="__test="+toHex(slowAES.decrypt(c,2,a,b))+"; path=/";</script></body></html>"#;
        assert_eq!(
            solve_host_challenge(body).as_deref(),
            Some("__test=e992caadbfca7fc6d061a79719d336b8")
        );
        assert_eq!(solve_host_challenge(r#"{"status":"ok"}"#), None);
    }

    #[test]
    fn query_encoding_matches_shared_client() {
        assert_eq!(
            query_string(&[
                ("search", Some("a b&c".into())),
                ("empty", Some(String::new())),
                ("none", None),
                ("page", Some("2".into())),
            ]),
            "?search=a%20b%26c&page=2"
        );
    }

    #[test]
    fn idempotency_keys_are_unique_uuids() {
        let a = new_idempotency_key();
        let b = new_idempotency_key();
        assert_ne!(a, b);
        assert!(uuid::Uuid::parse_str(&a).is_ok());
    }

    #[test]
    fn auth_exempt_paths() {
        for path in [
            "/health",
            "/config/public",
            "/auth/login",
            "/auth/register",
            "/auth/refresh",
            "/auth/forgot-password",
            "/auth/reset-password",
            "/auth/logout",
        ] {
            assert!(is_auth_exempt(path), "{path}");
        }
        for path in ["/auth/me", "/auth/logout-all", "/auth/session", "/events"] {
            assert!(!is_auth_exempt(path), "{path}");
        }
    }

    fn user_json() -> String {
        r#"{"id":"u1","email":"ada@example.com","full_name":"Ada","role":"user","status":"active","email_verified":true,"auth_provider":"local","subscription_tier":"free","subscription_expires_at":null,"created_at":"2026-01-01T00:00:00Z","last_login_at":null}"#
            .to_owned()
    }

    fn auth_json(access: &str, refresh: &str) -> String {
        format!(
            r#"{{"token":"{access}","user":{},"expires_in":900,"refresh_token":"{refresh}"}}"#,
            user_json()
        )
    }

    fn refresh_json(access: &str, refresh: &str) -> String {
        format!(r#"{{"token":"{access}","expires_in":900,"refresh_token":"{refresh}"}}"#)
    }

    fn error_json(code: &str) -> String {
        format!(r#"{{"error":{{"code":"{code}","message":"{code}"}}}}"#)
    }

    type Responder = Arc<dyn Fn(&str, &str) -> (u16, String) + Send + Sync>;

    struct TestServer {
        base: String,
        requests: Arc<Mutex<Vec<String>>>,
    }

    impl TestServer {
        fn requests_to(&self, path: &str) -> Vec<String> {
            self.requests
                .lock()
                .unwrap()
                .iter()
                .filter(|request| request_path(request) == path)
                .cloned()
                .collect()
        }
        fn total_requests(&self) -> usize {
            self.requests.lock().unwrap().len()
        }
    }

    fn request_path(request: &str) -> &str {
        request
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or("")
    }

    fn has_bearer(request: &str, token: &str) -> bool {
        request
            .to_lowercase()
            .contains(&format!("authorization: bearer {token}"))
    }

    /// Minimal one-request-per-connection HTTP server for client tests.
    async fn start_server(responder: Responder, refresh_delay_ms: u64) -> TestServer {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let requests: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let recorded = requests.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let responder = responder.clone();
                let recorded = recorded.clone();
                tokio::spawn(async move {
                    let mut buffer = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let request = loop {
                        let read = socket.read(&mut chunk).await.unwrap_or(0);
                        if read == 0 {
                            break String::from_utf8_lossy(&buffer).into_owned();
                        }
                        buffer.extend_from_slice(&chunk[..read]);
                        let text = String::from_utf8_lossy(&buffer).into_owned();
                        if let Some(header_end) = text.find("\r\n\r\n") {
                            let content_length = text[..header_end]
                                .lines()
                                .find_map(|line| {
                                    let (name, value) = line.split_once(':')?;
                                    name.eq_ignore_ascii_case("content-length")
                                        .then(|| value.trim().parse::<usize>().ok())
                                        .flatten()
                                })
                                .unwrap_or(0);
                            if text.len() >= header_end + 4 + content_length {
                                break text;
                            }
                        }
                    };
                    let path = request_path(&request).to_owned();
                    recorded.lock().unwrap().push(request.clone());
                    if path == "/auth/refresh" && refresh_delay_ms > 0 {
                        tokio::time::sleep(Duration::from_millis(refresh_delay_ms)).await;
                    }
                    let (status, body) = responder(&path, &request);
                    let content_type = if path == "/events" && status == 200 {
                        "text/event-stream"
                    } else {
                        "application/json"
                    };
                    let response = format!(
                        "HTTP/1.1 {status} X\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        TestServer { base, requests }
    }

    fn client_with_session(server: &TestServer) -> (ApiClient, Arc<Mutex<Vec<Option<String>>>>) {
        let api = ApiClient::new(server.base.clone());
        let persisted: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let recorded = persisted.clone();
        api.set_refresh_persister(move |token| {
            recorded.lock().unwrap().push(token.map(str::to_owned));
            true
        });
        {
            let mut state = api.session.write().unwrap();
            state.access_token = Some("access-1".into());
            state.refresh_token = Some("refresh-1".into());
            state.access_expires_at = None;
        }
        (api, persisted)
    }

    #[tokio::test]
    async fn get_401_refreshes_once_retries_and_persists_rotation() {
        let me_calls = Arc::new(AtomicUsize::new(0));
        let counter = me_calls.clone();
        let server = start_server(
            Arc::new(move |path, _request| match path {
                "/auth/me" => {
                    if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                        (401, error_json("unauthorized"))
                    } else {
                        (200, format!(r#"{{"user":{}}}"#, user_json()))
                    }
                }
                "/auth/refresh" => (200, refresh_json("access-2", "refresh-2")),
                _ => (404, error_json("not_found")),
            }),
            0,
        )
        .await;
        let (api, persisted) = client_with_session(&server);

        let envelope = api.me().await.unwrap();
        assert_eq!(envelope.user.email, "ada@example.com");
        assert_eq!(api.token().as_deref(), Some("access-2"));
        assert_eq!(api.refresh_token().as_deref(), Some("refresh-2"));
        assert_eq!(
            persisted.lock().unwrap().as_slice(),
            [Some("refresh-2".to_owned())]
        );

        let me = server.requests_to("/auth/me");
        assert_eq!(me.len(), 2);
        assert!(has_bearer(&me[0], "access-1"));
        assert!(has_bearer(&me[1], "access-2"));
        let refresh = server.requests_to("/auth/refresh");
        assert_eq!(refresh.len(), 1);
        assert!(refresh[0].contains(r#""refresh_token":"refresh-1""#));
        assert!(!refresh[0].to_lowercase().contains("authorization:"));
    }

    #[tokio::test]
    async fn concurrent_401s_rotate_exactly_once() {
        let server = start_server(
            Arc::new(move |path, request| match path {
                "/auth/me" => {
                    if has_bearer(request, "access-2") {
                        (200, format!(r#"{{"user":{}}}"#, user_json()))
                    } else {
                        (401, error_json("unauthorized"))
                    }
                }
                "/auth/refresh" => (200, refresh_json("access-2", "refresh-2")),
                _ => (404, error_json("not_found")),
            }),
            50,
        )
        .await;
        let (api, persisted) = client_with_session(&server);

        let (a, b, c, d) = tokio::join!(api.me(), api.me(), api.me(), api.me());
        for result in [a, b, c, d] {
            assert_eq!(result.unwrap().user.email, "ada@example.com");
        }
        assert_eq!(server.requests_to("/auth/refresh").len(), 1);
        assert_eq!(persisted.lock().unwrap().len(), 1);
        assert_eq!(api.refresh_token().as_deref(), Some("refresh-2"));
    }

    #[tokio::test]
    async fn mutation_without_idempotency_key_is_not_replayed() {
        let server = start_server(
            Arc::new(move |_path, _request| (401, error_json("unauthorized"))),
            0,
        )
        .await;
        let (api, _persisted) = client_with_session(&server);

        let error = api.mark_all_notifications_read().await.unwrap_err();
        assert_eq!(error.status, 401);
        assert_eq!(server.total_requests(), 1, "no refresh, no replay");
        assert_eq!(api.refresh_token().as_deref(), Some("refresh-1"));
    }

    #[tokio::test]
    async fn mutation_with_idempotency_key_retries_after_refresh() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let server = start_server(
            Arc::new(move |path, _request| match path {
                "/simulations" => {
                    if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                        (401, error_json("unauthorized"))
                    } else {
                        (200, r#"{"ok":true}"#.to_owned())
                    }
                }
                "/auth/refresh" => (200, refresh_json("access-2", "refresh-2")),
                _ => (404, error_json("not_found")),
            }),
            0,
        )
        .await;
        let (api, _persisted) = client_with_session(&server);

        let value: serde_json::Value = api
            .request(
                reqwest::Method::POST,
                "/simulations",
                Some(&serde_json::json!({"product_id": "p1"})),
                Some("key-1"),
            )
            .await
            .unwrap();
        assert_eq!(value["ok"], true);
        let simulations = server.requests_to("/simulations");
        assert_eq!(simulations.len(), 2);
        assert!(simulations
            .iter()
            .all(|request| request.to_lowercase().contains("idempotency-key: key-1")));
        assert_eq!(server.requests_to("/auth/refresh").len(), 1);
    }

    #[tokio::test]
    async fn known_expired_access_refreshes_before_sending_mutation() {
        let server = start_server(
            Arc::new(move |path, request| match path {
                "/notifications/read-all" => {
                    if has_bearer(request, "access-2") {
                        (200, r#"{"ok":true}"#.to_owned())
                    } else {
                        (401, error_json("unauthorized"))
                    }
                }
                "/auth/refresh" => (200, refresh_json("access-2", "refresh-2")),
                _ => (404, error_json("not_found")),
            }),
            0,
        )
        .await;
        let (api, _persisted) = client_with_session(&server);
        // Access token already expired (expires_in 0 at adopt time).
        let auth: AuthResponse = serde_json::from_str(&format!(
            r#"{{"token":"access-1","user":{},"expires_in":0,"refresh_token":"refresh-1"}}"#,
            user_json()
        ))
        .unwrap();
        assert!(api.adopt_auth(&auth));

        api.mark_all_notifications_read().await.unwrap();
        assert_eq!(server.requests_to("/notifications/read-all").len(), 1);
        assert_eq!(server.requests_to("/auth/refresh").len(), 1);
    }

    #[tokio::test]
    async fn refresh_rejection_clears_session_and_notifies() {
        let server = start_server(
            Arc::new(move |_path, _request| (401, error_json("unauthorized"))),
            0,
        )
        .await;
        let (api, persisted) = client_with_session(&server);
        let expired = Arc::new(AtomicBool::new(false));
        let flag = expired.clone();
        api.set_on_session_expired(move || flag.store(true, Ordering::SeqCst));

        // Old pre-6C access token stored as refresh token lands here too:
        // refresh is rejected, entry cleared, app sent to sign-in.
        let error = api.me().await.unwrap_err();
        assert_eq!(error.status, 401);
        assert_eq!(api.token(), None);
        assert_eq!(api.refresh_token(), None);
        assert_eq!(persisted.lock().unwrap().as_slice(), [None]);
        assert!(expired.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn refresh_network_failure_keeps_stored_token() {
        // Nothing listening: refresh fails at transport level.
        let api = ApiClient::new("http://127.0.0.1:1");
        let persisted: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let recorded = persisted.clone();
        api.set_refresh_persister(move |token| {
            recorded.lock().unwrap().push(token.map(str::to_owned));
            true
        });
        api.set_refresh_token(Some("refresh-1".into()));
        let error = api.refresh_session().await.unwrap_err();
        assert_eq!(error.status, 0);
        assert_eq!(api.refresh_token().as_deref(), Some("refresh-1"));
        assert!(persisted.lock().unwrap().is_empty());
    }

        #[test]
    fn pkce_challenge_is_s256_of_verifier() {
        use sha2::Digest;
        let pkce = new_pkce();
        assert_eq!(pkce.verifier.len(), 43);
        assert_eq!(
            pkce.challenge,
            base64url(&sha2::Sha256::digest(pkce.verifier.as_bytes()))
        );
        assert!(!pkce.verifier.contains(['+', '/', '=']));
        // RFC 7636 appendix B vector.
        assert_eq!(
            base64url(&sha2::Sha256::digest(
                b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"
            )),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn google_authorize_url_and_callback_parse() {
        let url = google_authorize_url("tetherlab://auth-callback", "abc-DEF_123");
        assert!(url.starts_with(
            "https://xgnihnwkkwfukhvmxerz.supabase.co/auth/v1/authorize?provider=google"
        ));
        assert_eq!(
            url,
            "https://xgnihnwkkwfukhvmxerz.supabase.co/auth/v1/authorize?provider=google&flow_type=pkce&redirect_to=tetherlab%3A%2F%2Fauth-callback&code_challenge=abc-DEF_123&code_challenge_method=S256"
        );
        // Desktop loopback redirect encodes exactly as allowlisted.
        let desktop = google_authorize_url("http://localhost:8765/auth-callback", "abc");
        assert!(desktop.contains("flow_type=pkce"));
        assert!(desktop.contains("redirect_to=http%3A%2F%2Flocalhost%3A8765%2Fauth-callback"));
        assert!(desktop.contains("code_challenge_method=S256"));
        assert!(!desktop.contains("code_challenge_method=s256"));
        assert_eq!(
            parse_auth_callback("tetherlab://auth-callback?code=xyz%2B1").unwrap(),
            AuthCallback::Code("xyz+1".into())
        );
        assert_eq!(
            parse_auth_callback("/auth-callback?code=abc&state=1").unwrap(),
            AuthCallback::Code("abc".into())
        );
        // Implicit-flow fragment fallback (v0.1.38 desktop bug shape).
        assert_eq!(
            parse_auth_callback(
                "/auth-callback#access_token=tok123&expires_in=3600&token_type=bearer"
            )
            .unwrap(),
            AuthCallback::AccessToken("tok123".into())
        );
        assert_eq!(
            parse_auth_callback("tetherlab://auth-callback#access_token=tok456").unwrap(),
            AuthCallback::AccessToken("tok456".into())
        );
        assert!(parse_auth_callback("tetherlab://auth-callback?error=access_denied")
            .unwrap_err()
            .contains("cancelled"));
        assert!(parse_auth_callback("tetherlab://auth-callback").is_err());
    }

#[tokio::test]
    async fn login_sends_native_client_type_without_bearer() {
        let server = start_server(
            Arc::new(move |path, _request| match path {
                "/auth/login" => (200, auth_json("access-1", "refresh-1")),
                _ => (404, error_json("not_found")),
            }),
            0,
        )
        .await;
        let api = ApiClient::new(server.base.clone());
        api.set_token(Some("stale-access".into()));

        let auth = api.login("ada@example.com", "Password-123").await.unwrap();
        assert_eq!(auth.expires_in, Some(900));
        assert_eq!(auth.refresh_token.as_deref(), Some("refresh-1"));
        let login = server.requests_to("/auth/login");
        assert_eq!(login.len(), 1);
        assert!(login[0].contains(r#""client_type":"native""#));
        assert!(!login[0].to_lowercase().contains("authorization:"));
    }

    #[tokio::test]
    async fn session_sync_exchanges_firebase_token_for_server_session() {
        let server = start_server(
            Arc::new(move |path, _request| match path {
                "/auth/session" => (200, auth_json("access-1", "refresh-1")),
                _ => (404, error_json("not_found")),
            }),
            0,
        )
        .await;
        let api = ApiClient::new(server.base.clone());
        let auth = api.session_sync("firebase-id-token").await.unwrap();
        assert_eq!(auth.refresh_token.as_deref(), Some("refresh-1"));
        let sync = server.requests_to("/auth/session");
        assert_eq!(sync.len(), 1);
        assert!(has_bearer(&sync[0], "firebase-id-token"));
        assert!(sync[0].contains(r#""client_type":"native""#));
        // Firebase token itself is not adopted as the session token.
        assert_eq!(api.token(), None);
    }

    #[tokio::test]
    async fn logout_sends_refresh_token_and_clears_even_on_error() {
        let server = start_server(
            Arc::new(move |_path, _request| (500, error_json("internal"))),
            0,
        )
        .await;
        let (api, persisted) = client_with_session(&server);

        assert!(api.logout().await.is_err());
        let logout = server.requests_to("/auth/logout");
        assert_eq!(logout.len(), 1);
        assert!(logout[0].contains(r#""refresh_token":"refresh-1""#));
        assert_eq!(api.token(), None);
        assert_eq!(api.refresh_token(), None);
        assert_eq!(persisted.lock().unwrap().as_slice(), [None]);
    }

    #[tokio::test]
    async fn change_password_and_reset_clear_local_session() {
        let server = start_server(
            Arc::new(move |path, _request| match path {
                "/auth/change-password" | "/auth/reset-password" => {
                    (200, r#"{"message":"done"}"#.to_owned())
                }
                _ => (404, error_json("not_found")),
            }),
            0,
        )
        .await;
        let (api, persisted) = client_with_session(&server);
        api.change_password("Old-password-1", "New-password-1")
            .await
            .unwrap();
        assert_eq!(api.token(), None);
        assert_eq!(api.refresh_token(), None);

        let (api, _persisted) = client_with_session(&server);
        api.reset_password("reset-token", "New-password-1")
            .await
            .unwrap();
        assert_eq!(api.refresh_token(), None);
        let reset = server.requests_to("/auth/reset-password");
        assert!(reset[0].contains(r#""token":"reset-token""#));
        assert!(reset[0].contains(r#""new_password":"New-password-1""#));
        assert!(!reset[0].to_lowercase().contains("authorization:"));
        assert_eq!(persisted.lock().unwrap().as_slice(), [None]);
    }

    #[tokio::test]
    async fn sse_uses_header_only_and_refreshes_on_401() {
        let events_calls = Arc::new(AtomicUsize::new(0));
        let counter = events_calls.clone();
        let server = start_server(
            Arc::new(move |path, _request| match path {
                "/events" => {
                    if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                        (401, error_json("unauthorized"))
                    } else {
                        (200, "event: update\ndata: {}\n\n".to_owned())
                    }
                }
                "/auth/refresh" => (200, refresh_json("access-2", "refresh-2")),
                _ => (404, error_json("not_found")),
            }),
            0,
        )
        .await;
        let (api, _persisted) = client_with_session(&server);
        let updates = Arc::new(AtomicUsize::new(0));
        let seen = updates.clone();
        api.events(move || {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .await
        .unwrap();
        assert_eq!(updates.load(Ordering::SeqCst), 1);
        let events = server.requests_to("/events");
        assert_eq!(events.len(), 2);
        // Header auth only: no token in the request target.
        assert!(events.iter().all(|request| !request.contains("token=")));
        assert!(has_bearer(&events[0], "access-1"));
        assert!(has_bearer(&events[1], "access-2"));
        assert_eq!(server.requests_to("/auth/refresh").len(), 1);
    }

    #[tokio::test]
    async fn transfers_lookup_send_and_list_contract() {
        let server = start_server(
            Arc::new(move |path, request| match path {
                "/transfers/lookup" => {
                    if request.contains("ghost@example.com") {
                        (404, error_json("receiver_not_found"))
                    } else {
                        (200, r#"{"found":true,"display_name":"Aman","email":"aman@example.com"}"#.to_owned())
                    }
                }
                "/transfers/send" => {
                    if request.contains("999999") {
                        (422, error_json("insufficient_holding"))
                    } else {
                        (200, r#"{"transfer":{"receiver_name":"Aman","amount":250,"source":"holding","network":"TRC20","status":"completed","reference":"TL-TR-1"},"wallet":{"demo_credit_balance":500,"network_holdings":[{"network":"TRC20","amount":2750,"orders":1}]}}"#.to_owned())
                    }
                }
                "/transfers?page=1&page_size=20" => (
                    200,
                    r#"{"items":[{"direction":"sent","counterparty_name":"Aman","counterparty_email":"aman@example.com","amount":250,"source":"holding","network":"TRC20","status":"completed","created_at":"2026-12-24T00:00:00Z","reference":"TL-TR-1"}],"total":1,"page":1,"page_size":20}"#.to_owned(),
                ),
                _ => (404, error_json("not_found")),
            }),
            0,
        )
        .await;
        let (api, _persisted) = client_with_session(&server);

        let lookup = api.lookup_receiver(" aman@example.com ").await.unwrap();
        assert!(lookup.found);
        assert_eq!(lookup.display_name, "Aman");
        let missing = api.lookup_receiver("ghost@example.com").await.unwrap_err();
        assert_eq!(missing.status, 404);
        assert_eq!(missing.code, "receiver_not_found");

        let sent = api
            .send_transfer("aman@example.com", 250.0, "holding", Some("TRC20"), "send-key-1")
            .await
            .unwrap();
        assert_eq!(sent.transfer.reference, "TL-TR-1");
        assert_eq!(sent.wallet.unwrap().holding_amount("TRC20"), 2750.0);
        let send_requests = server.requests_to("/transfers/send");
        assert_eq!(send_requests.len(), 1);
        assert!(send_requests[0]
            .to_lowercase()
            .contains("idempotency-key: send-key-1"));
        assert!(send_requests[0].contains(r#""receiver_email":"aman@example.com""#));
        assert!(send_requests[0].contains(r#""source":"holding""#));
        assert!(send_requests[0].contains(r#""network":"TRC20""#));

        // Error codes survive to the caller for human mapping.
        let failed = api
            .send_transfer("aman@example.com", 999999.0, "holding", Some("TRC20"), "send-key-2")
            .await
            .unwrap_err();
        assert_eq!(failed.status, 422);
        assert_eq!(failed.code, "insufficient_holding");

        let list = api.transfers().await.unwrap();
        assert_eq!(list.items.len(), 1);
        assert_eq!(list.items[0].counterparty_display_name(), "Aman");
    }
}
