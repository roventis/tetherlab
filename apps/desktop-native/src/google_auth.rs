//! Google sign-in for the native desktop app: OAuth 2.0 installed-app
//! flow (RFC 8252) with PKCE (RFC 7636), system browser only.
//!
//! The authorization page is opened in the user's default system browser
//! via the OS opener — never an embedded WebView/Chromium/CEF/WebKit/
//! Tauri/HTML window, and this crate has no browser-engine dependency.
//! Google redirects to a one-shot loopback listener on
//! `http://127.0.0.1:{random-port}/callback`. This app never exchanges
//! the authorization code at Google directly and never holds a Google
//! client secret (a desktop binary cannot keep one secret): the code,
//! PKCE verifier, redirect URI and nonce are POSTed to the TETHERLAB
//! API (`POST /auth/google/desktop/exchange`, see `api.rs`), which holds
//! the secret server-side, performs the code exchange, verifies the
//! returned `id_token`, and issues the normal native session (15-minute
//! access token in memory, rotating refresh token in the OS keyring —
//! see `session.rs`). Google access/refresh tokens never reach this app.
//!
//! Codes, verifiers, state, nonce and tokens are never logged. Owned
//! temporaries are overwritten before drop where practical
//! ([`scrub`]); this is best-effort hygiene, not a guarantee against
//! copies made by the HTTP stack or the OS.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use sha2::{Digest, Sha256};

use crate::api::percent_encode;

pub const AUTH_ENDPOINT: &str = "https://accounts.google.com/o/oauth2/v2/auth";
/// Exact scopes requested: OpenID Connect identity only, nothing else.
pub const SCOPES: &str = "openid email profile";
/// How long to wait for the browser redirect before giving up.
pub const CALLBACK_TIMEOUT: Duration = Duration::from_secs(180);

const MAX_CALLBACK_REQUEST_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoogleAuthError {
    /// User cancelled in the app, or Google returned `error=access_denied`.
    Cancelled,
    /// No callback arrived within the timeout.
    TimedOut,
    /// Callback `state` did not match the value sent (possible CSRF /
    /// injected redirect). Fail closed.
    StateMismatch,
    /// Malformed callback (missing/duplicate parameters, bad request).
    InvalidCallback(String),
    /// Google returned an OAuth error other than access_denied.
    Provider(String),
    /// The system browser could not be opened.
    BrowserOpenFailed(String),
    /// Loopback listener could not be bound.
    LoopbackUnavailable(String),
    /// Randomness source failed.
    RandomUnavailable,
}

impl std::fmt::Display for GoogleAuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => write!(f, "Google sign-in was cancelled."),
            Self::TimedOut => write!(
                f,
                "Google sign-in timed out waiting for the browser. Try again."
            ),
            Self::StateMismatch => write!(
                f,
                "Google sign-in was blocked: the browser response did not match this sign-in attempt. Try again."
            ),
            Self::InvalidCallback(detail) => {
                write!(f, "Google sign-in failed: invalid browser response ({detail}).")
            }
            Self::Provider(code) => {
                write!(f, "Google sign-in failed at Google ({code}). Try again.")
            }
            Self::BrowserOpenFailed(detail) => write!(
                f,
                "Could not open your system browser for Google sign-in ({detail})."
            ),
            Self::LoopbackUnavailable(detail) => write!(
                f,
                "Google sign-in could not start a local callback listener ({detail})."
            ),
            Self::RandomUnavailable => {
                write!(f, "Google sign-in could not start securely on this device.")
            }
        }
    }
}
impl std::error::Error for GoogleAuthError {}

/// Best-effort overwrite of an owned secret string before drop.
pub fn scrub(value: &mut String) {
    // SAFETY: replacing bytes with ASCII NUL keeps the buffer valid UTF-8.
    unsafe {
        value.as_mut_vec().fill(0);
    }
    value.clear();
}

fn random_bytes(len: usize) -> Result<Vec<u8>, GoogleAuthError> {
    let mut bytes = vec![0u8; len];
    getrandom::getrandom(&mut bytes).map_err(|_| GoogleAuthError::RandomUnavailable)?;
    Ok(bytes)
}

/// URL-safe base64 without padding (RFC 7636 encoding).
pub fn base64url_no_pad(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Crypto-random URL-safe token from `num_bytes` of OS randomness.
pub fn random_token(num_bytes: usize) -> Result<String, GoogleAuthError> {
    Ok(base64url_no_pad(&random_bytes(num_bytes)?))
}

/// PKCE pair: 64-character verifier (48 random bytes, inside the RFC 7636
/// 43–128 range, unreserved charset) and its S256 challenge. Not
/// `Clone`: the verifier must not be duplicated into unscrubbed copies.
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    pub fn generate() -> Result<Self, GoogleAuthError> {
        Ok(Self::from_verifier(random_token(48)?))
    }
    pub fn from_verifier(verifier: String) -> Self {
        let digest = Sha256::digest(verifier.as_bytes());
        Self {
            challenge: base64url_no_pad(&digest),
            verifier,
        }
    }
    /// Move the verifier out (for the server-side exchange) without
    /// cloning it; the emptied pair scrubs nothing on drop.
    pub fn into_verifier(mut self) -> String {
        std::mem::take(&mut self.verifier)
    }
}

impl Drop for Pkce {
    fn drop(&mut self) {
        scrub(&mut self.verifier);
    }
}

/// Authorization URL with exact parameters. `redirect_uri` is the
/// loopback callback; scope is exactly [`SCOPES`].
pub fn build_auth_url(
    client_id: &str,
    redirect_uri: &str,
    state: &str,
    nonce: &str,
    code_challenge: &str,
) -> String {
    format!(
        "{AUTH_ENDPOINT}?client_id={}&redirect_uri={}&response_type=code&scope={}&code_challenge={}&code_challenge_method=S256&state={}&nonce={}",
        percent_encode(client_id),
        percent_encode(redirect_uri),
        percent_encode(SCOPES),
        percent_encode(code_challenge),
        percent_encode(state),
        percent_encode(nonce),
    )
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = value.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// Constant-time equality for the state check (lengths are not secret).
fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for i in 0..a.len() {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// Parse the callback request target (`/callback?code=…&state=…`) and
/// validate it against the expected state. Duplicate parameters, a
/// missing code/state, or a state mismatch are rejected; Google's
/// `error=access_denied` maps to [`GoogleAuthError::Cancelled`].
/// Returns the authorization code on success.
pub fn parse_callback(target: &str, expected_state: &str) -> Result<String, GoogleAuthError> {
    let (path, query) = target
        .split_once('?')
        .ok_or_else(|| GoogleAuthError::InvalidCallback("missing query".into()))?;
    if path != "/callback" {
        return Err(GoogleAuthError::InvalidCallback("unexpected path".into()));
    }
    let mut code: Option<String> = None;
    let mut state: Option<String> = None;
    let mut error: Option<String> = None;
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair
            .split_once('=')
            .ok_or_else(|| GoogleAuthError::InvalidCallback("malformed parameter".into()))?;
        let value = percent_decode(value)
            .ok_or_else(|| GoogleAuthError::InvalidCallback("bad encoding".into()))?;
        let slot = match key {
            "code" => &mut code,
            "state" => &mut state,
            "error" => &mut error,
            // scope/authuser/prompt etc. are ignored, not trusted.
            _ => continue,
        };
        if slot.is_some() {
            return Err(GoogleAuthError::InvalidCallback(format!(
                "duplicate {key} parameter"
            )));
        }
        *slot = Some(value);
    }
    // State is validated before anything else is acted on, including the
    // error parameter, so an injected redirect cannot even fake a cancel.
    match &state {
        Some(state) if constant_time_eq(state, expected_state) => {}
        Some(_) => return Err(GoogleAuthError::StateMismatch),
        None => return Err(GoogleAuthError::InvalidCallback("missing state".into())),
    }
    if let Some(error) = error {
        return Err(if error == "access_denied" {
            GoogleAuthError::Cancelled
        } else {
            // OAuth error codes are short identifiers; cap and sanitize
            // before they can reach the UI.
            let code: String = error
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .take(64)
                .collect();
            GoogleAuthError::Provider(if code.is_empty() {
                "unknown_error".into()
            } else {
                code
            })
        });
    }
    match code {
        Some(code) if !code.is_empty() => Ok(code),
        _ => Err(GoogleAuthError::InvalidCallback("missing code".into())),
    }
}

/// Bind the one-shot loopback listener. Only ever `127.0.0.1` (never
/// `0.0.0.0`), OS-chosen random port, retried a few times on failure.
pub fn bind_loopback() -> Result<TcpListener, GoogleAuthError> {
    bind_with_retry(5, || {
        TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))
    })
}

fn bind_with_retry<F>(attempts: usize, mut bind: F) -> Result<TcpListener, GoogleAuthError>
where
    F: FnMut() -> std::io::Result<TcpListener>,
{
    let mut last_error = None;
    for _ in 0..attempts.max(1) {
        match bind() {
            Ok(listener) => return Ok(listener),
            Err(error) => last_error = Some(error),
        }
    }
    Err(GoogleAuthError::LoopbackUnavailable(
        last_error
            .map(|e| e.kind().to_string())
            .unwrap_or_else(|| "bind failed".into()),
    ))
}

const CALLBACK_OK_PAGE: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>TETHERLAB</title></head><body style=\"font-family:system-ui,sans-serif;text-align:center;padding:48px\"><h1>Sign-in received</h1><p>You can close this tab and return to TETHERLAB.</p></body></html>";
const CALLBACK_ERROR_PAGE: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>TETHERLAB</title></head><body style=\"font-family:system-ui,sans-serif;text-align:center;padding:48px\"><h1>Sign-in not completed</h1><p>Return to TETHERLAB and try again.</p></body></html>";

fn respond(stream: &mut TcpStream, status: &str, page: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\ncache-control: no-store\r\nconnection: close\r\n\r\n{page}",
        page.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

/// Wait for exactly one terminal `/callback` request on `listener`.
/// Non-callback requests (e.g. favicon) get a 404 and waiting continues;
/// the first callback — success, provider error, or state mismatch —
/// ends the wait and the listener is dropped, so a replayed/duplicate
/// callback afterwards is refused. `cancel` aborts the wait promptly.
pub fn wait_for_callback(
    listener: TcpListener,
    expected_state: &str,
    timeout: Duration,
    cancel: &AtomicBool,
) -> Result<String, GoogleAuthError> {
    listener
        .set_nonblocking(true)
        .map_err(|e| GoogleAuthError::LoopbackUnavailable(e.kind().to_string()))?;
    let deadline = Instant::now() + timeout;
    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err(GoogleAuthError::Cancelled);
        }
        if Instant::now() >= deadline {
            return Err(GoogleAuthError::TimedOut);
        }
        match listener.accept() {
            Ok((mut stream, _peer)) => {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut buffer = Vec::new();
                let mut chunk = [0u8; 4096];
                loop {
                    match stream.read(&mut chunk) {
                        Ok(0) => break,
                        Ok(read) => {
                            buffer.extend_from_slice(&chunk[..read]);
                            if buffer.windows(4).any(|w| w == b"\r\n\r\n")
                                || buffer.len() >= MAX_CALLBACK_REQUEST_BYTES
                            {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let request = String::from_utf8_lossy(&buffer);
                let target = request
                    .lines()
                    .next()
                    .and_then(|line| {
                        let mut parts = line.split_whitespace();
                        match (parts.next(), parts.next()) {
                            (Some("GET"), Some(target)) => Some(target.to_owned()),
                            _ => None,
                        }
                    })
                    .unwrap_or_default();
                if !target.starts_with("/callback") {
                    respond(&mut stream, "404 Not Found", CALLBACK_ERROR_PAGE);
                    continue;
                }
                let result = parse_callback(&target, expected_state);
                match &result {
                    Ok(_) => respond(&mut stream, "200 OK", CALLBACK_OK_PAGE),
                    Err(_) => respond(&mut stream, "400 Bad Request", CALLBACK_ERROR_PAGE),
                }
                return result;
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => {
                return Err(GoogleAuthError::LoopbackUnavailable(
                    error.kind().to_string(),
                ))
            }
        }
    }
}

/// OS opener command for the system browser. Only the Google
/// authorization URL may ever be passed (enforced in
/// [`open_system_browser`]); generic external links stay blocked in
/// this build, as before.
fn opener_command(url: &str) -> (&'static str, Vec<String>) {
    #[cfg(target_os = "windows")]
    {
        // rundll32's FileProtocolHandler hands the URL to the default
        // browser as a single argument (no shell, so `&` in the query
        // cannot split commands, unlike `cmd /C start`).
        (
            "rundll32",
            vec!["url.dll,FileProtocolHandler".to_owned(), url.to_owned()],
        )
    }
    #[cfg(target_os = "macos")]
    {
        ("open", vec![url.to_owned()])
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        ("xdg-open", vec![url.to_owned()])
    }
}

/// Open `url` in the user's default system browser. Allowlisted to the
/// Google authorization endpoint only — this is not a general opener.
pub fn open_system_browser(url: &str) -> Result<(), GoogleAuthError> {
    if !url.starts_with(&format!("{AUTH_ENDPOINT}?")) {
        return Err(GoogleAuthError::BrowserOpenFailed(
            "URL is not the Google authorization endpoint".into(),
        ));
    }
    let (program, args) = opener_command(url);
    std::process::Command::new(program)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_child| ())
        .map_err(|e| GoogleAuthError::BrowserOpenFailed(e.kind().to_string()))
}

/// Result of a completed browser authorization: everything the
/// TETHERLAB API needs to perform the server-side code exchange
/// (`POST /auth/google/desktop/exchange`). The caller POSTs these fields
/// once, then scrubs them ([`Self::scrub_secrets`], also done on drop).
/// No client secret and no Google token is ever present here.
pub struct GoogleAuthorization {
    pub code: String,
    pub code_verifier: String,
    pub redirect_uri: String,
    pub nonce: String,
}

impl GoogleAuthorization {
    /// Overwrite the secret fields (code, verifier, nonce) before drop.
    pub fn scrub_secrets(&mut self) {
        scrub(&mut self.code);
        scrub(&mut self.code_verifier);
        scrub(&mut self.nonce);
    }
}

impl Drop for GoogleAuthorization {
    fn drop(&mut self) {
        self.scrub_secrets();
    }
}

/// Run the installed-app authorization: PKCE + state + nonce, loopback
/// listener, system-browser authorization, one validated callback.
/// Returns the authorization for the server-side exchange; this app
/// never contacts Google's token endpoint. `open_browser` is injected
/// for tests; production passes [`open_system_browser`]. `cancel`
/// aborts the callback wait.
pub async fn run_google_sign_in<F>(
    client_id: &str,
    cancel: Arc<AtomicBool>,
    open_browser: F,
) -> Result<GoogleAuthorization, GoogleAuthError>
where
    F: FnOnce(&str) -> Result<(), GoogleAuthError>,
{
    let pkce = Pkce::generate()?;
    let mut state = random_token(32)?;
    let mut nonce = random_token(32)?;
    let listener = bind_loopback()?;
    let port = listener
        .local_addr()
        .map_err(|e| GoogleAuthError::LoopbackUnavailable(e.kind().to_string()))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");
    let mut auth_url = build_auth_url(client_id, &redirect_uri, &state, &nonce, &pkce.challenge);
    let opened = open_browser(&auth_url);
    // The URL carries state + nonce; do not keep it around.
    scrub(&mut auth_url);
    if let Err(error) = opened {
        scrub(&mut state);
        scrub(&mut nonce);
        return Err(error);
    }

    let cancel_wait = cancel.clone();
    let code = match tokio::task::spawn_blocking(move || {
        let result = wait_for_callback(listener, &state, CALLBACK_TIMEOUT, &cancel_wait);
        scrub(&mut state);
        result
    })
    .await
    .map_err(|_| GoogleAuthError::Cancelled)
    .and_then(|result| result)
    {
        Ok(code) => code,
        Err(error) => {
            scrub(&mut nonce);
            return Err(error);
        }
    };

    Ok(GoogleAuthorization {
        code,
        code_verifier: pkce.into_verifier(),
        redirect_uri,
        nonce,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_rfc7636_vector() {
        // RFC 7636 Appendix B known vector.
        let pkce = Pkce::from_verifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into());
        assert_eq!(
            pkce.challenge,
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn verifier_charset_and_length() {
        for _ in 0..16 {
            let pkce = Pkce::generate().unwrap();
            assert!((43..=128).contains(&pkce.verifier.len()));
            assert!(pkce
                .verifier
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~')));
            // S256 challenge is 43 chars, base64url, no padding.
            assert_eq!(pkce.challenge.len(), 43);
            assert!(!pkce.challenge.contains('='));
        }
    }

    #[test]
    fn state_and_nonce_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..64 {
            assert!(seen.insert(random_token(32).unwrap()));
        }
    }

    #[test]
    fn auth_url_has_exact_params_and_scopes() {
        let url = build_auth_url(
            "123-abc.apps.googleusercontent.com",
            "http://127.0.0.1:49152/callback",
            "state-1",
            "nonce-1",
            "challenge-1",
        );
        assert_eq!(
            url,
            "https://accounts.google.com/o/oauth2/v2/auth?client_id=123-abc.apps.googleusercontent.com&redirect_uri=http%3A%2F%2F127.0.0.1%3A49152%2Fcallback&response_type=code&scope=openid%20email%20profile&code_challenge=challenge-1&code_challenge_method=S256&state=state-1&nonce=nonce-1"
        );
        assert!(!url.contains("client_secret"));
    }

    #[test]
    fn callback_valid_state_mismatch_error_and_duplicate() {
        assert_eq!(
            parse_callback("/callback?code=abc&state=s1&scope=openid", "s1").unwrap(),
            "abc"
        );
        assert_eq!(
            parse_callback("/callback?code=abc&state=wrong", "s1"),
            Err(GoogleAuthError::StateMismatch)
        );
        assert_eq!(
            parse_callback("/callback?error=access_denied&state=s1", "s1"),
            Err(GoogleAuthError::Cancelled)
        );
        // Injected error with wrong state is a state mismatch, not a cancel.
        assert_eq!(
            parse_callback("/callback?error=access_denied&state=wrong", "s1"),
            Err(GoogleAuthError::StateMismatch)
        );
        assert!(matches!(
            parse_callback("/callback?code=a&code=b&state=s1", "s1"),
            Err(GoogleAuthError::InvalidCallback(_))
        ));
        assert!(matches!(
            parse_callback("/callback?state=s1", "s1"),
            Err(GoogleAuthError::InvalidCallback(_))
        ));
        assert!(matches!(
            parse_callback("/callback?code=abc", "s1"),
            Err(GoogleAuthError::InvalidCallback(_))
        ));
        assert!(matches!(
            parse_callback("/other?code=abc&state=s1", "s1"),
            Err(GoogleAuthError::InvalidCallback(_))
        ));
    }

    #[test]
    fn loopback_binds_only_127_0_0_1() {
        let listener = bind_loopback().unwrap();
        let addr = listener.local_addr().unwrap();
        assert_eq!(addr.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_ne!(addr.port(), 0);
    }

    #[test]
    fn port_busy_retries_then_random_port_succeeds() {
        let occupied = bind_loopback().unwrap();
        let busy_port = occupied.local_addr().unwrap().port();
        // Retrying the busy port exhausts attempts and fails closed…
        let result = bind_with_retry(3, || {
            TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), busy_port))
        });
        assert!(matches!(
            result,
            Err(GoogleAuthError::LoopbackUnavailable(_))
        ));
        // …while the production random-port bind still succeeds.
        assert!(bind_loopback().is_ok());
    }

    fn http_get(port: u16, target: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .write_all(format!("GET {target} HTTP/1.1\r\nhost: 127.0.0.1\r\n\r\n").as_bytes())
            .unwrap();
        let mut response = String::new();
        let _ = stream.read_to_string(&mut response);
        response
    }

    #[test]
    fn wait_accepts_one_callback_then_listener_is_closed() {
        let listener = bind_loopback().unwrap();
        let port = listener.local_addr().unwrap().port();
        let cancel = Arc::new(AtomicBool::new(false));
        let waiter = {
            let cancel = cancel.clone();
            std::thread::spawn(move || {
                wait_for_callback(listener, "s1", Duration::from_secs(10), &cancel)
            })
        };
        // Favicon noise does not consume the one callback.
        assert!(http_get(port, "/favicon.ico").contains("404"));
        assert!(http_get(port, "/callback?code=abc&state=s1").contains("200"));
        assert_eq!(waiter.join().unwrap().unwrap(), "abc");
        // Replay/duplicate callback after completion: listener is gone.
        assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    }

    #[test]
    fn wait_times_out_and_cancels() {
        let listener = bind_loopback().unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(
            wait_for_callback(listener, "s1", Duration::from_millis(150), &cancel),
            Err(GoogleAuthError::TimedOut)
        );

        let listener = bind_loopback().unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            flag.store(true, Ordering::SeqCst);
        });
        assert_eq!(
            wait_for_callback(listener, "s1", Duration::from_secs(30), &cancel),
            Err(GoogleAuthError::Cancelled)
        );
    }

    #[test]
    fn opener_is_allowlisted_to_google_auth_endpoint() {
        assert!(matches!(
            open_system_browser("https://example.com/"),
            Err(GoogleAuthError::BrowserOpenFailed(_))
        ));
        let (program, args) =
            opener_command("https://accounts.google.com/o/oauth2/v2/auth?x=1&y=2");
        assert!(!program.is_empty());
        assert!(args.iter().any(|arg| arg.contains("accounts.google.com")));
    }

    #[test]
    fn no_client_secret_or_direct_token_exchange_in_source() {
        // The flow must never embed a Google client secret and never
        // exchange the code at Google directly: the TETHERLAB API holds
        // the secret and performs the exchange server-side. The words
        // may appear in docs, but never as a sent parameter, an assigned
        // literal value, or Google's token endpoint.
        let source = include_str!("google_auth.rs");
        // Built with concat! so this test's own literals do not match.
        for forbidden in [
            concat!("client_", "secret="),
            concat!("GOC", "SPX-"),
            concat!("client_", "secret\": \""),
            concat!("oauth2.googleapis", ".com/token"),
            concat!("ClientSecret", "Required"),
            concat!("exchange_", "code_at"),
        ] {
            assert!(!source.contains(forbidden), "found {forbidden}");
        }
    }

    fn auth_url_param(url: &str, name: &str) -> String {
        url.split_once('?')
            .unwrap()
            .1
            .split('&')
            .find_map(|pair| {
                pair.split_once('=')
                    .filter(|(key, _)| *key == name)
                    .map(|(_, value)| percent_decode(value).unwrap())
            })
            .unwrap_or_else(|| panic!("missing {name} in auth URL"))
    }

    #[tokio::test]
    async fn sign_in_returns_code_verifier_redirect_and_nonce_for_server_exchange() {
        // Fake system browser: read state/redirect from the auth URL and
        // deliver Google's loopback redirect from another thread, as the
        // real browser would. No Google token endpoint is involved.
        let captured_url = Arc::new(std::sync::Mutex::new(String::new()));
        let recorded = captured_url.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut authorization = run_google_sign_in("client-1", cancel, move |url| {
            *recorded.lock().unwrap() = url.to_owned();
            let redirect_uri = auth_url_param(url, "redirect_uri");
            let state = auth_url_param(url, "state");
            let port: u16 = redirect_uri
                .trim_start_matches("http://127.0.0.1:")
                .trim_end_matches("/callback")
                .parse()
                .unwrap();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(50));
                let response = http_get(port, &format!("/callback?code=auth-code-1&state={state}"));
                assert!(response.contains("200"));
            });
            Ok(())
        })
        .await
        .unwrap();

        let url = captured_url.lock().unwrap().clone();
        assert_eq!(authorization.code, "auth-code-1");
        assert_eq!(
            authorization.redirect_uri,
            auth_url_param(&url, "redirect_uri")
        );
        assert!(authorization.redirect_uri.starts_with("http://127.0.0.1:"));
        assert!(authorization.redirect_uri.ends_with("/callback"));
        assert_eq!(authorization.nonce, auth_url_param(&url, "nonce"));
        // The verifier handed to the API is the one whose S256 challenge
        // was sent to Google.
        assert_eq!(
            Pkce::from_verifier(authorization.code_verifier.clone()).challenge,
            auth_url_param(&url, "code_challenge")
        );
        assert!(!url.contains("client_secret"));

        authorization.scrub_secrets();
        assert!(authorization.code.is_empty());
        assert!(authorization.code_verifier.is_empty());
        assert!(authorization.nonce.is_empty());
    }
}
