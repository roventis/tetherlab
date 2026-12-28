//! HTTP API. Every privileged operation is authenticated, authorized,
//! validated and audited here — never trusted to the client.
//!
//! Auth contract (Phase 6C): login/register/Firebase session-sync issue a
//! server session — a 15-minute access JWT (`token`, `expires_in: 900`)
//! plus a rotating opaque refresh token. Browser clients get the refresh
//! token only as an HttpOnly cookie (Path=/auth): desktop
//! (`client_type: "browser"`) uses `tetherlab_refresh`, the admin web app
//! (`client_type: "admin-browser"`) uses `tetherlab_admin_refresh`, so the
//! two never overwrite each other in one browser. Native/Tauri clients
//! (the default) get `refresh_token` in JSON, and are rejected when the
//! request carries a browser (http/https) Origin. Refresh/logout select
//! the cookie by the `x-tetherlab-app` header (`admin`|`desktop`) when
//! present, else by whichever single refresh cookie is present. Sessions
//! expire absolutely after
//! 12 hours. `POST /auth/refresh` rotates, `POST /auth/logout` and
//! `/auth/logout-all` revoke. Firebase ID tokens are accepted only at
//! `POST /auth/session`; every other endpoint requires a server access
//! token bound to a live session.

use crate::auth::{
    hash_opaque_token, hash_password, password_issues, random_opaque_token, valid_email,
    verify_password, AuthConfig, Claims, ClientType, ACCESS_TOKEN_TTL_SECS,
    ADMIN_REFRESH_COOKIE_NAME, REFRESH_COOKIE_NAME, SESSION_TTL_SECS,
};
use crate::models::*;
use crate::payments::PaymentProvider;
use crate::store::{Db, Store, TransactError};
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::broadcast;

pub struct AppState {
    pub store: Store,
    pub auth: AuthConfig,
    pub provider: Box<dyn PaymentProvider>,
    /// None when unconfigured: webhook verification then fails closed.
    /// There is deliberately no fallback/default secret.
    pub webhook_secret: Option<String>,
    pub allow_test_payments: bool,
    /// Private payment-screenshot directory (never web-served directly).
    pub upload_dir: PathBuf,
    pub events: broadcast::Sender<String>,
    /// Argon2 hash of a random password, verified for unknown accounts so
    /// login timing does not reveal whether an email exists.
    dummy_password_hash: String,
}

impl AppState {
    pub fn new(store: Store, auth: AuthConfig, provider: Box<dyn PaymentProvider>) -> Self {
        let upload_dir = crate::uploads::upload_dir(&store.database.path);
        let (events, _) = broadcast::channel(256);
        let dummy_password_hash = hash_password(&random_opaque_token()).expect("argon2 dummy hash");
        Self {
            store,
            auth,
            provider,
            webhook_secret: parse_webhook_secret(
                std::env::var("PAYMENT_WEBHOOK_SECRET").ok().as_deref(),
            ),
            allow_test_payments: test_payments_enabled(
                std::env::var("TETHERLAB_ENV").ok().as_deref(),
                std::env::var("ALLOW_TEST_PAYMENTS").ok().as_deref(),
            ),
            upload_dir,
            events,
            dummy_password_hash,
        }
    }

    fn emit(&self, kind: &str) {
        // Generic event kinds only — never user data or identifiers.
        let _ = self.events.send(kind.to_string());
    }

    fn rate_ok(&self, checks: &[(&str, u32)]) -> bool {
        // Shared DB-backed limiter (Phase 6D). Database failure fails
        // closed: authentication protections are never silently disabled.
        let now = chrono::Utc::now().timestamp();
        match self.store.database.rate_check_many(checks, now, 10_000) {
            Ok(allowed) => allowed,
            Err(e) => {
                tracing::error!("rate limiter database failure, failing closed: {e}");
                false
            }
        }
    }
}

/// Test-payment requires BOTH an explicit development/test
/// environment AND explicit opt-in. Missing/unknown/production values fail
/// closed. Release builds additionally compile the endpoint out entirely
/// (unless the `dev-tools` feature is explicitly enabled).
pub fn test_payments_enabled(env: Option<&str>, opt_in: Option<&str>) -> bool {
    matches!(env, Some("development") | Some("test")) && opt_in == Some("1")
}

/// No fallback secret: missing/blank configuration means webhook
/// verification is unavailable (fail closed), never a known default.
pub fn parse_webhook_secret(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

#[derive(Debug)]
pub struct ApiErr(pub StatusCode, pub &'static str, pub String);
impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (
            self.0,
            Json(json!({ "error": { "code": self.1, "message": self.2 } })),
        )
            .into_response()
    }
}
fn err(status: StatusCode, code: &'static str, msg: impl Into<String>) -> ApiErr {
    ApiErr(status, code, msg.into())
}
fn bad(msg: impl Into<String>) -> ApiErr {
    err(StatusCode::BAD_REQUEST, "validation_error", msg)
}
fn unauthorized(msg: impl Into<String>) -> ApiErr {
    err(StatusCode::UNAUTHORIZED, "unauthorized", msg)
}
fn forbidden(msg: impl Into<String>) -> ApiErr {
    err(StatusCode::FORBIDDEN, "forbidden", msg)
}
fn not_found(what: &str) -> ApiErr {
    err(
        StatusCode::NOT_FOUND,
        "not_found",
        format!("{what} not found"),
    )
}
fn rate_limited() -> ApiErr {
    err(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
        "Too many attempts; wait a minute",
    )
}
fn persist_failed() -> ApiErr {
    err(
        StatusCode::INTERNAL_SERVER_ERROR,
        "persistence_error",
        "could not save changes; nothing was applied",
    )
}

type ApiResult = Result<Json<Value>, ApiErr>;
type ApiResponse = Result<Response, ApiErr>;

/// Transactional mutation: business errors roll back, persistence errors
/// roll back and surface as 500 — never a false success or token.
fn transact<T, F>(state: &AppState, f: F) -> Result<T, ApiErr>
where
    F: FnOnce(&mut Db) -> Result<T, ApiErr>,
{
    match state.store.transact_persist(f) {
        Ok(v) => Ok(v),
        Err(TransactError::Business(e)) => Err(e),
        Err(TransactError::Persist(detail)) => {
            tracing::error!("transact persist failed: {detail}");
            Err(persist_failed())
        }
    }
}

/// Last X-Forwarded-For entry, validated as an IP. With a single trusted
/// proxy appending the real client address, the last entry is the one the
/// proxy vouches for; earlier entries are client-supplied and spoofable.
/// An invalid last entry yields None (never fall back to an earlier,
/// attacker-controlled entry).
fn forwarded_for_ip(value: &str) -> Option<String> {
    let last = value.rsplit(',').next()?.trim();
    last.parse::<std::net::IpAddr>()
        .ok()
        .map(|ip| ip.to_string())
}

/// Client IP for rate limiting. Forwarded headers are trusted only when
/// TRUSTED_PROXY=1, and then only the validated last X-Forwarded-For entry.
fn client_ip(
    state: &AppState,
    headers: &HeaderMap,
    connect: &Option<axum::Extension<ConnectInfo<SocketAddr>>>,
) -> String {
    if state.auth.trusted_proxy {
        if let Some(ip) = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(forwarded_for_ip)
        {
            return ip;
        }
    }
    connect
        .as_ref()
        .map(|c| c.0 .0.ip().to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

type Geo = (Option<String>, Option<String>, Option<String>);
/// Approximate IP geolocation (country/region/city only, no GPS) via the
/// free no-key ipwho.is service. Private/reserved IPs and any failure
/// return unknown; results are cached on the user row (geo_ip).
async fn ip_geo(ip: &str) -> Geo {
    let Ok(addr) = ip.parse::<std::net::IpAddr>() else {
        return (None, None, None);
    };
    let private = match addr {
        std::net::IpAddr::V4(v) => {
            v.is_private() || v.is_loopback() || v.is_link_local() || v.is_unspecified()
        }
        std::net::IpAddr::V6(v) => v.is_loopback() || v.is_unspecified(),
    };
    if private {
        return (None, None, None);
    }
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(2))
        .build()
    {
        Ok(c) => c,
        Err(_) => return (None, None, None),
    };
    let Ok(resp) = client.get(format!("https://ipwho.is/{ip}")).send().await else {
        return (None, None, None);
    };
    let Ok(v) = resp.json::<Value>().await else {
        return (None, None, None);
    };
    if v.get("success").and_then(Value::as_bool) != Some(true) {
        return (None, None, None);
    }
    let pick = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .map(|t| t.trim().chars().take(80).collect::<String>())
            .filter(|t| !t.is_empty())
    };
    (pick("country"), pick("region"), pick("city"))
}
fn valid_ip(ip: &str) -> Option<String> {
    ip.parse::<std::net::IpAddr>().ok().map(|a| a.to_string())
}
/// Record IP/device/geo on register/login + device history entry.
fn record_device(
    db: &mut Db,
    user_id: &str,
    event: &str,
    ip: Option<String>,
    device: Option<DeviceInfo>,
    geo: Geo,
) {
    let device = device.and_then(|d| d.sanitized());
    if let Some(u) = db.users.iter_mut().find(|u| u.id == user_id) {
        if event == "register" {
            u.registration_ip = ip.clone();
        }
        u.last_login_ip = ip.clone();
        u.last_seen_ip = ip.clone();
        u.last_seen_at = Some(now());
        if device.is_some() {
            u.last_device = device.clone();
            u.last_device_at = Some(now());
        }
        if geo.0.is_some() || geo.2.is_some() {
            u.geo_country = geo.0;
            u.geo_region = geo.1;
            u.geo_city = geo.2;
            u.geo_ip = ip.clone();
        }
    }
    db.device_history.push(DeviceHistoryEntry {
        id: new_id(),
        user_id: user_id.to_string(),
        event: event.to_string(),
        ip,
        device,
        created_at: now(),
    });
}

/// Rate-limit key fragment that does not retain the raw account identifier.
fn account_key(email: &str) -> String {
    hash_opaque_token(&email.trim().to_lowercase())[..16].to_string()
}

fn paginate<T: Clone + serde::Serialize>(
    mut items: Vec<T>,
    page: usize,
    page_size: usize,
) -> Value {
    let total = items.len();
    let page = page.max(1);
    let page_size = page_size.clamp(1, 100);
    let start = (page - 1) * page_size;
    let slice: Vec<T> = items.drain(..).skip(start).take(page_size).collect();
    json!({ "items": slice, "total": total, "page": page, "page_size": page_size })
}

#[derive(Deserialize, Default)]
pub struct ListQuery {
    pub search: Option<String>,
    pub network: Option<String>,
    pub status: Option<String>,
    pub sort: Option<String>,
    pub dir: Option<String>,
    pub page: Option<usize>,
    pub page_size: Option<usize>,
    pub range: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub user_id: Option<String>,
}
impl ListQuery {
    fn page(&self) -> usize {
        self.page.unwrap_or(1)
    }
    fn page_size(&self) -> usize {
        self.page_size.unwrap_or(20)
    }
    fn matches(&self, haystack: &str) -> bool {
        match &self.search {
            None => true,
            Some(s) if s.trim().is_empty() => true,
            Some(s) => haystack.to_lowercase().contains(&s.trim().to_lowercase()),
        }
    }
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

/// Authenticate a server access token in either auth mode: signature,
/// issuer and expiry, then live-session, auth_version, status and role
/// checks against the store (role always comes from the DB record).
async fn authenticate_claims(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<(UserRecord, Claims), ApiErr> {
    let token = bearer_token(headers).ok_or_else(|| unauthorized("missing bearer token"))?;
    let claims = state
        .auth
        .verify_access_token(token)
        .map_err(|_| unauthorized("invalid or expired session token"))?;
    let db = state.store.read_db();
    if !state.store.is_healthy() {
        return Err(unauthorized("session verification unavailable; try again"));
    }
    let user = db
        .users
        .iter()
        .find(|u| u.id == claims.sub)
        .cloned()
        .ok_or_else(|| unauthorized("account not found; complete session sync"))?;
    let session = db
        .sessions
        .iter()
        .find(|s| Some(&s.id) == claims.sid.as_ref())
        .ok_or_else(|| unauthorized("session not found; sign in again"))?;
    if session.user_id != user.id
        || session.revoked_at.is_some()
        || session.expires_at <= now()
        || session.auth_version != user.auth_version
        || claims.auth_version != Some(user.auth_version)
        || claims.role != user.role.as_str()
        || claims.email != user.email
    {
        return Err(unauthorized("session is no longer valid; sign in again"));
    }
    if user.status == "suspended" {
        return Err(forbidden("account suspended; contact support"));
    }
    Ok((user, claims))
}

async fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<UserRecord, ApiErr> {
    Ok(authenticate_claims(state, headers).await?.0)
}

/// Re-check a user actor inside a mutation transaction (Phase 6D H5):
/// account still active, auth_version unchanged, and this exact session
/// still live. Closes the authenticate-then-queue revocation race.
fn revalidate_user_session(
    db: &Db,
    snapshot: &UserRecord,
    session_id: Option<&str>,
) -> Result<(), ApiErr> {
    let current = db
        .users
        .iter()
        .find(|u| u.id == snapshot.id)
        .ok_or_else(|| unauthorized("session is no longer valid; sign in again"))?;
    if current.status != "active" || current.auth_version != snapshot.auth_version {
        return Err(unauthorized("session is no longer valid; sign in again"));
    }
    let live = db.sessions.iter().any(|sess| {
        Some(sess.id.as_str()) == session_id
            && sess.user_id == current.id
            && sess.revoked_at.is_none()
            && sess.expires_at > now()
            && sess.auth_version == current.auth_version
    });
    if !live {
        return Err(unauthorized("session is no longer valid; sign in again"));
    }
    Ok(())
}

async fn require_admin(state: &AppState, headers: &HeaderMap) -> Result<UserRecord, ApiErr> {
    let user = authenticate(state, headers).await?;
    if !user.role.is_admin() {
        return Err(forbidden("administrator role required"));
    }
    Ok(user)
}

async fn require_super(state: &AppState, headers: &HeaderMap) -> Result<UserRecord, ApiErr> {
    let user = authenticate(state, headers).await?;
    if !user.role.is_super() {
        return Err(forbidden("super administrator role required"));
    }
    Ok(user)
}

/// Sensitive admin mutations: 60/minute per actor.
fn admin_rate_ok(state: &AppState, actor: &UserRecord) -> Result<(), ApiErr> {
    if state.rate_ok(&[(&format!("admin-mutation:{}", actor.id), 60)]) {
        Ok(())
    } else {
        Err(rate_limited())
    }
}

/// Revalidate an admin actor inside the mutation transaction, against
/// current store state rather than the pre-transaction snapshot: the actor
/// must still exist, be active, hold a sufficient role (super_admin when
/// `require_super`), and carry the same auth_version as the snapshot (any
/// password/role/status change since authentication invalidates it).
/// Returns the current record for audit attribution.
fn revalidate_actor(
    db: &Db,
    snapshot: &UserRecord,
    require_super: bool,
) -> Result<UserRecord, ApiErr> {
    let current = db
        .users
        .iter()
        .find(|u| u.id == snapshot.id)
        .ok_or_else(|| unauthorized("session is no longer valid; sign in again"))?;
    if current.status != "active" || current.auth_version != snapshot.auth_version {
        return Err(unauthorized("session is no longer valid; sign in again"));
    }
    let sufficient = if require_super {
        current.role.is_super()
    } else {
        current.role.is_admin()
    };
    if !sufficient {
        return Err(forbidden(if require_super {
            "super administrator role required"
        } else {
            "administrator role required"
        }));
    }
    Ok(current.clone())
}

fn idempotency_key(headers: &HeaderMap) -> Option<String> {
    headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty() && s.len() <= 128)
}

fn maintenance_block(state: &AppState, user: &UserRecord) -> Result<(), ApiErr> {
    let db = state.store.read_db();
    if let Some(settings) = &db.settings {
        if settings.maintenance_mode && !user.role.is_admin() {
            return Err(err(
                StatusCode::SERVICE_UNAVAILABLE,
                "maintenance",
                settings.maintenance_message.clone(),
            ));
        }
    }
    Ok(())
}

/* ---------------- session issuance ---------------- */

struct IssuedSession {
    session_id: String,
    refresh_token: String,
    expires_at: chrono::DateTime<chrono::Utc>,
}

/// Create a session row inside a transaction. Only the refresh hash is
/// stored; the plaintext is returned once to the caller.
fn create_session(db: &mut Db, user: &UserRecord, client_type: ClientType) -> IssuedSession {
    db.prune_expired_auth();
    let refresh_token = random_opaque_token();
    let created = now();
    let session = SessionRecord {
        id: new_id(),
        user_id: user.id.clone(),
        refresh_hash: hash_opaque_token(&refresh_token),
        previous_refresh_hashes: Vec::new(),
        auth_version: user.auth_version,
        client_type: client_type.as_str().to_string(),
        last_rotated_at: None,
        created_at: created,
        expires_at: created + Duration::seconds(SESSION_TTL_SECS),
        last_used_at: created,
        revoked_at: None,
    };
    let issued = IssuedSession {
        session_id: session.id.clone(),
        refresh_token,
        expires_at: session.expires_at,
    };
    db.sessions.push(session);
    issued
}

/// How a rotated/issued refresh token is delivered to the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RefreshDelivery {
    /// HttpOnly cookie with this name; never in the JSON body.
    Cookie(&'static str),
    /// JSON body (native/Tauri only).
    Body,
}

impl RefreshDelivery {
    fn for_client_type(client_type: ClientType) -> RefreshDelivery {
        match client_type.cookie_name() {
            Some(name) => RefreshDelivery::Cookie(name),
            None => RefreshDelivery::Body,
        }
    }
}

/// Build the auth success response: cookie clients get the refresh token
/// only as an HttpOnly cookie, native/Tauri clients in JSON.
fn session_response(
    state: &AppState,
    user: &UserRecord,
    client_type: ClientType,
    issued: &IssuedSession,
) -> ApiResponse {
    session_response_max_age(
        state,
        user,
        RefreshDelivery::for_client_type(client_type),
        issued,
        SESSION_TTL_SECS,
    )
}

fn session_response_max_age(
    state: &AppState,
    user: &UserRecord,
    delivery: RefreshDelivery,
    issued: &IssuedSession,
    cookie_max_age: i64,
) -> ApiResponse {
    let token = state
        .auth
        .issue_access_token(
            &user.id,
            &user.email,
            &user.role,
            &issued.session_id,
            user.auth_version,
        )
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, "token_error", e))?;
    let mut body = json!({
        "token": token,
        "user": PublicUser::from(user),
        "expires_in": ACCESS_TOKEN_TTL_SECS,
        "local_dev_auth": state.auth.mode == "local",
    });
    let mut response = match delivery {
        RefreshDelivery::Cookie(name) => {
            let cookie =
                state
                    .auth
                    .refresh_cookie_named(name, &issued.refresh_token, cookie_max_age);
            let mut resp = Json(body).into_response();
            if let Ok(value) = HeaderValue::from_str(&cookie) {
                resp.headers_mut().insert(header::SET_COOKIE, value);
            }
            resp
        }
        RefreshDelivery::Body => {
            body["refresh_token"] = json!(issued.refresh_token);
            Json(body).into_response()
        }
    };
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

fn with_clear_cookie_named(state: &AppState, body: Value, cookie_name: &str) -> Response {
    let mut response = Json(body).into_response();
    if let Ok(value) = HeaderValue::from_str(&state.auth.clear_refresh_cookie_named(cookie_name)) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// Value of one named cookie, if present and non-empty.
fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    for part in raw.split(';') {
        if let Some((cookie_name, value)) = part.trim().split_once('=') {
            if cookie_name.trim() == name && !value.trim().is_empty() {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

/// Which refresh cookie a request refers to. The `x-tetherlab-app` header
/// (`admin` | `desktop`) selects explicitly; without it, whichever single
/// refresh cookie is present is used. Both cookies present with no header
/// is ambiguous and must not be guessed (that is how one app would rotate
/// or clear the other app's session).
#[derive(Debug, PartialEq, Eq)]
struct CookieSelection {
    /// Selected cookie name; None when no header and no cookie present.
    name: Option<&'static str>,
    /// Selected cookie's value, if present.
    value: Option<String>,
    /// Both refresh cookies present and no selecting header.
    ambiguous: bool,
    /// Any refresh cookie (either app) present in the request.
    any_present: bool,
}

fn select_refresh_cookie(headers: &HeaderMap) -> Result<CookieSelection, ApiErr> {
    let desktop = cookie_value(headers, REFRESH_COOKIE_NAME);
    let admin = cookie_value(headers, ADMIN_REFRESH_COOKIE_NAME);
    let any_present = desktop.is_some() || admin.is_some();
    let app = headers
        .get("x-tetherlab-app")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    match app {
        Some("admin") => Ok(CookieSelection {
            name: Some(ADMIN_REFRESH_COOKIE_NAME),
            value: admin,
            ambiguous: false,
            any_present,
        }),
        Some("desktop") => Ok(CookieSelection {
            name: Some(REFRESH_COOKIE_NAME),
            value: desktop,
            ambiguous: false,
            any_present,
        }),
        Some(_) => Err(bad("x-tetherlab-app must be admin or desktop")),
        None => match (desktop, admin) {
            (Some(value), None) => Ok(CookieSelection {
                name: Some(REFRESH_COOKIE_NAME),
                value: Some(value),
                ambiguous: false,
                any_present,
            }),
            (None, Some(value)) => Ok(CookieSelection {
                name: Some(ADMIN_REFRESH_COOKIE_NAME),
                value: Some(value),
                ambiguous: false,
                any_present,
            }),
            (Some(_), Some(_)) => Ok(CookieSelection {
                name: None,
                value: None,
                ambiguous: true,
                any_present,
            }),
            (None, None) => Ok(CookieSelection {
                name: None,
                value: None,
                ambiguous: false,
                any_present,
            }),
        },
    }
}

/// Best-effort per-app cookie name to clear on password reset/change:
/// header/single-cookie selection, desktop default when ambiguous/absent
/// (never blocks the password operation itself).
fn clear_cookie_name_for(headers: &HeaderMap) -> &'static str {
    select_refresh_cookie(headers)
        .ok()
        .and_then(|selection| selection.name)
        .unwrap_or(REFRESH_COOKIE_NAME)
}

fn ambiguous_cookie_err() -> ApiErr {
    bad("multiple refresh cookies present; send x-tetherlab-app: admin or desktop")
}

/// Cookie-authenticated requests must carry the custom CSRF header (a
/// cross-site form cannot set it) and, when Origin is present, an
/// allowlisted origin.
fn check_cookie_csrf(state: &AppState, headers: &HeaderMap) -> Result<(), ApiErr> {
    let csrf = headers
        .get("x-tetherlab-csrf")
        .and_then(|v| v.to_str().ok())
        .map(str::trim);
    if csrf != Some("1") {
        return Err(forbidden("missing CSRF header"));
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !state.auth.cors_origins.iter().any(|o| o == origin.trim()) {
            return Err(forbidden("origin not allowed"));
        }
    }
    Ok(())
}

fn parse_client_type(value: Option<&str>) -> Result<ClientType, ApiErr> {
    ClientType::parse(value).map_err(bad)
}

/// True when an Origin header identifies a real browser page: http/https
/// with a non-Tauri host. Tauri webview origins (`tauri://localhost`,
/// `http(s)://tauri.localhost`) are not browser origins.
fn origin_is_browser(origin: &str) -> bool {
    let origin = origin.trim();
    let Some((scheme, rest)) = origin.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let host = rest
        .split(['/', ':'])
        .next()
        .unwrap_or("")
        .trim_matches(['[', ']']);
    !host.eq_ignore_ascii_case("tauri.localhost")
}

/// Native/Tauri clients receive the refresh token in JSON, so a browser
/// page must not be able to claim that client type and exfiltrate it: if
/// the request carries a browser Origin, only cookie client types are
/// accepted. Tauri origins remain allowed for `tauri` (and `native`).
fn validate_client_type_origin(client_type: ClientType, headers: &HeaderMap) -> Result<(), ApiErr> {
    if client_type.is_cookie() {
        return Ok(());
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if origin_is_browser(origin) {
            return Err(bad(
                "native/tauri client_type is not allowed from a browser origin; use browser or admin-browser",
            ));
        }
    }
    Ok(())
}

pub fn router(state: Arc<AppState>) -> Router {
    let router = Router::new()
        .route("/health", get(health))
        .route("/config/public", get(public_config))
        .route("/events", get(events))
        .route("/auth/register", post(register))
        .route("/auth/login", post(login))
        .route("/auth/google", post(google_login))
        .route("/auth/admin-google", post(admin_google_login))
        .route("/auth/session", post(session_sync))
        .route("/auth/refresh", post(refresh))
        .route("/auth/logout", post(logout))
        .route("/auth/logout-all", post(logout_all))
        .route("/auth/forgot-password", post(forgot_password))
        .route("/auth/reset-password", post(reset_password))
        .route("/auth/me", get(me).patch(update_me))
        .route("/auth/change-password", post(change_password))
        .route("/catalogue/products", get(list_products))
        .route("/networks", get(list_networks))
        .route("/announcements", get(list_announcements))
        .route("/public/announcements", get(public_announcements))
        .route("/dashboard", get(dashboard))
        .route("/simulations", get(list_simulations).post(run_simulation))
        .route("/testnet/records", get(testnet_records))
        .route("/wallet", get(get_wallet))
        .route("/wallet/ledger", get(list_ledger))
        .route(
            "/wallet/credit-requests",
            get(list_credit_requests)
                .post(create_credit_request)
                .layer(axum::extract::DefaultBodyLimit::max(8 * 1024 * 1024)),
        )
        .route("/transfers/lookup", post(transfer_lookup))
        .route("/transfers/send", post(transfer_send))
        .route("/transfers", get(list_transfers))
        .route("/notifications", get(list_notifications))
        .route("/notifications/{id}/read", post(mark_notification_read))
        .route("/notifications/read-all", post(mark_all_notifications_read))
        .route("/subscription/plans", get(list_subscription_plans))
        .route("/subscription", get(get_subscription))
        .route("/subscription/purchase", post(purchase_subscription))
        .route("/messages", get(list_messages).post(create_message))
        .route("/messages/read", post(mark_messages_read))
        .route("/payments/plans", get(list_plans))
        .route(
            "/payments/invoices",
            get(list_invoices).post(create_invoice),
        );
    // Test-payment endpoint exists only in debug builds or with
    // the explicit `dev-tools` feature; production release builds do not
    // expose it at all.
    #[cfg(any(debug_assertions, feature = "dev-tools"))]
    let router = router.route(
        "/payments/invoices/{id}/simulate-verified-webhook",
        post(simulate_verified_webhook),
    );
    router
        .route("/payments/webhook/{provider}", post(payment_webhook))
        // Admin
        .route("/admin/stats", get(admin_stats))
        .route(
            "/admin/products",
            get(admin_list_products).post(admin_create_product),
        )
        .route("/admin/products/reorder", post(admin_reorder_products))
        .route(
            "/admin/products/{id}",
            patch(admin_update_product).delete(admin_delete_product),
        )
        .route("/admin/users", get(admin_list_users))
        .route("/admin/users/notify", post(admin_notify_users))
        .route(
            "/admin/users/{id}",
            get(admin_user_detail)
                .patch(admin_update_user)
                .delete(admin_delete_user),
        )
        .route(
            "/admin/users/{id}/reset-password",
            post(admin_reset_password),
        )
        .route("/admin/users/{id}/simulations", get(admin_user_simulations))
        .route("/admin/orders/{id}/review", post(admin_review_order))
        .route("/admin/credits/adjust", post(admin_adjust_credits))
        .route("/admin/credit-requests", get(admin_list_credit_requests))
        .route(
            "/admin/credit-requests/{id}/review",
            post(admin_review_credit_request),
        )
        .route(
            "/admin/credit-requests/{id}/screenshot",
            get(admin_credit_request_screenshot),
        )
        .route("/admin/payments", get(admin_list_invoices))
        .route("/admin/payments/{id}/review", post(admin_review_invoice))
        .route(
            "/admin/settings",
            get(admin_get_settings).patch(admin_update_settings),
        )
        .route(
            "/admin/announcements",
            get(admin_list_announcements).post(admin_create_announcement),
        )
        .route(
            "/admin/announcements/{id}",
            patch(admin_update_announcement).delete(admin_delete_announcement),
        )
        .route("/admin/networks", get(admin_list_networks))
        .route("/admin/networks/{id}", patch(admin_update_network))
        .route("/admin/plans", get(admin_list_plans))
        .route("/admin/plans/{id}", patch(admin_update_plan))
        .route(
            "/admin/subscription-plans",
            get(admin_list_subscription_plans).post(admin_create_subscription_plan),
        )
        .route(
            "/admin/subscription-plans/{id}",
            patch(admin_update_subscription_plan).delete(admin_delete_subscription_plan),
        )
        .route(
            "/admin/subscriptions",
            get(admin_list_subscriptions).post(admin_assign_subscription),
        )
        .route(
            "/admin/subscriptions/{id}/extend",
            post(admin_extend_subscription),
        )
        .route(
            "/admin/subscriptions/{id}/cancel",
            post(admin_cancel_subscription),
        )
        .route("/admin/messages", get(admin_list_messages))
        .route(
            "/admin/messages/{user_id}",
            get(admin_message_thread).post(admin_reply_message),
        )
        .route(
            "/admin/messages/{user_id}/read",
            post(admin_mark_messages_read),
        )
        .route("/admin/audit-logs", get(admin_audit_logs))
        .with_state(state)
}

/* ---------------- public ---------------- */

async fn health(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "version": env!("CARGO_PKG_VERSION"),
        "auth_mode": state.auth.mode,
        "store_backend": state.store.backend_name,
        "database_ready": state.store.database.migration_status().is_ok(),
        "payment_provider": state.provider.name(),
        "payment_provider_is_test_double": state.provider.is_test_double(),
    }))
}

async fn public_config(State(state): State<Arc<AppState>>) -> Json<Value> {
    let db = state.store.read_db();
    let firebase = if state.auth.mode == "firebase" {
        Some(json!({
            "api_key": std::env::var("FIREBASE_API_KEY").unwrap_or_default(),
            "auth_domain": std::env::var("FIREBASE_AUTH_DOMAIN").unwrap_or_default(),
            "project_id": state.auth.firebase_project_id.clone().unwrap_or_default(),
        }))
    } else {
        None
    };
    Json(json!({
        "auth_mode": state.auth.mode,
        "firebase": firebase,
        "settings": db.settings,
        "networks": db.networks,
        "payment_provider_is_test_double": state.provider.is_test_double(),
        "test_payments_enabled": state.allow_test_payments
            && cfg!(any(debug_assertions, feature = "dev-tools")),
    }))
}

#[derive(Deserialize)]
struct EventsQuery {
    token: Option<String>,
}

/// Releases the DB-backed SSE lease on drop. Leases also expire, so a
/// crashed process cannot hold connection slots forever.
struct SseGuard {
    state: Arc<AppState>,
    connection_id: String,
}
impl Drop for SseGuard {
    fn drop(&mut self) {
        self.state.store.database.sse_release(&self.connection_id);
    }
}
const SSE_LEASE_SECS: i64 = 45;

const SSE_MAX_PER_USER: usize = 5;
const SSE_MAX_LIFETIME_SECS: u64 = 900;
/// How often an idle stream rechecks session validity, so revocation ends
/// the stream even when no events are flowing.
const SSE_RECHECK_SECS: u64 = 15;

/// Is this session still live? User exists and is active, session exists,
/// belongs to the user, is unrevoked and unexpired, and auth_versions
/// still match. Checked before every SSE event.
fn session_still_valid(db: &Db, user_id: &str, session_id: &str, auth_version: u64) -> bool {
    let Some(user) = db.users.iter().find(|u| u.id == user_id) else {
        return false;
    };
    if user.status != "active" || user.auth_version != auth_version {
        return false;
    }
    db.sessions.iter().any(|session| {
        session.id == session_id
            && session.user_id == user_id
            && session.revoked_at.is_none()
            && session.expires_at > now()
            && session.auth_version == auth_version
    })
}

/// Server-sent events. Authorization header only — `?token=` is rejected
/// outright so credentials never land in URLs/logs. Streams are capped
/// per user and end after 15 minutes; clients reconnect with a fresh
/// access token. Session revocation/expiry is rechecked before each
/// event (and periodically while idle) and ends the stream. Payloads are
/// generic event kinds only (no user data), so one user's stream can
/// never carry another user's information.
async fn events(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<EventsQuery>,
) -> Result<Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>>, ApiErr> {
    if q.token.is_some() {
        return Err(unauthorized(
            "query-string tokens are not accepted; use the Authorization header",
        ));
    }
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone().unwrap_or_default();
    let auth_version = claims.auth_version.unwrap_or_default();
    let connection_id = new_id();
    match state.store.database.sse_acquire(
        &connection_id,
        &user.id,
        &session_id,
        "browser",
        SSE_MAX_PER_USER,
        SSE_LEASE_SECS,
    ) {
        Ok(true) => {}
        Ok(false) => {
            return Err(err(
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_connections",
                "too many event streams for this account",
            ));
        }
        Err(e) => {
            tracing::error!("SSE lease database failure: {e}");
            return Err(persist_failed());
        }
    }
    let guard = SseGuard {
        state: state.clone(),
        connection_id,
    };
    let rx = state.events.subscribe();
    let deadline =
        tokio::time::Instant::now() + std::time::Duration::from_secs(SSE_MAX_LIFETIME_SECS);
    let stream_state = state.clone();
    let user_id = user.id.clone();
    let stream = futures_util::stream::unfold(
        (rx, true, guard, deadline),
        move |(mut rx, first, guard, deadline)| {
            let state = stream_state.clone();
            let user_id = user_id.clone();
            let session_id = session_id.clone();
            async move {
                let still_valid = |state: &AppState| {
                    if !state
                        .store
                        .database
                        .sse_renew(&guard.connection_id, SSE_LEASE_SECS)
                        .unwrap_or(false)
                    {
                        return false;
                    }
                    let db = state.store.read_db();
                    session_still_valid(&db, &user_id, &session_id, auth_version)
                };
                if first {
                    if !still_valid(&state) {
                        return None;
                    }
                    return Some((
                        Ok(Event::default().event("connected").data("ok")),
                        (rx, false, guard, deadline),
                    ));
                }
                loop {
                    let wake = std::cmp::min(
                        deadline,
                        tokio::time::Instant::now()
                            + std::time::Duration::from_secs(SSE_RECHECK_SECS),
                    );
                    match tokio::time::timeout_at(wake, rx.recv()).await {
                        Ok(Ok(kind)) => {
                            if !still_valid(&state) {
                                return None;
                            }
                            return Some((
                                Ok(Event::default().event("update").data(kind)),
                                (rx, false, guard, deadline),
                            ));
                        }
                        Ok(Err(broadcast::error::RecvError::Lagged(_))) => {
                            if !still_valid(&state) {
                                return None;
                            }
                            return Some((
                                Ok(Event::default().event("update").data("resync")),
                                (rx, false, guard, deadline),
                            ));
                        }
                        // Closed channel: end the stream.
                        Ok(Err(broadcast::error::RecvError::Closed)) => return None,
                        // Idle wake or lifetime deadline: recheck the
                        // session, end if revoked/expired or out of time.
                        Err(_) => {
                            if tokio::time::Instant::now() >= deadline || !still_valid(&state) {
                                return None;
                            }
                        }
                    }
                }
            }
        },
    );
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(std::time::Duration::from_secs(15))))
}

/* ---------------- auth ---------------- */

#[derive(Deserialize)]
struct RegisterBody {
    full_name: String,
    email: String,
    password: String,
    client_type: Option<String>,
    #[serde(default)]
    device: Option<DeviceInfo>,
}

async fn register(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<RegisterBody>,
) -> ApiResponse {
    if state.auth.mode == "firebase" {
        return Err(err(
            StatusCode::NOT_IMPLEMENTED,
            "firebase_auth",
            "Registration is handled by Firebase Authentication in firebase mode",
        ));
    }
    let client_type = parse_client_type(body.client_type.as_deref())?;
    validate_client_type_origin(client_type, &headers)?;
    let email = body.email.trim().to_lowercase();
    let ip = client_ip(&state, &headers, &connect);
    if !state.rate_ok(&[
        (&format!("register:{}:{ip}", account_key(&email)), 5),
        (&format!("register-ip:{ip}"), 20),
    ]) {
        return Err(rate_limited());
    }
    if body.full_name.trim().len() < 2 || body.full_name.trim().len() > 120 {
        return Err(bad("full name is required"));
    }
    if !valid_email(&email) {
        return Err(bad("enter a valid email address"));
    }
    let issues = password_issues(&body.password);
    if !issues.is_empty() {
        return Err(bad(format!("password needs {}", issues.join(", "))));
    }
    // Hash outside the write lock.
    let password_hash = hash_password(&body.password).map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "hash_error",
            "could not hash password",
        )
    })?;
    let full_name = body.full_name.trim().to_string();
    let device = body.device.clone();
    let geo = ip_geo(&ip).await;
    let ip_rec = valid_ip(&ip);
    let (user, issued) = transact(&state, |db| {
        if let Some(settings) = &db.settings {
            if !settings.feature_flags.registrations_open {
                return Err(forbidden(
                    "registrations are currently closed by the administrator",
                ));
            }
        }
        if db.users.iter().any(|u| u.email == email) {
            // Generic: never confirm that the email is registered.
            return Err(bad("registration could not be completed"));
        }
        let user = UserRecord {
            id: new_id(),
            email: email.clone(),
            full_name: full_name.clone(),
            role: Role::User,
            status: "active".into(),
            email_verified: false,
            auth_provider: "local".into(),
            password_hash: Some(password_hash.clone()),
            firebase_subject: None,
            google_subject: None,
            avatar_url: None,
            google_linked_at: None,
            last_google_login_at: None,
            google_identity_json: None,
            google_login_count: 0,
            auth_version: 0,
            subscription_tier: "free".into(),
            subscription_expires_at: None,
            is_demonstration_account: false,
            created_at: now(),
            last_login_at: Some(now()),
            registration_ip: None,
            last_login_ip: None,
            last_seen_ip: None,
            last_seen_at: None,
            last_device: None,
            last_device_at: None,
            geo_country: None,
            geo_region: None,
            geo_city: None,
            geo_ip: None,
        };
        let user_id = user.id.clone();
        db.users.push(user.clone());
        db.wallets.push(Wallet {
            user_id: user_id.clone(),
            demo_credit_balance: 0,
            updated_at: now(),
        });
        record_device(
            db,
            &user_id,
            "register",
            ip_rec.clone(),
            device.clone(),
            geo.clone(),
        );
        // New accounts start empty: 0 credits, no notifications.
        db.audit(
            Some(&user),
            "auth.register",
            "user",
            Some(&user_id),
            "local registration",
        );
        let issued = create_session(db, &user, client_type);
        Ok((user, issued))
    })?;
    session_response(&state, &user, client_type, &issued)
}

#[derive(Deserialize)]
struct LoginBody {
    email: String,
    password: String,
    client_type: Option<String>,
    #[serde(default)]
    device: Option<DeviceInfo>,
}

async fn login(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<LoginBody>,
) -> ApiResponse {
    if state.auth.mode == "firebase" {
        return Err(err(
            StatusCode::NOT_IMPLEMENTED,
            "firebase_auth",
            "Sign-in is handled by Firebase Authentication in firebase mode",
        ));
    }
    let client_type = parse_client_type(body.client_type.as_deref())?;
    validate_client_type_origin(client_type, &headers)?;
    let email = body.email.trim().to_lowercase();
    let ip = client_ip(&state, &headers, &connect);
    if !state.rate_ok(&[
        (&format!("login:{}:{ip}", account_key(&email)), 10),
        (&format!("login-account:{}", account_key(&email)), 30),
        (&format!("login-ip:{ip}"), 30),
    ]) {
        return Err(rate_limited());
    }
    let candidate = {
        let db = state.store.read_db();
        db.users
            .iter()
            .find(|u| u.email == email && u.auth_provider == "local")
            .cloned()
    };
    // Unknown accounts verify against a dummy hash so timing and the error
    // are identical either way.
    let (verified, suspended) = match &candidate {
        Some(user) => {
            let ok = user
                .password_hash
                .as_deref()
                .map(|h| verify_password(&body.password, h))
                .unwrap_or_else(|| {
                    let _ = verify_password(&body.password, &state.dummy_password_hash);
                    false
                });
            (ok, user.status == "suspended")
        }
        None => {
            let _ = verify_password(&body.password, &state.dummy_password_hash);
            (false, false)
        }
    };
    if !verified {
        return Err(unauthorized("invalid email or password"));
    }
    if suspended {
        return Err(forbidden("account suspended; contact support"));
    }
    let candidate = candidate.unwrap();
    let device = body.device.clone();
    let geo = if candidate.geo_ip.as_deref() == valid_ip(&ip).as_deref()
        && candidate.geo_country.is_some()
    {
        (
            candidate.geo_country.clone(),
            candidate.geo_region.clone(),
            candidate.geo_city.clone(),
        )
    } else {
        ip_geo(&ip).await
    };
    let ip_rec = valid_ip(&ip);
    let expected_hash = candidate.password_hash.clone();
    let user_id = candidate.id.clone();
    let (user, issued) = transact(&state, |db| {
        let record = db
            .users
            .iter_mut()
            .find(|u| u.id == user_id)
            .ok_or_else(|| unauthorized("invalid email or password"))?;
        // Password/status must not have changed since verification.
        if record.password_hash != expected_hash || record.status == "suspended" {
            return Err(unauthorized("invalid email or password"));
        }
        record.last_login_at = Some(now());
        let user = record.clone();
        record_device(
            db,
            &user.id,
            "login",
            ip_rec.clone(),
            device.clone(),
            geo.clone(),
        );
        db.audit(
            Some(&user),
            "auth.login",
            "user",
            Some(&user.id),
            "local login",
        );
        let issued = create_session(db, &user, client_type);
        Ok((user, issued))
    })?;
    session_response(&state, &user, client_type, &issued)
}

/* ---------------- Google login via Supabase ----------------
   Parity with php-api h_google(): the client completes Google OAuth
   against Supabase Auth (PKCE, system browser) and sends the Supabase
   access token; identity comes only from Supabase /auth/v1/user.
   Publishable key is a public client key; the Google client secret
   lives only in Supabase. Env may override both values (tests). */
fn supabase_url() -> String {
    std::env::var("SUPABASE_URL")
        .unwrap_or_else(|_| "https://xgnihnwkkwfukhvmxerz.supabase.co".into())
        .trim_end_matches('/')
        .to_string()
}
fn supabase_publishable_key() -> String {
    std::env::var("SUPABASE_PUBLISHABLE_KEY")
        .unwrap_or_else(|_| "sb_publishable_hmsC5MlMb2ah_wXnwgJ6eg__R47ZVNt".into())
}

/// Pure identity extraction from a Supabase /auth/v1/user payload:
/// (google_subject, email, full_name, avatar_url). Requires the google provider
/// and a verified email; client-supplied identity is never trusted.
fn google_identity(u: &Value) -> Result<(String, String, String, Option<String>, String), ApiErr> {
    let fail = || {
        err(
            StatusCode::UNAUTHORIZED,
            "google_identity_rejected",
            "Google sign-in could not be verified. Try again.",
        )
    };
    let mut email = u["email"].as_str().unwrap_or("").trim().to_lowercase();
    let meta = &u["user_metadata"];
    let app_meta = &u["app_metadata"];
    let mut is_google = app_meta["provider"].as_str() == Some("google")
        || app_meta["providers"]
            .as_array()
            .map(|a| a.iter().any(|v| v.as_str() == Some("google")))
            .unwrap_or(false);
    let mut subject: Option<String> = None;
    let mut identity_verified = false;
    if let Some(identities) = u["identities"].as_array() {
        for identity in identities {
            if identity["provider"].as_str() != Some("google") {
                continue;
            }
            is_google = true;
            let data = &identity["identity_data"];
            let sub = data["sub"]
                .as_str()
                .or_else(|| identity["id"].as_str())
                .unwrap_or("")
                .trim();
            if !sub.is_empty() {
                subject = Some(sub.to_string());
            }
            if data["email_verified"].as_bool() == Some(true)
                || data["email_verified"].as_str() == Some("true")
            {
                identity_verified = true;
            }
            if email.is_empty() {
                if let Some(e) = data["email"].as_str() {
                    email = e.trim().to_lowercase();
                }
            }
        }
    }
    if !is_google {
        return Err(fail());
    }
    let subject = match subject {
        Some(s) => s,
        None => {
            let uid = u["id"].as_str().unwrap_or("").trim();
            if uid.is_empty() {
                return Err(fail());
            }
            format!("supabase:{uid}")
        }
    };
    let verified = identity_verified
        || meta["email_verified"].as_bool() == Some(true)
        || meta["email_verified"].as_str() == Some("true")
        || u["email_confirmed_at"].as_str().map(|v| !v.is_empty()).unwrap_or(false);
    if !verified || !valid_email(&email) {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "google_email_unverified",
            "Your Google email is not verified. Verify it with Google, then try again.",
        ));
    }
    let mut name = meta["full_name"]
        .as_str()
        .or_else(|| meta["name"].as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if name.is_empty() {
        name = email.split('@').next().unwrap_or("TETHERLAB user").to_string();
    }
    name.truncate(120);
    let mut avatar = meta["avatar_url"]
        .as_str()
        .or_else(|| meta["picture"].as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if avatar.is_empty() {
        if let Some(identities) = u["identities"].as_array() {
            for identity in identities {
                let data = &identity["identity_data"];
                if let Some(a) = data["avatar_url"].as_str().or_else(|| data["picture"].as_str()) {
                    avatar = a.trim().to_string();
                    if !avatar.is_empty() { break; }
                }
            }
        }
    }
    let avatar_url = if avatar.starts_with("https://") && avatar.len() <= 1024 {
        Some(avatar)
    } else {
        None
    };
    // Sanitized extra identity claims for admin (v0.1.41): only what
    // Google/Supabase provides with login scopes; never tokens/password.
    let identity_data = u["identities"].as_array()
        .and_then(|a| a.iter().find(|i| i["provider"].as_str() == Some("google")));
    let data = identity_data.map(|i| &i["identity_data"]);
    let claim = |key: &str| -> Option<String> {
        meta[key].as_str()
            .or_else(|| data.and_then(|d| d[key].as_str()))
            .map(|v| v.trim().chars().take(255).collect::<String>())
            .filter(|v| !v.is_empty())
    };
    let mut identity = serde_json::Map::new();
    fn put(map: &mut serde_json::Map<String, Value>, k: &str, v: Option<String>) {
        if let Some(v) = v { map.insert(k.into(), Value::String(v)); }
    }
    put(&mut identity, "name", Some(name.clone()));
    put(&mut identity, "email", Some(email.clone()));
    put(&mut identity, "given_name", claim("given_name"));
    put(&mut identity, "family_name", claim("family_name"));
    put(&mut identity, "locale", claim("locale"));
    put(&mut identity, "hd", claim("hd"));
    put(&mut identity, "picture", avatar_url.clone());
    identity.insert("email_verified".into(), Value::Bool(true));
    put(&mut identity, "supabase_user_id", u["id"].as_str().map(str::to_owned));
    if let Some(providers) = app_meta["providers"].as_array() {
        let list: Vec<Value> = providers.iter()
            .filter_map(|v| v.as_str().map(|s| Value::String(s.chars().take(32).collect())))
            .collect();
        if !list.is_empty() { identity.insert("providers".into(), Value::Array(list)); }
    }
    put(&mut identity, "identity_created_at",
        identity_data.and_then(|i| i["created_at"].as_str()).map(str::to_owned));
    put(&mut identity, "last_sign_in_at", u["last_sign_in_at"].as_str().map(str::to_owned));
    let identity_json = Value::Object(identity).to_string();
    Ok((subject, email, name, avatar_url, identity_json))
}

#[derive(Deserialize)]
struct GoogleBody {
    supabase_access_token: String,
    client_type: Option<String>,
    #[serde(default)]
    device: Option<DeviceInfo>,
}

/// Verify a Supabase access token server-side and return the
/// /auth/v1/user payload. Token is used once, never stored/logged.
async fn fetch_supabase_user(token: &str) -> Result<Value, ApiErr> {
    let unreachable = || {
        err(
            StatusCode::BAD_GATEWAY,
            "google_verify_unreachable",
            "Google sign-in could not reach the verification server. Try again in a minute.",
        )
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
        .map_err(|_| unreachable())?;
    let resp = client
        .get(format!("{}/auth/v1/user", supabase_url()))
        .header("apikey", supabase_publishable_key())
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| unreachable())?;
    if !resp.status().is_success() {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "google_token_rejected",
            "Google sign-in could not be verified. Try again.",
        ));
    }
    resp.json().await.map_err(|_| unreachable())
}

async fn google_login(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<GoogleBody>,
) -> ApiResponse {
    let client_type = parse_client_type(body.client_type.as_deref())?;
    validate_client_type_origin(client_type, &headers)?;
    let token = body.supabase_access_token.trim().to_string();
    if token.is_empty() || token.len() > 8192 {
        return Err(unauthorized("Google sign-in could not be verified. Try again."));
    }
    let ip = client_ip(&state, &headers, &connect);
    let token_key = format!("google-token:{}", &hash_opaque_token(&token)[..16]);
    if !state.rate_ok(&[(&format!("google-ip:{ip}"), 20), (token_key.as_str(), 10)]) {
        return Err(rate_limited());
    }
    let payload = fetch_supabase_user(&token).await?;
    let (subject, email, full_name, avatar_url, identity_json) = google_identity(&payload)?;
    // Unusable password hash for Google-created accounts (random secret,
    // never disclosed); linked accounts keep their existing password.
    let unusable_hash = hash_password(&format!(
        "{}{}",
        random_opaque_token(),
        random_opaque_token()
    ))
    .map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "hash_error",
            "could not hash password",
        )
    })?;
    let device = body.device.clone();
    let geo = ip_geo(&ip).await;
    let ip_rec = valid_ip(&ip);
    let (user, issued) = transact(&state, |db| {
        let mut event = "login";
        let mut audit_action = "auth.google_login";
        let mut audit_detail = "Google login via Supabase";
        let existing_id = db
            .users
            .iter()
            .find(|u| u.google_subject.as_deref() == Some(subject.as_str()))
            .map(|u| u.id.clone());
        let user_id = match existing_id {
            Some(id) => id,
            None => {
                if let Some(record) = db.users.iter_mut().find(|u| u.email == email) {
                    if let Some(bound) = &record.google_subject {
                        if bound != &subject {
                            return Err(err(
                                StatusCode::CONFLICT,
                                "google_link_conflict",
                                "This email is already linked to a different Google account. Sign in with email and password.",
                            ));
                        }
                    }
                    record.google_subject = Some(subject.clone());
                    record.email_verified = true;
                    if avatar_url.is_some() {
                        record.avatar_url = avatar_url.clone();
                    }
                    if record.google_linked_at.is_none() {
                        record.google_linked_at = Some(now());
                    }
                    audit_action = "auth.google_link";
                    audit_detail = "Google account linked by verified email";
                    record.id.clone()
                } else {
                    if let Some(settings) = &db.settings {
                        if !settings.feature_flags.registrations_open {
                            return Err(forbidden(
                                "registrations are currently closed by the administrator",
                            ));
                        }
                    }
                    let user = UserRecord {
                        id: new_id(),
                        email: email.clone(),
                        full_name: full_name.clone(),
                        role: Role::User,
                        status: "active".into(),
                        email_verified: true,
                        auth_provider: "google".into(),
                        password_hash: Some(unusable_hash.clone()),
                        firebase_subject: None,
                        google_subject: Some(subject.clone()),
                        avatar_url: avatar_url.clone(),
                        google_linked_at: Some(now()),
                        last_google_login_at: Some(now()),
                        google_identity_json: Some(identity_json.clone()),
                        google_login_count: 0,
                        auth_version: 0,
                        subscription_tier: "free".into(),
                        subscription_expires_at: None,
                        is_demonstration_account: false,
                        created_at: now(),
                        last_login_at: Some(now()),
                        registration_ip: None,
                        last_login_ip: None,
                        last_seen_ip: None,
                        last_seen_at: None,
                        last_device: None,
                        last_device_at: None,
                        geo_country: None,
                        geo_region: None,
                        geo_city: None,
                        geo_ip: None,
                    };
                    let id = user.id.clone();
                    db.users.push(user);
                    db.wallets.push(Wallet {
                        user_id: id.clone(),
                        demo_credit_balance: 0,
                        updated_at: now(),
                    });
                    event = "register";
                    audit_action = "auth.google_register";
                    audit_detail = "Google registration via Supabase";
                    id
                }
            }
        };
        let record = db
            .users
            .iter_mut()
            .find(|u| u.id == user_id)
            .ok_or_else(|| unauthorized("Google sign-in could not be verified. Try again."))?;
        if record.status == "suspended" {
            return Err(forbidden("account suspended; contact support"));
        }
        record.last_login_at = Some(now());
        record.last_google_login_at = Some(now());
        record.google_identity_json = Some(identity_json.clone());
        record.google_login_count += 1;
        if record.google_linked_at.is_none() {
            record.google_linked_at = Some(now());
        }
        if avatar_url.is_some() {
            record.avatar_url = avatar_url.clone();
        }
        let user = record.clone();
        record_device(db, &user.id, event, ip_rec.clone(), device.clone(), geo.clone());
        db.audit(Some(&user), audit_action, "user", Some(&user.id), audit_detail);
        let issued = create_session(db, &user, client_type);
        Ok((user, issued))
    })?;
    session_response(&state, &user, client_type, &issued)
}

/* ---------------- Admin Google login (single allowlisted Gmail) ----------------
   Parity with php-api h_admin_google(): the admin panel completes
   Google OAuth against Supabase (PKCE, redirect back to /admin/) and
   sends the Supabase access token. Identity comes only from Supabase
   /auth/v1/user. This endpoint NEVER creates an account: the verified
   Google email must equal the one allowlisted admin Gmail
   (ADMIN_GOOGLE_EMAIL env may override) AND map to the existing
   super_admin record. Everything else is 403 admin_not_allowed with
   an audit entry and no session. */
fn admin_google_email() -> String {
    std::env::var("ADMIN_GOOGLE_EMAIL")
        .unwrap_or_else(|_| "roventistechnologies@gmail.com".into())
        .trim()
        .to_lowercase()
}

/// Pure allowlist decision: Ok only for the allowlisted email mapped
/// to an active super_admin whose bound Google subject (if any)
/// matches. Err carries the internal audit reason; the client always
/// sees the same flat refusal.
fn admin_google_decision(
    email: &str,
    allowlist: &str,
    record: Option<(&Role, &str, Option<&str>)>,
    subject: &str,
) -> Result<(), &'static str> {
    if email != allowlist {
        return Err("email_not_allowlisted");
    }
    let (role, status, bound) = record.ok_or("missing_super_admin")?;
    if *role != Role::SuperAdmin {
        return Err("not_super_admin");
    }
    if status == "suspended" {
        return Err("suspended");
    }
    if let Some(bound) = bound {
        if bound != subject {
            return Err("google_subject_mismatch");
        }
    }
    Ok(())
}

fn admin_google_denied(
    state: &AppState,
    email: Option<&str>,
    reason: &str,
    ip: &str,
) -> ApiErr {
    let detail = format!(
        "Admin Google login denied: {reason} (email {}, ip {ip})",
        email.unwrap_or("unknown")
    );
    // Audit the attempt (email/reason/ip only, never the token). Audit
    // failure must not turn a refusal into a 500.
    let _ = transact(state, |db| {
        db.audit(None, "auth.admin_google_denied", "user", None, detail.clone());
        Ok(())
    });
    err(
        StatusCode::FORBIDDEN,
        "admin_not_allowed",
        "This Google account is not allowed for admin.",
    )
}

async fn admin_google_login(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<GoogleBody>,
) -> ApiResponse {
    let client_type = parse_client_type(body.client_type.as_deref().or(Some("admin-browser")))?;
    if client_type != ClientType::AdminBrowser {
        return Err(bad(
            "admin Google login is only available from the admin panel",
        ));
    }
    let token = body.supabase_access_token.trim().to_string();
    if token.is_empty() || token.len() > 8192 {
        return Err(unauthorized("Google sign-in could not be verified. Try again."));
    }
    let ip = client_ip(&state, &headers, &connect);
    let token_key = format!("admin-google-token:{}", &hash_opaque_token(&token)[..16]);
    if !state.rate_ok(&[(&format!("admin-google-ip:{ip}"), 10), (token_key.as_str(), 10)]) {
        return Err(rate_limited());
    }
    let payload = fetch_supabase_user(&token).await?;
    let (subject, email, _full_name, avatar_url, identity_json) = match google_identity(&payload) {
        Ok(v) => v,
        Err(e) => {
            // Non-Google provider / unverified email: same flat refusal
            // as a wrong account.
            let raw = payload["email"].as_str().unwrap_or("").trim().to_lowercase();
            let shown = if valid_email(&raw) { Some(raw.as_str()) } else { None };
            return Err(admin_google_denied(&state, shown, e.1, &ip));
        }
    };
    let allowlist = admin_google_email();
    let device = body.device.clone();
    let geo = ip_geo(&ip).await;
    let ip_rec = valid_ip(&ip);
    let outcome = transact(&state, |db| {
        let record = db.users.iter().find(|u| u.email == email);
        let decision = admin_google_decision(
            &email,
            &allowlist,
            record.map(|u| (&u.role, u.status.as_str(), u.google_subject.as_deref())),
            &subject,
        );
        if let Err(reason) = decision {
            // Internal reason in the message slot only; converted to
            // the flat refusal + denied audit below.
            return Err(err(StatusCode::FORBIDDEN, "admin_not_allowed", reason));
        }
        let record = db
            .users
            .iter_mut()
            .find(|u| u.email == email)
            .expect("decision Ok implies record exists");
        record.google_subject = Some(subject.clone());
        record.email_verified = true;
        if avatar_url.is_some() {
            record.avatar_url = avatar_url.clone();
        }
        if record.google_linked_at.is_none() {
            record.google_linked_at = Some(now());
        }
        record.last_login_at = Some(now());
        record.last_google_login_at = Some(now());
        record.google_identity_json = Some(identity_json.clone());
        record.google_login_count += 1;
        let user = record.clone();
        record_device(db, &user.id, "login", ip_rec.clone(), device.clone(), geo.clone());
        db.audit(
            Some(&user),
            "auth.admin_google_login",
            "user",
            Some(&user.id),
            "Admin Google login via Supabase (allowlisted Gmail)",
        );
        let issued = create_session(db, &user, ClientType::AdminBrowser);
        Ok((user, issued))
    });
    let (user, issued) = match outcome {
        Ok(v) => v,
        Err(e) if e.1 == "admin_not_allowed" => {
            return Err(admin_google_denied(&state, Some(&email), &e.2, &ip));
        }
        Err(e) => return Err(e),
    };
    session_response(&state, &user, ClientType::AdminBrowser, &issued)
}

/// Outcome of resolving a verified Firebase identity against local records.
/// Identity is the immutable subject; email is only a collision check.
#[derive(Debug, PartialEq, Eq)]
enum FirebaseBinding {
    /// Subject already bound (or legacy profile id == subject): sign in.
    Existing(String),
    /// No subject bound and email unused: create a fresh profile.
    Create,
    /// Email belongs to another account (local or different subject):
    /// linking requires proof of control of that account, which this
    /// endpoint does not have — refuse instead of taking it over.
    Conflict,
}

fn resolve_firebase_binding(users: &[UserRecord], subject: &str, email: &str) -> FirebaseBinding {
    if let Some(u) = users.iter().find(|u| {
        u.firebase_subject.as_deref() == Some(subject)
            || (u.auth_provider == "firebase" && u.firebase_subject.is_none() && u.id == subject)
    }) {
        return FirebaseBinding::Existing(u.id.clone());
    }
    if users.iter().any(|u| u.email == email) {
        return FirebaseBinding::Conflict;
    }
    FirebaseBinding::Create
}

#[derive(Deserialize, Default)]
struct SessionSyncBody {
    client_type: Option<String>,
}

/// Firebase mode: verify the Firebase ID token, bind/create the server
/// profile by immutable subject, then issue a server session (the Firebase
/// token itself is not accepted anywhere else). Local mode: profile sync
/// for an already-authenticated server session; no new session is issued
/// (that would defeat the absolute session expiry).
async fn session_sync(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResponse {
    let parsed: SessionSyncBody = if body.is_empty() {
        SessionSyncBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| bad("invalid request body"))?
    };
    let client_type = parse_client_type(parsed.client_type.as_deref())?;
    validate_client_type_origin(client_type, &headers)?;
    // Rate-limit before any token verification (Firebase JWKS work) or
    // session issuance: per IP, and per presented token when there is one.
    let ip = client_ip(&state, &headers, &connect);
    let token_key = bearer_token(&headers).map(|t| hash_opaque_token(t)[..16].to_string());
    let ip_key = format!("session-sync-ip:{ip}");
    let token_rate_key = token_key.map(|k| format!("session-sync-token:{k}"));
    let mut checks: Vec<(&str, u32)> = vec![(ip_key.as_str(), 30)];
    if let Some(key) = token_rate_key.as_deref() {
        checks.push((key, 20));
    }
    if !state.rate_ok(&checks) {
        return Err(rate_limited());
    }
    if state.auth.mode != "firebase" {
        let user = authenticate(&state, &headers).await?;
        return Ok(Json(json!({ "user": PublicUser::from(&user) })).into_response());
    }
    let token = bearer_token(&headers).ok_or_else(|| unauthorized("missing bearer token"))?;
    let claims = state
        .auth
        .verify_firebase_token(token)
        .await
        .map_err(|e| unauthorized(format!("invalid Firebase ID token: {e}")))?;
    let (user, issued) = transact(&state, |db| {
        match resolve_firebase_binding(&db.users, &claims.sub, &claims.email) {
            FirebaseBinding::Conflict => Err(err(
                StatusCode::CONFLICT,
                "account_linking_required",
                "an account with this email already exists; sign in with the original method to link identities",
            )),
            FirebaseBinding::Existing(id) => {
                let (status, current_email) = {
                    let existing = db.users.iter().find(|u| u.id == id).unwrap();
                    (existing.status.clone(), existing.email.clone())
                };
                if status == "suspended" {
                    return Err(forbidden("account suspended; contact support"));
                }
                // Bind legacy profiles; refresh the verified email only
                // when it does not collide with a different account.
                if current_email != claims.email
                    && db
                        .users
                        .iter()
                        .any(|u| u.id != id && u.email == claims.email)
                {
                    return Err(err(
                        StatusCode::CONFLICT,
                        "account_linking_required",
                        "verified email belongs to a different account",
                    ));
                }
                let existing = db.users.iter_mut().find(|u| u.id == id).unwrap();
                existing.firebase_subject = Some(claims.sub.clone());
                existing.email = claims.email.clone();
                existing.email_verified = true;
                existing.last_login_at = Some(now());
                let user = existing.clone();
                db.audit(
                    Some(&user),
                    "auth.session_sync",
                    "user",
                    Some(&user.id),
                    "firebase session issued",
                );
                let issued = create_session(db, &user, client_type);
                Ok((user, issued))
            }
            FirebaseBinding::Create => {
                let user = UserRecord {
                    id: new_id(),
                    email: claims.email.clone(),
                    full_name: claims
                        .email
                        .split('@')
                        .next()
                        .unwrap_or("User")
                        .to_string(),
                    role: Role::User,
                    status: "active".into(),
                    email_verified: true,
                    auth_provider: "firebase".into(),
                    password_hash: None,
                    firebase_subject: Some(claims.sub.clone()),
                    google_subject: None,
                    avatar_url: None,
                    google_linked_at: None,
                    last_google_login_at: None,
                    google_identity_json: None,
                    google_login_count: 0,
                    auth_version: 0,
                    subscription_tier: "free".into(),
                    subscription_expires_at: None,
                    is_demonstration_account: false,
                    created_at: now(),
                    last_login_at: Some(now()),
                    registration_ip: None, last_login_ip: None, last_seen_ip: None, last_seen_at: None,
                    last_device: None, last_device_at: None, geo_country: None, geo_region: None,
                    geo_city: None, geo_ip: None,
                };
                let user_id = user.id.clone();
                db.users.push(user.clone());
                db.wallets.push(Wallet {
                    user_id: user_id.clone(),
                    demo_credit_balance: 0,
                    updated_at: now(),
                });
                // New accounts start empty: 0 credits.
                db.audit(
                    Some(&user),
                    "auth.session_sync",
                    "user",
                    Some(&user_id),
                    "firebase profile created",
                );
                let issued = create_session(db, &user, client_type);
                Ok((user, issued))
            }
        }
    })?;
    session_response(&state, &user, client_type, &issued)
}

#[derive(Deserialize, Default)]
struct RefreshBody {
    refresh_token: Option<String>,
}

enum RefreshOutcome {
    Rotated(Box<UserRecord>, ClientType, IssuedSession),
    /// Immediately-previous token presented within the rotation grace
    /// window (concurrent refresh): no rotation, no revocation.
    Conflict,
    /// Reuse of a rotated-out token after the grace window: session
    /// revoked (committed).
    Reuse,
    Invalid,
}

/// Concurrent-refresh grace: the immediately previous token presented
/// within this many seconds of rotation is a conflict, not reuse.
const REFRESH_REUSE_GRACE_SECS: i64 = 10;

fn refresh_reuse_within_grace(
    last_rotated_at: Option<chrono::DateTime<chrono::Utc>>,
    at: chrono::DateTime<chrono::Utc>,
) -> bool {
    match last_rotated_at {
        Some(rotated) => (at - rotated).num_seconds() <= REFRESH_REUSE_GRACE_SECS,
        None => false,
    }
}

/// True when `presented_hash` is the session's immediately previous token
/// and the session is still live within the rotation grace window.
fn is_grace_conflict(db: &Db, presented_hash: &str, at: chrono::DateTime<chrono::Utc>) -> bool {
    db.sessions.iter().any(|session| {
        session.revoked_at.is_none()
            && session.expires_at > at
            && session.previous_refresh_hashes.last().map(String::as_str) == Some(presented_hash)
            && refresh_reuse_within_grace(session.last_rotated_at, at)
            && db.users.iter().any(|u| {
                u.id == session.user_id
                    && u.status != "suspended"
                    && u.auth_version == session.auth_version
            })
    })
}

fn refresh_conflict_err() -> ApiErr {
    err(
        StatusCode::CONFLICT,
        "refresh_conflict",
        "refresh token was just rotated; retry with the current token",
    )
}

/// Rotate a refresh token. Cookie path requires the CSRF header and an
/// allowlisted Origin (when present), selects the per-app cookie (see
/// `select_refresh_cookie`), and never returns the new token in JSON.
/// JSON-body path is for native/Tauri. Rotation is atomic; presenting a
/// previous token within the grace window is a 409 conflict with no
/// revocation, after the grace window it revokes the session.
async fn refresh(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResponse {
    let parsed: RefreshBody = if body.is_empty() {
        RefreshBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| bad("invalid request body"))?
    };
    let body_token = parsed
        .refresh_token
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    // (presented token, cookie name when cookie-presented)
    let (presented, cookie_name) = match body_token {
        Some(token) => (token, None),
        None => {
            let selection = select_refresh_cookie(&headers)?;
            if selection.ambiguous {
                return Err(ambiguous_cookie_err());
            }
            match (selection.name, selection.value) {
                (Some(name), Some(token)) => (token, Some(name)),
                _ => return Err(unauthorized("missing refresh token")),
            }
        }
    };
    if cookie_name.is_some() {
        check_cookie_csrf(&state, &headers)?;
    }
    let ip = client_ip(&state, &headers, &connect);
    let presented_hash = hash_opaque_token(&presented);
    if !state.rate_ok(&[
        (&format!("refresh-ip:{ip}"), 30),
        (&format!("refresh-token:{}", &presented_hash[..16]), 30),
    ]) {
        return Err(rate_limited());
    }
    // Grace-conflict read-check first: no transaction (and no persist)
    // when a concurrent refresh just rotated this token.
    {
        let db = state.store.read_db();
        if is_grace_conflict(&db, &presented_hash, now()) {
            return Err(refresh_conflict_err());
        }
    }
    let outcome = transact(&state, |db| {
        // Re-check under the write lock: a concurrent rotation may have
        // landed between the read-check and this transaction.
        if is_grace_conflict(db, &presented_hash, now()) {
            return Ok(RefreshOutcome::Conflict);
        }
        // Reuse: a rotated-out token was presented again after the grace.
        if let Some(session) = db
            .sessions
            .iter_mut()
            .find(|s| s.previous_refresh_hashes.contains(&presented_hash))
        {
            if session.revoked_at.is_none() {
                session.revoked_at = Some(now());
                let user_id = session.user_id.clone();
                let actor = db.users.iter().find(|u| u.id == user_id).cloned();
                db.audit(
                    actor.as_ref(),
                    "auth.refresh_reuse",
                    "session",
                    Some(&user_id),
                    "rotated refresh token presented again; session revoked",
                );
            }
            return Ok(RefreshOutcome::Reuse);
        }
        let Some(idx) = db
            .sessions
            .iter()
            .position(|s| s.refresh_hash == presented_hash)
        else {
            return Ok(RefreshOutcome::Invalid);
        };
        let session = db.sessions[idx].clone();
        let Some(user) = db.users.iter().find(|u| u.id == session.user_id).cloned() else {
            db.sessions[idx].revoked_at = Some(now());
            return Ok(RefreshOutcome::Invalid);
        };
        if session.revoked_at.is_some()
            || session.expires_at <= now()
            || session.auth_version != user.auth_version
            || user.status == "suspended"
        {
            if db.sessions[idx].revoked_at.is_none() {
                db.sessions[idx].revoked_at = Some(now());
            }
            return Ok(RefreshOutcome::Invalid);
        }
        let new_token = random_opaque_token();
        let rotated_at = now();
        let record = &mut db.sessions[idx];
        record
            .previous_refresh_hashes
            .push(record.refresh_hash.clone());
        record.refresh_hash = hash_opaque_token(&new_token);
        record.last_rotated_at = Some(rotated_at);
        record.last_used_at = rotated_at;
        let issued = IssuedSession {
            session_id: record.id.clone(),
            refresh_token: new_token,
            expires_at: record.expires_at,
        };
        Ok(RefreshOutcome::Rotated(
            Box::new(user),
            ClientType::from_stored(&session.client_type),
            issued,
        ))
    })?;
    match outcome {
        RefreshOutcome::Rotated(user, client_type, issued) => {
            let remaining = (issued.expires_at - now())
                .num_seconds()
                .clamp(0, SESSION_TTL_SECS);
            // A cookie-presented refresh always answers with a cookie,
            // even if the stored session claims a native client type:
            // the new token must never land in a JSON body a browser
            // page can read.
            let delivery = match cookie_name {
                Some(name) => RefreshDelivery::Cookie(name),
                None => RefreshDelivery::for_client_type(client_type),
            };
            session_response_max_age(&state, &user, delivery, &issued, remaining)
        }
        RefreshOutcome::Conflict => Err(refresh_conflict_err()),
        RefreshOutcome::Reuse | RefreshOutcome::Invalid => match cookie_name {
            // Dead cookie: clear the correct per-app cookie so the client
            // stops presenting it.
            Some(name) => {
                let mut response = with_clear_cookie_named(
                    &state,
                    json!({ "error": { "code": "unauthorized", "message": "invalid or expired refresh token" } }),
                    name,
                );
                *response.status_mut() = StatusCode::UNAUTHORIZED;
                Ok(response)
            }
            None => Err(unauthorized("invalid or expired refresh token")),
        },
    }
}

/// Revoke the presented session (access token, refresh body, or cookie).
/// Idempotent: repeated/unknown logouts still succeed and clear the
/// correct per-app cookie. Rate-limited per IP; when a refresh cookie is
/// presented (and no body token overrides it) the CSRF check applies.
/// When no live session matches, no transaction/persist happens.
async fn logout(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResponse {
    let ip = client_ip(&state, &headers, &connect);
    if !state.rate_ok(&[(&format!("logout-ip:{ip}"), 30)]) {
        return Err(rate_limited());
    }
    let parsed: RefreshBody = if body.is_empty() {
        RefreshBody::default()
    } else {
        serde_json::from_slice(&body).unwrap_or_default()
    };
    let body_token = parsed
        .refresh_token
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    let selection = select_refresh_cookie(&headers)?;
    // A presented refresh cookie is always acted on (revoked and/or
    // cleared), so its presence requires the CSRF check.
    if selection.any_present {
        check_cookie_csrf(&state, &headers)?;
    }
    if selection.ambiguous {
        // Both apps' cookies present, no selecting header: clearing or
        // revoking either would clobber the other app's session.
        return Err(ambiguous_cookie_err());
    }
    let clear_name = selection.name.unwrap_or(REFRESH_COOKIE_NAME);
    let mut session_id: Option<String> = None;
    if let Some(token) = bearer_token(&headers) {
        if let Ok(claims) = state.auth.verify_access_token(token) {
            session_id = claims.sid;
        }
    }
    let presented_hash = body_token
        .or_else(|| selection.value.clone())
        .map(|t| hash_opaque_token(&t));
    let matches = |session: &SessionRecord| {
        session_id.as_deref() == Some(session.id.as_str())
            || presented_hash.as_deref() == Some(session.refresh_hash.as_str())
            || presented_hash
                .as_ref()
                .map(|h| session.previous_refresh_hashes.contains(h))
                .unwrap_or(false)
    };
    // Read-check first: unknown/already-revoked logouts must not run a
    // transaction or rewrite the store.
    let any_live_match = {
        let db = state.store.read_db();
        db.sessions
            .iter()
            .any(|session| session.revoked_at.is_none() && matches(session))
    };
    if any_live_match {
        transact(&state, |db| {
            for session in db.sessions.iter_mut() {
                if matches(session) && session.revoked_at.is_none() {
                    session.revoked_at = Some(now());
                }
            }
            Ok(())
        })?;
    }
    Ok(with_clear_cookie_named(
        &state,
        json!({ "ok": true }),
        clear_name,
    ))
}

/// Identify the user behind a current (not rotated-out) refresh token:
/// live session, matching auth_version, existing user. Used by
/// logout-all when no valid access token is presented.
fn user_for_refresh_token(db: &Db, presented_hash: &str) -> Option<UserRecord> {
    let session = db
        .sessions
        .iter()
        .find(|s| s.refresh_hash == presented_hash)?;
    if session.revoked_at.is_some() || session.expires_at <= now() {
        return None;
    }
    let user = db.users.iter().find(|u| u.id == session.user_id)?;
    if session.auth_version != user.auth_version {
        return None;
    }
    Some(user.clone())
}

/// Revoke every session for the identified user. Identification accepts a
/// valid access token OR a current refresh token (body, or the selected
/// per-app cookie with the CSRF check), so an expired access token does
/// not strand live sessions. Clears the correct per-app cookie.
async fn logout_all(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResponse {
    let ip = client_ip(&state, &headers, &connect);
    if !state.rate_ok(&[(&format!("logout-all-ip:{ip}"), 30)]) {
        return Err(rate_limited());
    }
    let parsed: RefreshBody = if body.is_empty() {
        RefreshBody::default()
    } else {
        serde_json::from_slice(&body).unwrap_or_default()
    };
    let body_token = parsed
        .refresh_token
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    let selection = select_refresh_cookie(&headers)?;
    if selection.ambiguous {
        return Err(ambiguous_cookie_err());
    }
    let clear_name = selection.name.unwrap_or(REFRESH_COOKIE_NAME);

    // 1) Valid access token.
    let mut access_error: Option<ApiErr> = None;
    let mut identified: Option<UserRecord> = None;
    if bearer_token(&headers).is_some() {
        match authenticate(&state, &headers).await {
            Ok(user) => identified = Some(user),
            Err(e) => access_error = Some(e),
        }
    }
    // 2) Refresh token in the body.
    if identified.is_none() {
        if let Some(token) = &body_token {
            let hash = hash_opaque_token(token);
            let db = state.store.read_db();
            identified = user_for_refresh_token(&db, &hash);
        }
    }
    // 3) Refresh cookie (CSRF-checked: it is the credential here).
    if identified.is_none() && body_token.is_none() && selection.any_present {
        check_cookie_csrf(&state, &headers)?;
        if let Some(token) = &selection.value {
            let hash = hash_opaque_token(token);
            let db = state.store.read_db();
            identified = user_for_refresh_token(&db, &hash);
        }
    }
    let Some(user) = identified else {
        return Err(
            access_error.unwrap_or_else(|| unauthorized("missing or invalid session credentials"))
        );
    };
    let user_id = user.id.clone();
    transact(&state, |db| {
        db.revoke_user_sessions(&user_id);
        let actor = db.users.iter().find(|u| u.id == user_id).cloned();
        db.audit(
            actor.as_ref().or(Some(&user)),
            "auth.logout_all",
            "user",
            Some(&user_id),
            "all sessions revoked",
        );
        Ok(())
    })?;
    Ok(with_clear_cookie_named(
        &state,
        json!({ "ok": true }),
        clear_name,
    ))
}

#[derive(Deserialize)]
struct ForgotBody {
    email: String,
}

/// Always the same generic response (enumeration protection). A reset
/// token is created only for an existing active local account; delivery
/// is via a mail transport that does not exist in this build, except the
/// explicit test adapter (debug/dev-tools build + TETHERLAB_ENV=test +
/// TETHERLAB_TEST_RESET_DELIVERY=1), which returns the token in-band for
/// integration tests. The token is never logged.
async fn forgot_password(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<ForgotBody>,
) -> ApiResponse {
    let email = body.email.trim().to_lowercase();
    let ip = client_ip(&state, &headers, &connect);
    if !state.rate_ok(&[
        (&format!("forgot:{}:{ip}", account_key(&email)), 5),
        (&format!("forgot-account:{}", account_key(&email)), 15),
        (&format!("forgot-ip:{ip}"), 20),
    ]) {
        return Err(rate_limited());
    }
    let generic = "If an account exists for this email, password-reset instructions will be sent.";
    let mut test_token: Option<String> = None;
    if valid_email(&email) && state.auth.mode == "local" {
        let token = random_opaque_token();
        let token_hash = hash_opaque_token(&token);
        let created = transact(&state, |db| {
            let Some(user) = db
                .users
                .iter()
                .find(|u| {
                    u.email == email
                        && u.auth_provider == "local"
                        && u.status == "active"
                        && u.password_hash.is_some()
                })
                .cloned()
            else {
                return Ok(false);
            };
            db.prune_expired_auth();
            // Invalidate any prior unused tokens for this account.
            for reset in db.password_resets.iter_mut() {
                if reset.user_id == user.id && reset.used_at.is_none() {
                    reset.used_at = Some(now());
                }
            }
            let created = now();
            db.password_resets.push(PasswordResetRecord {
                id: new_id(),
                user_id: user.id.clone(),
                token_hash: token_hash.clone(),
                expires_at: created + Duration::minutes(30),
                used_at: None,
                created_at: created,
            });
            db.audit(
                Some(&user),
                "auth.password_reset_requested",
                "user",
                Some(&user.id),
                "password reset token issued",
            );
            Ok(true)
        })?;
        if created
            && cfg!(any(debug_assertions, feature = "dev-tools"))
            && state.auth.env == "test"
            && state.auth.test_reset_delivery
        {
            test_token = Some(token);
        }
    }
    let mut response_body = json!({ "message": generic });
    if let Some(token) = test_token {
        response_body["reset_token"] = json!(token);
    }
    Ok(Json(response_body).into_response())
}

#[derive(Deserialize)]
struct ResetPasswordBody {
    token: String,
    new_password: String,
}

/// Consume a reset token atomically: single-use, 30-minute expiry, bumps
/// auth_version and revokes all sessions. Invalid/expired/reused tokens
/// all get the same generic error.
async fn reset_password(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<ResetPasswordBody>,
) -> ApiResponse {
    let ip = client_ip(&state, &headers, &connect);
    let token_hash = hash_opaque_token(body.token.trim());
    if !state.rate_ok(&[
        (&format!("reset-token:{}", &token_hash[..16]), 10),
        (&format!("reset-ip:{ip}"), 30),
    ]) {
        return Err(rate_limited());
    }
    // Validate the token before spending Argon2 work on the new password:
    // an invalid/expired/reused token gets the generic error immediately.
    // (The transaction below revalidates atomically before consuming it.)
    {
        let db = state.store.read_db();
        let valid = db
            .password_resets
            .iter()
            .find(|r| r.token_hash == token_hash)
            .map(|reset| {
                reset.used_at.is_none()
                    && reset.expires_at > now()
                    && db.users.iter().any(|u| {
                        u.id == reset.user_id && u.status == "active" && u.auth_provider == "local"
                    })
            })
            .unwrap_or(false);
        if !valid {
            return Err(bad("reset link is invalid or has expired"));
        }
    }
    let issues = password_issues(&body.new_password);
    if !issues.is_empty() {
        return Err(bad(format!("password needs {}", issues.join(", "))));
    }
    let new_hash = hash_password(&body.new_password).map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "hash_error",
            "could not hash password",
        )
    })?;
    let done = transact(&state, |db| {
        let Some(idx) = db
            .password_resets
            .iter()
            .position(|r| r.token_hash == token_hash)
        else {
            return Ok(false);
        };
        let reset = db.password_resets[idx].clone();
        if reset.used_at.is_some() || reset.expires_at <= now() {
            return Ok(false);
        }
        let Some(user_idx) = db.users.iter().position(|u| u.id == reset.user_id) else {
            return Ok(false);
        };
        if db.users[user_idx].status != "active" || db.users[user_idx].auth_provider != "local" {
            return Ok(false);
        }
        db.password_resets[idx].used_at = Some(now());
        for other in db.password_resets.iter_mut() {
            if other.user_id == reset.user_id && other.used_at.is_none() {
                other.used_at = Some(now());
            }
        }
        let user = &mut db.users[user_idx];
        user.password_hash = Some(new_hash.clone());
        user.auth_version = user.auth_version.saturating_add(1);
        let user = user.clone();
        db.revoke_user_sessions(&user.id);
        db.audit(
            Some(&user),
            "auth.password_reset",
            "user",
            Some(&user.id),
            "password reset via token; all sessions revoked",
        );
        Ok(true)
    })?;
    if !done {
        return Err(bad("reset link is invalid or has expired"));
    }
    Ok(with_clear_cookie_named(
        &state,
        json!({ "message": "Password reset. Sign in with your new password." }),
        clear_cookie_name_for(&headers),
    ))
}

async fn me(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let user = authenticate(&state, &headers).await?;
    Ok(Json(json!({ "user": PublicUser::from(&user) })))
}

#[derive(Deserialize)]
struct UpdateMeBody {
    full_name: String,
}

async fn update_me(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<UpdateMeBody>,
) -> ApiResult {
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone();
    if body.full_name.trim().len() < 2 || body.full_name.trim().len() > 120 {
        return Err(bad("full name is required"));
    }
    let full_name = body.full_name.trim().to_string();
    let updated = transact(&state, |db| {
        revalidate_user_session(db, &user, session_id.as_deref())?;
        let record = db
            .users
            .iter_mut()
            .find(|u| u.id == user.id)
            .ok_or_else(|| not_found("user"))?;
        record.full_name = full_name.clone();
        Ok(record.clone())
    })?;
    Ok(Json(json!({ "user": PublicUser::from(&updated) })))
}

#[derive(Deserialize)]
struct ChangePasswordBody {
    current_password: String,
    new_password: String,
}

/// Verify current password, apply policy, bump auth_version and revoke
/// every session (including the caller's) atomically.
async fn change_password(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<ChangePasswordBody>,
) -> ApiResponse {
    let user = authenticate(&state, &headers).await?;
    if state.auth.mode == "firebase" {
        return Err(err(
            StatusCode::NOT_IMPLEMENTED,
            "firebase_auth",
            "Password changes are handled by Firebase Authentication in firebase mode",
        ));
    }
    let ip = client_ip(&state, &headers, &connect);
    if !state.rate_ok(&[
        (&format!("change-password:{}:{ip}", user.id), 10),
        (&format!("change-password-account:{}", user.id), 20),
        (&format!("change-password-ip:{ip}"), 30),
    ]) {
        return Err(rate_limited());
    }
    let issues = password_issues(&body.new_password);
    if !issues.is_empty() {
        return Err(bad(format!("password needs {}", issues.join(", "))));
    }
    let ok = user
        .password_hash
        .as_deref()
        .map(|h| verify_password(&body.current_password, h))
        .unwrap_or(false);
    if !ok {
        return Err(unauthorized("current password is incorrect"));
    }
    let expected_hash = user.password_hash.clone();
    let new_hash = hash_password(&body.new_password).map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "hash_error",
            "could not hash password",
        )
    })?;
    let user_id = user.id.clone();
    transact(&state, |db| {
        let record = db
            .users
            .iter_mut()
            .find(|u| u.id == user_id)
            .ok_or_else(|| not_found("user"))?;
        if record.password_hash != expected_hash {
            return Err(unauthorized("current password is incorrect"));
        }
        record.password_hash = Some(new_hash.clone());
        record.auth_version = record.auth_version.saturating_add(1);
        let updated = record.clone();
        db.revoke_user_sessions(&user_id);
        db.audit(
            Some(&updated),
            "auth.change_password",
            "user",
            Some(&user_id),
            "password changed; all sessions revoked",
        );
        Ok(())
    })?;
    Ok(with_clear_cookie_named(
        &state,
        json!({ "message": "Password changed. Sign in again." }),
        clear_cookie_name_for(&headers),
    ))
}

/* ---------------- catalogue / networks / announcements ---------------- */

async fn list_products(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    let mut items: Vec<Product> = db
        .products
        .iter()
        .filter(|p| p.active)
        .filter(|p| db.networks.iter().any(|n| n.id == p.network && n.enabled))
        .filter(|p| q.network.as_deref().map(|n| p.network == n).unwrap_or(true))
        .filter(|p| q.matches(&format!("{} {} {}", p.name, p.network, p.description)))
        .cloned()
        .collect();
    sort_products(&mut items, &q);
    Ok(Json(paginate(items, q.page(), q.page_size())))
}

fn sort_products(items: &mut [Product], q: &ListQuery) {
    let desc = q.dir.as_deref() == Some("desc");
    match q.sort.as_deref() {
        Some("amount") => items.sort_by(|a, b| {
            a.simulated_usdt_amount
                .partial_cmp(&b.simulated_usdt_amount)
                .unwrap()
        }),
        Some("cost") => items.sort_by_key(|p| p.effective_price_90()),
        Some("name") => items.sort_by(|a, b| a.name.cmp(&b.name)),
        _ => items.sort_by_key(|p| p.sort_order),
    }
    if desc {
        items.reverse();
    }
}

async fn list_networks(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    Ok(Json(json!({ "items": db.networks })))
}

/// Live = active and inside the schedule window (None bound = open).
/// Window is [starts_at, ends_at): live at the start instant, expired
/// at the end instant. Mirrors tl_announcement_is_live in the PHP API.
fn announcement_is_live(a: &Announcement, at: DateTime<Utc>) -> bool {
    a.active
        && a.starts_at.map(|s| s <= at).unwrap_or(true)
        && a.ends_at.map(|e| e > at).unwrap_or(true)
}

/// Live announcements, newest first (signed-in list + public banner).
fn live_announcements(db: &Db, at: DateTime<Utc>) -> Vec<Announcement> {
    let mut items: Vec<Announcement> = db
        .announcements
        .iter()
        .filter(|a| announcement_is_live(a, at))
        .cloned()
        .collect();
    items.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    items
}

async fn list_announcements(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    Ok(Json(json!({ "items": live_announcements(&db, now()) })))
}

/// Public (no auth): live announcements for the landing banner. Same
/// active + schedule-window filter as the signed-in list, newest first.
async fn public_announcements(State(state): State<Arc<AppState>>) -> ApiResult {
    let db = state.store.read_db();
    Ok(Json(json!({ "items": live_announcements(&db, now()) })))
}

/* ---------------- dashboard ---------------- */

async fn dashboard(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    let user = authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    let runs: Vec<&SimulationRun> = db
        .simulations
        .iter()
        .filter(|r| r.user_id == user.id)
        .collect();
    let balance = db
        .wallets
        .iter()
        .find(|w| w.user_id == user.id)
        .map(|w| w.demo_credit_balance)
        .unwrap_or(0);
    // f64::sum of an empty iterator is -0.0; normalize so empty accounts
    // report 0, never -0.
    let volume: f64 = runs.iter().map(|r| r.simulated_usdt_amount).sum::<f64>() + 0.0;
    let mut breakdown = Vec::new();
    for network in ["trc20", "erc20", "bep20"] {
        let subset: Vec<&&SimulationRun> = runs.iter().filter(|r| r.network == network).collect();
        breakdown.push(json!({
            "network": network,
            "runs": subset.len(),
            "simulated_volume": subset.iter().map(|r| r.simulated_usdt_amount).sum::<f64>() + 0.0,
        }));
    }
    let days = match q.range.as_deref() {
        Some("weekly") => 7 * 7,
        Some("monthly") => 30 * 6,
        _ => 14,
    };
    let bucket_days = match q.range.as_deref() {
        Some("weekly") => 7,
        Some("monthly") => 30,
        _ => 1,
    };
    let mut activity = Vec::new();
    let buckets = days / bucket_days;
    for i in (0..buckets).rev() {
        let start = now() - Duration::days((i + 1) * bucket_days);
        let end = now() - Duration::days(i * bucket_days);
        let subset: Vec<&&SimulationRun> = runs
            .iter()
            .filter(|r| r.created_at >= start && r.created_at < end)
            .collect();
        activity.push(json!({
            "date": start.format("%Y-%m-%d").to_string(),
            "runs": subset.len(),
            "simulated_volume": subset.iter().map(|r| r.simulated_usdt_amount).sum::<f64>() + 0.0,
        }));
    }
    let mut recent: Vec<SimulationRun> = runs.iter().map(|r| (*r).clone()).collect();
    recent.sort_by_key(|x| std::cmp::Reverse(x.created_at));
    recent.truncate(8);
    Ok(Json(json!({
        "demo_credit_balance": balance,
        "total_simulation_runs": runs.len(),
        "total_simulated_usdt_volume": volume,
        "account_status": user.status,
        "subscription_tier": user.subscription_tier,
        "network_breakdown": breakdown,
        "activity": activity,
        "recent_simulations": recent,
    })))
}

/* ---------------- runs ---------------- */

#[derive(Deserialize)]
struct RunSimulationBody {
    product_id: String,
    /// Optional; absent = 90. Only 90/180 are sold (else 400).
    #[serde(default)]
    duration_days: Option<i64>,
}

/// Buying a product creates a PENDING order: credits are debited
/// atomically (held) in the caller's transaction and stay held until an
/// administrator completes or rejects the order (reject refunds via the
/// ledger — see review_order_db). The server picks the price from the
/// product's 90/180-day prices; the client never sends a price. The run
/// snapshots both `duration_days` and the charged
/// `demo_credits_spent`. Fictional, in-app only; nothing is sent to any
/// external wallet. Mirrors PHP h_run_simulation.
fn create_pending_order_db(
    db: &mut Db,
    user: &UserRecord,
    product_id: &str,
    duration_days: i64,
    key: &str,
    fingerprint: &str,
) -> Result<Value, ApiErr> {
    if !matches!(duration_days, 90 | 180) {
        return Err(bad("duration_days must be 90 or 180"));
    }
    match db.idempotent_replay("simulation", key, &user.id, fingerprint) {
        Ok(Some(replay)) => return Ok(replay),
        Ok(None) => {}
        Err(e) => return Err(err(StatusCode::CONFLICT, "idempotency_conflict", e)),
    }
    if let Some(settings) = &db.settings {
        if !settings.feature_flags.simulator_enabled && !user.role.is_admin() {
            return Err(forbidden("currently disabled by the administrator"));
        }
    }
    let product = db
        .products
        .iter()
        .find(|p| p.id == product_id && p.active)
        .cloned()
        .ok_or_else(|| not_found("active product"))?;
    if !db
        .networks
        .iter()
        .any(|n| n.id == product.network && n.enabled)
    {
        return Err(forbidden(format!(
            "network {} is currently disabled",
            product.network
        )));
    }
    let price = product
        .price_for_duration(duration_days)
        .ok_or_else(|| bad("duration_days must be 90 or 180"))?;
    let run_id = new_id();
    db.apply_credit_delta(
        &user.id,
        -price,
        "simulation_spend",
        &format!(
            "Local: {} ({duration_days} days, fictional credits)",
            product.name
        ),
        Some(&run_id),
        Some(&user.id),
    )
    .map_err(|e| err(StatusCode::PAYMENT_REQUIRED, "insufficient_demo_credits", e))?;
    let run = SimulationRun {
        id: run_id,
        reference: reference("TL"),
        user_id: user.id.clone(),
        product_id: product.id.clone(),
        product_name: product.name.clone(),
        network: product.network.clone(),
        mode: "local_simulation".into(),
        simulated_usdt_amount: product.simulated_usdt_amount,
        demo_credits_spent: price,
        duration_days,
        status: "pending".into(),
        steps: crate::simulator::pending_order_steps(price, duration_days),
        created_at: now(),
    };
    db.simulations.push(run.clone());
    db.notify(
        &user.id,
        "Order pending",
        &format!(
            "{} — {} USDT, {duration_days} days (fictional, in-app only). Reference {}. {price} credits are held until an administrator completes or rejects this order; nothing is sent to any external wallet.",
            product.name,
            crate::simulator::format_amount(product.simulated_usdt_amount),
            run.reference
        ),
        "info",
    );
    db.audit(
        Some(user),
        "simulation.create",
        "order",
        Some(&run.id),
        format!(
            "pending {} ({} {duration_days} days, {price} credits held)",
            run.reference, product.name
        ),
    );
    let response = json!({ "run": run, "wallet": wallet_json(db, &user.id) });
    db.record_idempotency("simulation", key, &user.id, fingerprint, response.clone());
    Ok(response)
}

async fn run_simulation(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<RunSimulationBody>,
) -> ApiResult {
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone();
    maintenance_block(&state, &user)?;
    let key = idempotency_key(&headers)
        .ok_or_else(|| bad("Idempotency-Key header is required for runs"))?;
    let duration_days = body.duration_days.unwrap_or(90);
    // Duration is part of the fingerprint: replaying a key with a
    // different duration is a conflict, never a silent replay.
    let fingerprint =
        crate::db::sha256_hex(format!("simulation:{}:{duration_days}", body.product_id).as_bytes());
    // One SQL transaction: idempotency check, balance debit (held),
    // ledger entry, pending order, notification and idempotency record
    // commit or roll back together. Concurrent duplicates serialize on
    // BEGIN IMMEDIATE, so a second request replays instead of
    // double-spending.
    let response = transact(&state, |db| {
        revalidate_user_session(db, &user, session_id.as_deref())?;
        create_pending_order_db(
            db,
            &user,
            &body.product_id,
            duration_days,
            &key,
            &fingerprint,
        )
    })?;
    state.emit("simulation");
    Ok(Json(response))
}

async fn list_simulations(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    let user = authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    let mut items: Vec<SimulationRun> = db
        .simulations
        .iter()
        .filter(|r| r.user_id == user.id)
        .filter(|r| q.network.as_deref().map(|n| r.network == n).unwrap_or(true))
        .filter(|r| q.status.as_deref().map(|s| r.status == s).unwrap_or(true))
        .filter(|r| q.matches(&format!("{} {} {}", r.reference, r.product_name, r.network)))
        .filter(|r| date_in_range(r.created_at, &q))
        .cloned()
        .collect();
    sort_runs(&mut items, &q);
    Ok(Json(paginate(items, q.page(), q.page_size())))
}

fn date_in_range(at: chrono::DateTime<chrono::Utc>, q: &ListQuery) -> bool {
    let after = q
        .from
        .as_deref()
        .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
        .map(|d| at.date_naive() >= d)
        .unwrap_or(true);
    let before =
        q.to.as_deref()
            .and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
            .map(|d| at.date_naive() <= d)
            .unwrap_or(true);
    after && before
}

fn sort_runs(items: &mut [SimulationRun], q: &ListQuery) {
    match q.sort.as_deref() {
        Some("amount") => items.sort_by(|a, b| {
            a.simulated_usdt_amount
                .partial_cmp(&b.simulated_usdt_amount)
                .unwrap()
        }),
        Some("cost") => items.sort_by_key(|r| r.demo_credits_spent),
        _ => items.sort_by_key(|a| a.created_at),
    }
    if q.dir.as_deref() != Some("asc") {
        items.reverse();
    }
}

async fn testnet_records(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let user = authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    let items: Vec<TestnetRecord> = db
        .testnet_records
        .iter()
        .filter(|r| r.user_id == user.id)
        .cloned()
        .collect();
    Ok(Json(json!({ "items": items })))
}

/* ---------------- wallet ---------------- */

async fn get_wallet(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let user = authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    Ok(Json(json!({ "wallet": wallet_json(&db, &user.id) })))
}

/* ---------------- transfers (v0.1.45, in-app F USDT only) ---------------- */
// Holding transfers move derived network holdings (completed orders
// minus sent plus received — see Db::network_holdings); balance
// transfers move whole USDT (credits) through the ledger. Nothing
// moves on any blockchain; references are internal, never tx hashes.
// Mirrors PHP h_transfer_lookup/h_transfer_send/h_transfers.

fn unprocessable(code: &'static str, msg: impl Into<String>) -> ApiErr {
    err(StatusCode::UNPROCESSABLE_ENTITY, code, msg)
}

/// Receiver by email, case-insensitive.
fn transfer_receiver<'a>(db: &'a Db, email: &str) -> Option<&'a UserRecord> {
    let needle = email.to_lowercase();
    db.users.iter().find(|u| u.email.to_lowercase() == needle)
}

/// Transfer list item relative to `me` (counterparty null when that
/// account was deleted; rows are retained so holdings stay correct).
fn transfer_list_item(db: &Db, t: &TransferRecord, me: &str) -> Value {
    let sent = t.sender_id == me;
    let counterparty_id = if sent { &t.receiver_id } else { &t.sender_id };
    let counterparty = db.users.iter().find(|u| &u.id == counterparty_id);
    json!({
        "id": t.id,
        "reference": t.reference,
        "direction": if sent { "sent" } else { "received" },
        "counterparty_name": counterparty.map(|u| u.full_name.clone()),
        "counterparty_email": counterparty.map(|u| u.email.clone()),
        "amount": t.amount,
        "source": t.source,
        "network": t.network,
        "status": t.status,
        "created_at": t.created_at,
    })
}

#[derive(Deserialize)]
struct TransferLookupBody {
    email: Option<String>,
}

async fn transfer_lookup(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<TransferLookupBody>,
) -> ApiResult {
    let user = authenticate(&state, &headers).await?;
    // Enumeration throttle: per-account and per-IP.
    let ip = client_ip(&state, &headers, &connect);
    if !state.rate_ok(&[
        (&format!("transfer-lookup:{}", user.id), 20),
        (&format!("transfer-lookup-ip:{ip}"), 60),
    ]) {
        return Err(rate_limited());
    }
    let email = body.email.as_deref().unwrap_or("").trim().to_string();
    if email.is_empty() {
        return Err(bad("email is required"));
    }
    if email.eq_ignore_ascii_case(&user.email) {
        return Err(unprocessable(
            "self_transfer",
            "you cannot transfer to yourself",
        ));
    }
    let db = state.store.read_db();
    let receiver = transfer_receiver(&db, &email).ok_or_else(|| {
        err(
            StatusCode::NOT_FOUND,
            "receiver_not_found",
            "no account found for that email",
        )
    })?;
    if receiver.id == user.id {
        return Err(unprocessable(
            "self_transfer",
            "you cannot transfer to yourself",
        ));
    }
    // Display name + canonical email only; status/role/etc never leak.
    Ok(Json(json!({
        "found": true,
        "display_name": receiver.full_name,
        "email": receiver.email,
    })))
}

/// Send core, inside the caller's transaction (BEGIN IMMEDIATE
/// serializes concurrent sends, so the holdings/daily/balance rechecks
/// here cannot race). `cents` is the validated amount in cents.
fn send_transfer_db(
    db: &mut Db,
    sender: &UserRecord,
    receiver_email: &str,
    cents: i64,
    source: &str,
    network: Option<&str>,
    key: &str,
    fingerprint: &str,
) -> Result<Value, ApiErr> {
    match db.idempotent_replay("transfer", key, &sender.id, fingerprint) {
        Ok(Some(replay)) => return Ok(replay),
        Ok(None) => {}
        Err(e) => return Err(err(StatusCode::CONFLICT, "idempotency_conflict", e)),
    }
    let sender = db
        .users
        .iter()
        .find(|u| u.id == sender.id)
        .cloned()
        .unwrap_or_else(|| sender.clone());
    let receiver = transfer_receiver(db, receiver_email)
        .cloned()
        .ok_or_else(|| {
            err(
                StatusCode::NOT_FOUND,
                "receiver_not_found",
                "no account found for that email",
            )
        })?;
    if receiver.id == sender.id {
        return Err(unprocessable(
            "self_transfer",
            "you cannot transfer to yourself",
        ));
    }
    if receiver.status != "active" {
        return Err(unprocessable(
            "receiver_unavailable",
            "that account cannot receive transfers right now",
        ));
    }
    // Daily sent cap: 100,000 across both sources, UTC day.
    let day_start = now().timestamp().div_euclid(86_400) * 86_400;
    let sent_today_cents: i64 = db
        .transfers
        .iter()
        .filter(|t| {
            t.sender_id == sender.id
                && t.status == "completed"
                && t.created_at.timestamp() >= day_start
        })
        .map(|t| (t.amount * 100.0).round() as i64)
        .sum();
    if sent_today_cents + cents > 100_000 * 100 {
        return Err(unprocessable(
            "daily_limit",
            "daily transfer limit of 100,000 USDT (credits) reached",
        ));
    }
    let amount = cents as f64 / 100.0;
    let amount_str = crate::simulator::format_amount(amount);
    if source == "holding" {
        let network = network.unwrap_or_default();
        let available_cents = db
            .network_holdings(&sender.id)
            .iter()
            .find(|h| h.network == network)
            .map(|h| (h.amount * 100.0).round() as i64)
            .unwrap_or(0);
        if cents > available_cents {
            return Err(unprocessable(
                "insufficient_holding",
                format!(
                    "insufficient {} holding: available {} USDT",
                    network.to_uppercase(),
                    crate::simulator::format_amount(available_cents as f64 / 100.0)
                ),
            ));
        }
    } else {
        let balance = db
            .wallets
            .iter()
            .find(|w| w.user_id == sender.id)
            .map(|w| w.demo_credit_balance)
            .unwrap_or(0);
        if cents > balance * 100 {
            return Err(unprocessable(
                "insufficient_balance",
                format!("insufficient balance: available {balance} USDT (credits)"),
            ));
        }
    }
    let transfer = TransferRecord {
        id: new_id(),
        reference: reference("TRF"),
        sender_id: sender.id.clone(),
        receiver_id: receiver.id.clone(),
        amount,
        source: source.to_string(),
        network: network.map(str::to_string),
        status: "completed".into(),
        created_at: now(),
    };
    db.transfers.push(transfer.clone());
    if source == "balance" {
        let whole = cents / 100;
        // Pre-checked above inside this transaction, so the credit
        // delta cannot go negative; map to the contract 422 anyway.
        db.apply_credit_delta(
            &sender.id,
            -whole,
            "transfer_sent",
            &format!(
                "USDT sent to {} (in-app F balance transfer, {})",
                receiver.email, transfer.reference
            ),
            Some(&transfer.id),
            Some(&sender.id),
        )
        .map_err(|_| {
            unprocessable(
                "insufficient_balance",
                "insufficient balance for this transfer",
            )
        })?;
        db.apply_credit_delta(
            &receiver.id,
            whole,
            "transfer_received",
            &format!(
                "USDT received from {} (in-app F balance transfer, {})",
                sender.email, transfer.reference
            ),
            Some(&transfer.id),
            Some(&sender.id),
        )
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, "persistence_error", e))?;
    }
    let label = if source == "holding" {
        format!("{} holding", network.unwrap_or_default().to_uppercase())
    } else {
        "credits balance".to_string()
    };
    db.notify(
        &sender.id,
        "USDT sent",
        &format!(
            "You sent {amount_str} USDT ({label}) to {} ({}) in-app. Reference {}. F in-app transfer only — nothing moved on any blockchain.",
            receiver.full_name, receiver.email, transfer.reference
        ),
        "info",
    );
    db.notify(
        &receiver.id,
        "USDT received",
        &format!(
            "You received {amount_str} USDT ({label}) from {} ({}) in-app. Reference {}. F in-app transfer only — nothing moved on any blockchain.",
            sender.full_name, sender.email, transfer.reference
        ),
        "info",
    );
    db.audit(
        Some(&sender),
        "transfer.send",
        "transfer",
        Some(&transfer.id),
        format!(
            "sent {amount_str} USDT source={source} network={} to {} ref={}",
            network.unwrap_or("-"),
            receiver.email,
            transfer.reference
        ),
    );
    let response = json!({
        "transfer": {
            "id": transfer.id,
            "reference": transfer.reference,
            "sender_id": transfer.sender_id,
            "receiver_id": transfer.receiver_id,
            "receiver_email": receiver.email,
            "receiver_name": receiver.full_name,
            "amount": amount,
            "source": source,
            "network": network,
            "status": "completed",
            "created_at": transfer.created_at,
        },
        "wallet": wallet_json(db, &sender.id),
    });
    db.record_idempotency("transfer", key, &sender.id, fingerprint, response.clone());
    Ok(response)
}

#[derive(Deserialize)]
struct TransferSendBody {
    receiver_email: Option<String>,
    amount: Option<f64>,
    source: Option<String>,
    network: Option<String>,
}

async fn transfer_send(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<TransferSendBody>,
) -> ApiResult {
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone();
    maintenance_block(&state, &user)?;
    let key = idempotency_key(&headers)
        .ok_or_else(|| bad("Idempotency-Key header is required"))?;
    let receiver_email = body
        .receiver_email
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_string();
    if receiver_email.is_empty() {
        return Err(bad("receiver_email is required"));
    }
    let amount = body
        .amount
        .ok_or_else(|| bad("amount must be a number"))?;
    if !amount.is_finite() || amount <= 0.0 {
        return Err(bad("amount must be greater than 0"));
    }
    if amount > 10_000_000.0 {
        return Err(bad("amount is too large"));
    }
    let cents = (amount * 100.0).round() as i64;
    if (amount * 100.0 - cents as f64).abs() > 0.000001 {
        return Err(bad("amount must have at most 2 decimal places"));
    }
    if cents < 100 {
        return Err(bad("amount must be at least 1"));
    }
    let source = body.source.as_deref().unwrap_or("");
    if !matches!(source, "holding" | "balance") {
        return Err(bad("source must be holding or balance"));
    }
    let network: Option<String> = if source == "holding" {
        let raw = body.network.as_deref().unwrap_or("").trim().to_lowercase();
        if raw.is_empty() {
            return Err(bad("network is required for holding transfers"));
        }
        let valid = raw.len() <= 10
            && raw.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
            && raw
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !valid {
            return Err(bad("network is invalid"));
        }
        Some(raw)
    } else {
        // Balance is whole USDT (credits); a sent network is ignored.
        if cents % 100 != 0 {
            return Err(bad("balance transfers must be a whole number"));
        }
        None
    };
    if !state.rate_ok(&[(&format!("transfer-send:{}", user.id), 30)]) {
        return Err(rate_limited());
    }
    let fingerprint = crate::db::sha256_hex(
        format!(
            "transfer:{}:{cents}:{source}:{}",
            receiver_email.to_lowercase(),
            network.as_deref().unwrap_or("")
        )
        .as_bytes(),
    );
    let response = transact(&state, |db| {
        revalidate_user_session(db, &user, session_id.as_deref())?;
        send_transfer_db(
            db,
            &user,
            &receiver_email,
            cents,
            source,
            network.as_deref(),
            &key,
            &fingerprint,
        )
    })?;
    state.emit("transfer");
    Ok(Json(response))
}

async fn list_transfers(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    let user = authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    let mut items: Vec<&TransferRecord> = db
        .transfers
        .iter()
        .filter(|t| t.sender_id == user.id || t.receiver_id == user.id)
        .collect();
    items.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    let items: Vec<Value> = items
        .into_iter()
        .map(|t| transfer_list_item(&db, t, &user.id))
        .collect();
    Ok(Json(paginate(items, q.page(), q.page_size())))
}

async fn list_ledger(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    let user = authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    let mut items: Vec<LedgerEntry> = db
        .ledger
        .iter()
        .filter(|e| e.user_id == user.id)
        .filter(|e| {
            q.status
                .as_deref()
                .map(|s| e.entry_type == s)
                .unwrap_or(true)
        })
        .filter(|e| q.matches(&format!("{} {}", e.entry_type, e.reason)))
        .cloned()
        .collect();
    items.sort_by_key(|x| std::cmp::Reverse(x.created_at));
    if q.dir.as_deref() == Some("asc") {
        items.reverse();
    }
    Ok(Json(paginate(items, q.page(), q.page_size())))
}

async fn list_credit_requests(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    let user = authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    let mut items: Vec<CreditRequest> = db
        .credit_requests
        .iter()
        .filter(|r| r.user_id == user.id)
        .filter(|r| q.status.as_deref().map(|s| r.status == s).unwrap_or(true))
        .cloned()
        .collect();
    items.sort_by_key(|x| std::cmp::Reverse(x.created_at));
    Ok(Json(paginate(items, q.page(), q.page_size())))
}

/// Validate a user-supplied payment tx hash for the configured network and
/// normalize it (lowercase; 0x-prefixed on ERC20/BEP20). Format only —
/// on-chain existence/value is verified by the admin before approving.
fn normalize_tx_hash(network: &str, tx_hash: &str) -> Result<String, ApiErr> {
    let tx_hash = tx_hash.trim();
    if tx_hash.is_empty() {
        return Err(bad("tx_hash is required"));
    }
    let is_hex64 = |v: &str| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit());
    if network == "TRC20" {
        if !is_hex64(tx_hash) {
            return Err(bad(
                "tx_hash must be a 64-character hex TRON transaction hash",
            ));
        }
        return Ok(tx_hash.to_ascii_lowercase());
    }
    let hex = tx_hash
        .strip_prefix("0x")
        .or_else(|| tx_hash.strip_prefix("0X"))
        .unwrap_or(tx_hash);
    if !is_hex64(hex) {
        return Err(bad(format!(
            "tx_hash must be a 0x-prefixed 64-character hex {network} transaction hash"
        )));
    }
    Ok(format!("0x{}", hex.to_ascii_lowercase()))
}

/// Decode the required base64 screenshot. `screenshot_mime` from the body
/// is accepted for contract compatibility but never trusted.
fn decode_screenshot_base64(raw: Option<&str>) -> Result<Vec<u8>, ApiErr> {
    use base64::Engine;
    let raw = raw
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| bad("payment screenshot is required"))?;
    let raw = match raw.split_once(";base64,") {
        Some((prefix, rest)) if prefix.starts_with("data:image/") => rest,
        _ => raw,
    };
    let compact: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() > (crate::uploads::SCREENSHOT_MAX_BYTES.div_ceil(3)) * 4 + 4 {
        return Err(err(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            "screenshot must be at most 5 MB",
        ));
    }
    base64::engine::general_purpose::STANDARD
        .decode(&compact)
        .map_err(|_| bad("screenshot_base64 is not valid base64"))
}

#[derive(Deserialize)]
struct CreditRequestBody {
    amount: i64,
    reason: Option<String>,
    tx_hash: Option<String>,
    screenshot_base64: Option<String>,
    #[allow(dead_code)] // accepted, never trusted; mime is detected
    screenshot_mime: Option<String>,
}

/// Credit purchase request: 1 USDT = 1 credit, so usdt_amount = amount.
/// JSON {amount, reason, tx_hash, screenshot_base64, screenshot_mime};
/// tx_hash + screenshot required. The wallet/network snapshot comes from
/// settings at submission. Credits are granted solely by admin approval.
async fn create_credit_request(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<CreditRequestBody>,
) -> ApiResult {
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone();
    maintenance_block(&state, &user)?;
    let key = idempotency_key(&headers).ok_or_else(|| bad("Idempotency-Key header is required"))?;
    if body.amount <= 0 || body.amount > 100_000 {
        return Err(bad("amount must be between 1 and 100,000 credits"));
    }
    let reason = body.reason.as_deref().unwrap_or("").trim().to_string();
    if reason.len() > 500 {
        return Err(bad("reason is too long"));
    }
    let reason = if reason.is_empty() {
        format!(
            "Credit purchase: {} USDT for {} credits",
            body.amount, body.amount
        )
    } else {
        reason
    };
    let screenshot_bytes = decode_screenshot_base64(body.screenshot_base64.as_deref())?;
    let screenshot_mime =
        crate::uploads::validate_screenshot(&screenshot_bytes).map_err(|msg| {
            if msg.contains("at most 5 MB") {
                err(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large", msg)
            } else {
                bad(msg)
            }
        })?;
    let (wallet_shown, payment_network) = {
        let db = state.store.read_db();
        let settings = db.settings.as_ref();
        (
            settings
                .map(|s| s.payment_wallet_address.trim().to_string())
                .unwrap_or_default(),
            settings
                .map(|s| s.payment_wallet_network.trim().to_ascii_uppercase())
                .unwrap_or_default(),
        )
    };
    if wallet_shown.is_empty() || payment_network.is_empty() {
        return Err(err(
            StatusCode::CONFLICT,
            "payment_wallet_not_configured",
            "credit purchases are not available yet; the payment wallet is not configured",
        ));
    }
    let tx_hash = normalize_tx_hash(&payment_network, body.tx_hash.as_deref().unwrap_or(""))?;
    if !state.rate_ok(&[(&format!("credit-request:{}", user.id), 10)]) {
        return Err(rate_limited());
    }
    let fingerprint = crate::db::sha256_hex(
        format!(
            "credit_request:{}:{}:{}:{}",
            body.amount,
            reason,
            tx_hash,
            crate::db::sha256_hex(&screenshot_bytes)
        )
        .as_bytes(),
    );
    // Store the screenshot before the transaction; delete it again on
    // replay / duplicate / any failure so no orphan evidence remains.
    let screenshot_file =
        crate::uploads::store_screenshot(&state.upload_dir, &screenshot_bytes, screenshot_mime)
            .map_err(|detail| {
                tracing::error!("screenshot store failed: {detail}");
                err(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "screenshot_storage_failed",
                    "screenshot could not be stored on the server; contact the administrator",
                )
            })?;
    let request_id = new_id();
    let result = transact(&state, |db| {
        revalidate_user_session(db, &user, session_id.as_deref())?;
        match db.idempotent_replay("credit_request", &key, &user.id, &fingerprint) {
            Ok(Some(replay)) => return Ok(replay),
            Ok(None) => {}
            Err(e) => return Err(err(StatusCode::CONFLICT, "idempotency_conflict", e)),
        }
        if let Some(settings) = &db.settings {
            if !settings.feature_flags.credit_requests_enabled && !user.role.is_admin() {
                return Err(forbidden("credit requests are currently disabled"));
            }
            // Snapshot must be the wallet the user was shown.
            if settings.payment_wallet_address.trim() != wallet_shown
                || settings.payment_wallet_network.trim().to_ascii_uppercase() != payment_network
            {
                return Err(err(
                    StatusCode::CONFLICT,
                    "payment_wallet_changed",
                    "the payment wallet changed; refresh and verify the address before submitting",
                ));
            }
        }
        if db.credit_requests.iter().any(|r| {
            r.tx_hash
                .as_deref()
                .map(|h| h.eq_ignore_ascii_case(&tx_hash))
                .unwrap_or(false)
        }) {
            return Err(err(
                StatusCode::CONFLICT,
                "duplicate_tx_hash",
                "this transaction hash was already submitted for a credit request",
            ));
        }
        let request = CreditRequest {
            id: request_id.clone(),
            user_id: user.id.clone(),
            amount: body.amount,
            usdt_amount: Some(body.amount as f64),
            tx_hash: Some(tx_hash.clone()),
            wallet_address_shown: Some(wallet_shown.clone()),
            payment_network: Some(payment_network.clone()),
            screenshot_file: Some(screenshot_file.clone()),
            screenshot_mime: Some(screenshot_mime.to_string()),
            reason: reason.clone(),
            status: "pending".into(),
            reviewed_by: None,
            review_note: None,
            created_at: now(),
            reviewed_at: None,
        };
        db.credit_requests.push(request.clone());
        let response = json!({ "request": request });
        db.record_idempotency(
            "credit_request",
            &key,
            &user.id,
            &fingerprint,
            response.clone(),
        );
        Ok(response)
    });
    let response = match result {
        Ok(response) => {
            // Idempotent replay returns the original request; the copy
            // stored above is not referenced by any row.
            if response["request"]["id"].as_str() != Some(request_id.as_str()) {
                crate::uploads::delete_screenshot(&state.upload_dir, Some(&screenshot_file));
            }
            response
        }
        Err(e) => {
            crate::uploads::delete_screenshot(&state.upload_dir, Some(&screenshot_file));
            return Err(e);
        }
    };
    state.emit("credit_request");
    Ok(Json(response))
}

/* ---------------- notifications ---------------- */

async fn list_notifications(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    let user = authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    let mut items: Vec<NotificationItem> = db
        .notifications
        .iter()
        .filter(|n| n.user_id == user.id)
        .filter(|n| q.matches(&format!("{} {}", n.title, n.body)))
        .cloned()
        .collect();
    items.sort_by_key(|x| std::cmp::Reverse(x.created_at));
    Ok(Json(paginate(items, q.page(), q.page_size())))
}

async fn mark_notification_read(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult {
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone();
    transact(&state, |db| {
        revalidate_user_session(db, &user, session_id.as_deref())?;
        let item = db
            .notifications
            .iter_mut()
            .find(|n| n.id == id && n.user_id == user.id)
            .ok_or_else(|| not_found("notification"))?;
        item.read = true;
        Ok(())
    })?;
    Ok(Json(json!({ "ok": true })))
}

async fn mark_all_notifications_read(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult {
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone();
    transact(&state, |db| {
        revalidate_user_session(db, &user, session_id.as_deref())?;
        for item in db.notifications.iter_mut().filter(|n| n.user_id == user.id) {
            item.read = true;
        }
        Ok::<(), ApiErr>(())
    })?;
    Ok(Json(json!({ "ok": true })))
}

/* ---------------- payments ---------------- */

async fn list_plans(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    Ok(Json(json!({ "items": sorted_plans(&db, true) })))
}

async fn list_invoices(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    let user = authenticate(&state, &headers).await?;
    let items = transact(&state, |db| {
        expire_invoices(db);
        let mut items: Vec<PaymentInvoice> = db
            .invoices
            .iter()
            .filter(|i| i.user_id == user.id)
            .filter(|i| q.status.as_deref().map(|s| i.status == s).unwrap_or(true))
            .filter(|i| q.matches(&format!("{} {}", i.reference, i.plan_name)))
            .cloned()
            .collect();
        items.sort_by_key(|x| std::cmp::Reverse(x.created_at));
        Ok::<_, ApiErr>(items)
    })?;
    Ok(Json(paginate(items, q.page(), q.page_size())))
}

fn expire_invoices(db: &mut crate::store::Db) {
    for invoice in db.invoices.iter_mut() {
        if invoice.status == "awaiting_payment" && invoice.expires_at < now() {
            invoice.status = "expired".into();
        }
    }
}

#[derive(Deserialize)]
struct CreateInvoiceBody {
    plan_id: String,
    network: String,
}

async fn create_invoice(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<CreateInvoiceBody>,
) -> ApiResult {
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone();
    maintenance_block(&state, &user)?;
    let key = idempotency_key(&headers).ok_or_else(|| bad("Idempotency-Key header is required"))?;
    if !["trc20", "erc20", "bep20"].contains(&body.network.as_str()) {
        return Err(bad("network must be trc20, erc20 or bep20"));
    }
    let fingerprint =
        crate::db::sha256_hex(format!("invoice:{}:{}", body.plan_id, body.network).as_bytes());
    let response = transact(&state, |db| {
        revalidate_user_session(db, &user, session_id.as_deref())?;
        match db.idempotent_replay("invoice", &key, &user.id, &fingerprint) {
            Ok(Some(replay)) => return Ok(replay),
            Ok(None) => {}
            Err(e) => return Err(err(StatusCode::CONFLICT, "idempotency_conflict", e)),
        }
        if let Some(settings) = &db.settings {
            if !settings.feature_flags.crypto_payments_enabled && !user.role.is_admin() {
                return Err(forbidden("crypto payments are currently disabled"));
            }
        }
        let plan = db
            .plans
            .iter()
            .find(|p| p.id == body.plan_id && p.active)
            .cloned()
            .ok_or_else(|| not_found("active plan"))?;
        let reference = reference("INV");
        let (provider_invoice_id, payment_address) = state
            .provider
            .create_invoice(
                &reference,
                &plan.price_amount,
                &plan.price_currency,
                &body.network,
            )
            .map_err(|e| err(StatusCode::BAD_GATEWAY, "provider_error", e))?;
        let invoice = PaymentInvoice {
            id: new_id(),
            reference,
            user_id: user.id.clone(),
            plan_id: plan.id.clone(),
            plan_name: plan.name.clone(),
            network: body.network.clone(),
            currency: plan.price_currency.clone(),
            amount: plan.price_amount.clone(),
            status: "awaiting_payment".into(),
            provider: state.provider.name().to_string(),
            provider_is_test_double: state.provider.is_test_double(),
            payment_address,
            provider_invoice_id,
            verification: "unverified".into(),
            created_at: now(),
            expires_at: now() + Duration::minutes(30),
            paid_at: None,
        };
        db.invoices.push(invoice.clone());
        db.audit(
            Some(&user),
            "payment.invoice_created",
            "payment_invoice",
            Some(&invoice.id),
            format!(
                "{} {} via {} (test_double={})",
                invoice.amount, invoice.currency, invoice.provider, invoice.provider_is_test_double
            ),
        );
        let response = json!({ "invoice": invoice });
        db.record_idempotency("invoice", &key, &user.id, &fingerprint, response.clone());
        Ok(response)
    })?;
    Ok(Json(response))
}

#[derive(Deserialize)]
struct WebhookBody {
    reference: String,
    status: String,
    amount: String,
    currency: String,
}

/// Provider webhook. Entitlement changes happen ONLY here, after HMAC
/// signature verification + reference/amount/currency match, idempotently.
async fn payment_webhook(
    State(state): State<Arc<AppState>>,
    Path(provider): Path<String>,
    headers: HeaderMap,
    body: axum::body::Bytes,
) -> ApiResult {
    if provider != state.provider.name() {
        return Err(not_found("payment provider"));
    }
    let signature = headers
        .get("x-tetherlab-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    // Fail closed when no secret is configured: never a known fallback.
    let Some(secret) = state.webhook_secret.as_deref() else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "payments_not_configured",
            "payment webhook verification is not configured",
        ));
    };
    if signature.is_empty() || !state.provider.verify_webhook(secret, &body, signature) {
        return Err(unauthorized("webhook signature verification failed"));
    }
    let payload: WebhookBody =
        serde_json::from_slice(&body).map_err(|_| bad("malformed webhook payload"))?;
    process_verified_payment(&state, &payload)
}

enum PaymentOutcome {
    Ok(Value),
    Mismatch,
    Closed(String),
    Conflict(String),
}

fn plan_duration_days(db: &Db, invoice: &PaymentInvoice) -> i64 {
    db.plans
        .iter()
        .find(|p| p.id == invoice.plan_id)
        .map(|p| p.duration_days)
        .unwrap_or(30)
}

/// Revoke the entitlement one paid invoice granted: subtract that plan's
/// duration from the user's expiry. If nothing (or only a past instant)
/// remains, the user drops to free with no expiry. Notifies the user.
/// Caller sets the invoice status and writes the audit entry.
fn revoke_entitlement(db: &mut Db, invoice: &PaymentInvoice) {
    let days = plan_duration_days(db, invoice);
    let mut remaining: Option<chrono::DateTime<chrono::Utc>> = None;
    if let Some(user) = db.users.iter_mut().find(|u| u.id == invoice.user_id) {
        let reduced = user
            .subscription_expires_at
            .map(|expiry| expiry - Duration::days(days));
        match reduced {
            Some(expiry) if expiry > now() => {
                user.subscription_expires_at = Some(expiry);
                remaining = Some(expiry);
            }
            _ => {
                user.subscription_tier = "free".into();
                user.subscription_expires_at = None;
            }
        }
    }
    let body = match remaining {
        Some(expiry) => format!(
            "Payment for {} was refunded. Pro access revoked for that purchase; your remaining Pro access runs until {}.",
            invoice.plan_name,
            expiry.format("%Y-%m-%d")
        ),
        None => format!(
            "Payment for {} was refunded. Pro access revoked; your account is back on the free tier.",
            invoice.plan_name
        ),
    };
    db.notify(&invoice.user_id, "Payment refunded", &body, "warning");
}

/// Transition a verified_paid invoice to refunded and revoke its
/// entitlement. Callers validate the current status first.
fn refund_paid_invoice(db: &mut Db, idx: usize) -> PaymentInvoice {
    db.invoices[idx].status = "refunded".into();
    let invoice = db.invoices[idx].clone();
    revoke_entitlement(db, &invoice);
    invoice
}

fn invoice_state_conflict(action: &str, status: &str) -> ApiErr {
    err(
        StatusCode::CONFLICT,
        "invoice_state_conflict",
        format!("cannot {action} an invoice in status {status}"),
    )
}

/// Admin review state machine: reject only from awaiting_payment,
/// mark_refunded only from verified_paid (revoking entitlement).
/// Anything else (double-refund, reject-after-refund, refund-unpaid, ...)
/// is a 409 and changes nothing.
fn apply_admin_invoice_review(
    db: &mut Db,
    idx: usize,
    action: &str,
) -> Result<PaymentInvoice, ApiErr> {
    expire_invoices(db);
    let status = db.invoices[idx].status.clone();
    match action {
        "reject" => {
            if status != "awaiting_payment" {
                return Err(invoice_state_conflict("reject", &status));
            }
            db.invoices[idx].status = "rejected".into();
            Ok(db.invoices[idx].clone())
        }
        "mark_refunded" => {
            if status != "verified_paid" {
                return Err(invoice_state_conflict("mark refunded", &status));
            }
            Ok(refund_paid_invoice(db, idx))
        }
        _ => Err(bad("unknown review action")),
    }
}

fn process_verified_payment(state: &AppState, payload: &WebhookBody) -> ApiResult {
    // One SQL transaction: event uniqueness, invoice state, entitlement,
    // notification and audit commit or roll back together. Concurrent
    // duplicate webhooks serialize; the second replays as already
    // processed and cannot grant a second entitlement.
    let provider_name = state.provider.name().to_string();
    let outcome = transact(state, |db| {
        process_verified_payment_db(db, &provider_name, payload)
    })?;
    match outcome {
        PaymentOutcome::Ok(value) => {
            state.emit("payment");
            Ok(Json(value))
        }
        PaymentOutcome::Mismatch => Err(bad("webhook amount/currency does not match invoice")),
        PaymentOutcome::Closed(status) => Err(err(
            StatusCode::CONFLICT,
            "invoice_closed",
            format!("invoice is {status}; payment requires manual refund handling"),
        )),
        PaymentOutcome::Conflict(message) => {
            Err(err(StatusCode::CONFLICT, "invoice_state_conflict", message))
        }
    }
}

fn process_verified_payment_db(
    db: &mut Db,
    provider_name: &str,
    payload: &WebhookBody,
) -> Result<PaymentOutcome, ApiErr> {
    expire_invoices(db);
    let idx = db
        .invoices
        .iter()
        .position(|i| i.reference == payload.reference)
        .ok_or_else(|| not_found("invoice"))?;
    let invoice = db.invoices[idx].clone();
    // A paid webhook on a closed invoice is a 409 before anything else:
    // it must never grant Pro, whatever amount it claims.
    if payload.status == "paid"
        && matches!(invoice.status.as_str(), "refunded" | "rejected" | "expired")
    {
        return Ok(PaymentOutcome::Closed(invoice.status.clone()));
    }
    // Amount/currency match is checked before the already-processed
    // short-circuit, so a replay with a wrong amount is a 400 mismatch,
    // not a silent success.
    if invoice.amount != payload.amount || invoice.currency != payload.currency {
        db.audit(
            None,
            "payment.webhook_mismatch",
            "payment_invoice",
            Some(&invoice.id),
            format!(
                "amount/currency mismatch: invoice {} {}, webhook {} {}",
                invoice.amount, invoice.currency, payload.amount, payload.currency
            ),
        );
        return Ok(PaymentOutcome::Mismatch);
    }
    if payload.status == "refunded" {
        if invoice.status == "refunded" {
            return Ok(PaymentOutcome::Ok(
                json!({ "ok": true, "already_processed": true }),
            ));
        }
        if invoice.status != "verified_paid" {
            return Ok(PaymentOutcome::Conflict(format!(
                "invoice is {}; a refund applies only to a verified paid invoice",
                invoice.status
            )));
        }
        let fingerprint = crate::db::sha256_hex(
            format!(
                "{}:{}:{}:{}:{}",
                provider_name, payload.reference, payload.status, payload.amount, payload.currency
            )
            .as_bytes(),
        );
        if db
            .payment_events
            .iter()
            .any(|event| event.event_fingerprint == fingerprint)
        {
            return Ok(PaymentOutcome::Ok(
                json!({ "ok": true, "already_processed": true }),
            ));
        }
        db.payment_events.push(PaymentEventRecord {
            id: new_id(),
            provider: provider_name.to_string(),
            invoice_id: invoice.id.clone(),
            invoice_reference: invoice.reference.clone(),
            event_fingerprint: fingerprint,
            status: payload.status.clone(),
            amount: payload.amount.clone(),
            currency: payload.currency.clone(),
            verification: "webhook_verified".into(),
            created_at: now(),
        });
        refund_paid_invoice(db, idx);
        db.audit(
            None,
            "payment.refunded",
            "payment_invoice",
            Some(&invoice.id),
            format!(
                "webhook-verified refund {} {} (provider {}, test_double={}); entitlement revoked",
                invoice.amount, invoice.currency, invoice.provider, invoice.provider_is_test_double
            ),
        );
        return Ok(PaymentOutcome::Ok(json!({ "ok": true, "refunded": true })));
    }
    if payload.status != "paid" {
        return Ok(PaymentOutcome::Ok(
            json!({ "ok": true, "ignored_status": payload.status }),
        ));
    }
    if invoice.status == "verified_paid" {
        return Ok(PaymentOutcome::Ok(
            json!({ "ok": true, "already_processed": true }),
        ));
    }
    let fingerprint = crate::db::sha256_hex(
        format!(
            "{}:{}:{}:{}:{}",
            provider_name, payload.reference, payload.status, payload.amount, payload.currency
        )
        .as_bytes(),
    );
    if db
        .payment_events
        .iter()
        .any(|event| event.event_fingerprint == fingerprint)
    {
        return Ok(PaymentOutcome::Ok(
            json!({ "ok": true, "already_processed": true }),
        ));
    }
    db.payment_events.push(PaymentEventRecord {
        id: new_id(),
        provider: provider_name.to_string(),
        invoice_id: invoice.id.clone(),
        invoice_reference: invoice.reference.clone(),
        event_fingerprint: fingerprint,
        status: payload.status.clone(),
        amount: payload.amount.clone(),
        currency: payload.currency.clone(),
        verification: "webhook_verified".into(),
        created_at: now(),
    });
    db.invoices[idx].status = "verified_paid".into();
    db.invoices[idx].verification = "webhook_verified".into();
    db.invoices[idx].paid_at = Some(now());
    let plan_days = plan_duration_days(db, &invoice);
    let user_id = invoice.user_id.clone();
    if let Some(user) = db.users.iter_mut().find(|u| u.id == user_id) {
        user.subscription_tier = "pro".into();
        let base = user
            .subscription_expires_at
            .filter(|e| *e > now())
            .unwrap_or_else(now);
        user.subscription_expires_at = Some(base + Duration::days(plan_days));
    }
    db.notify(&user_id, "Subscription activated",
        &format!("Payment for {} was independently verified; Pro access is active. This bought software access only — no tokens or credits.",
            invoice.plan_name),
        "success");
    db.audit(
        None,
        "payment.verified_paid",
        "payment_invoice",
        Some(&invoice.id),
        format!(
            "webhook-verified payment {} {} (provider {}, test_double={})",
            invoice.amount, invoice.currency, invoice.provider, invoice.provider_is_test_double
        ),
    );
    Ok(PaymentOutcome::Ok(json!({ "ok": true })))
}

/// Local test double only: fires a correctly-signed test webhook through the
/// exact verification path above. Compiled only into debug/`dev-tools`
/// builds and disabled unless the provider is the test double, the
/// environment is explicitly development/test, ALLOW_TEST_PAYMENTS=1, and a
/// webhook secret is explicitly configured. Never a real payment.
#[cfg(any(debug_assertions, feature = "dev-tools"))]
async fn simulate_verified_webhook(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult {
    let user = authenticate(&state, &headers).await?;
    if !state.provider.is_test_double() || !state.allow_test_payments {
        return Err(forbidden(
            "test payment is disabled (requires local test-double provider and ALLOW_TEST_PAYMENTS=1)"));
    }
    let invoice = {
        let db = state.store.read_db();
        db.invoices
            .iter()
            .find(|i| i.id == id && i.user_id == user.id)
            .cloned()
            .ok_or_else(|| not_found("invoice"))?
    };
    let payload = WebhookBody {
        reference: invoice.reference.clone(),
        status: "paid".into(),
        amount: invoice.amount.clone(),
        currency: invoice.currency.clone(),
    };
    let raw = serde_json::to_vec(&json!({
        "reference": payload.reference, "status": payload.status,
        "amount": payload.amount, "currency": payload.currency,
    }))
    .unwrap();
    let Some(secret) = state.webhook_secret.as_deref() else {
        return Err(forbidden(
            "test payment requires an explicitly configured webhook secret",
        ));
    };
    let signature = crate::payments::sign_hmac_sha256(secret, &raw);
    if !state.provider.verify_webhook(secret, &raw, &signature) {
        return Err(err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "signature_error",
            "test webhook signing failed",
        ));
    }
    // Propagate 409s (closed invoice) instead of reporting success.
    let _processed = process_verified_payment(&state, &payload)?;
    let db = state.store.read_db();
    let updated = db.invoices.iter().find(|i| i.id == id).cloned().unwrap();
    Ok(Json(json!({ "invoice": updated, "test_event": true })))
}

/* ---------------- admin ---------------- */
// RBAC matrix (Phase 6C):
// - admin + super_admin: stats, products CRUD/reorder, announcements,
//   users list/simulations, credit-request list/review (not own),
//   order review complete/reject (not own; reject refunds credits),
//   payments list/review-reject (not own), audit logs,
//   networks/plans/settings GET.
// - super_admin only: settings/networks/plans PATCH, credit adjust
//   (never own), payment mark_refunded, admin password reset, and user
//   role/status changes touching admin/super_admin accounts. Plain
//   admins may only suspend/reactivate ordinary users and can never
//   change roles. Nobody can demote/suspend themselves; the last
//   super_admin is protected.
// Every PATCH validates a candidate copy before any mutation and commits
// through transact_persist, so invalid input changes nothing.

async fn admin_stats(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    require_admin(&state, &headers).await?;
    let db = state.store.read_db();
    Ok(Json(json!({
        "total_users": db.users.len(),
        "active_users": db.users.iter().filter(|u| u.status == "active").count(),
        "suspended_users": db.users.iter().filter(|u| u.status == "suspended").count(),
        "total_simulation_runs": db.simulations.len(),
        "total_invoices": db.invoices.len(),
        "pending_payment_reviews": db.invoices.iter().filter(|i| i.status == "confirming").count(),
        "pending_credit_requests": db.credit_requests.iter().filter(|r| r.status == "pending").count(),
        "product_count": db.products.len(),
        "active_product_count": db.products.iter().filter(|p| p.active).count(),
        "system_health": if db.settings.as_ref().map(|s| s.maintenance_mode).unwrap_or(false) { "maintenance" } else { "ok" },
        "auth_mode": state.auth.mode,
        "store_backend": state.store.backend_name,
        "database_ready": state.store.database.migration_status().is_ok(),
        "payment_provider": state.provider.name(),
        "payment_provider_is_test_double": state.provider.is_test_double(),
    })))
}

async fn admin_list_products(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    require_admin(&state, &headers).await?;
    let db = state.store.read_db();
    let mut items: Vec<Product> = db
        .products
        .iter()
        .filter(|p| q.network.as_deref().map(|n| p.network == n).unwrap_or(true))
        .filter(|p| q.matches(&format!("{} {} {}", p.name, p.network, p.description)))
        .cloned()
        .collect();
    sort_products(&mut items, &q);
    Ok(Json(paginate(items, q.page(), q.page_size())))
}

#[derive(Deserialize, Default)]
struct ProductBody {
    name: Option<String>,
    network: Option<String>,
    simulated_usdt_amount: Option<f64>,
    /// Legacy alias: sets the 90-day price when `price_90_credits`
    /// is absent; always re-synced to the effective 90-day price.
    demo_credit_cost: Option<i64>,
    price_90_credits: Option<i64>,
    price_180_credits: Option<i64>,
    description: Option<String>,
    icon: Option<String>,
    active: Option<bool>,
    sort_order: Option<i64>,
}

/// Create candidate from an admin body. Price resolution: price_90 =
/// price_90_credits, else legacy demo_credit_cost, else 60; price_180 =
/// price_180_credits, else price_90. An explicit 0 falls back per
/// Product::normalize_prices (price_90 0 -> demo_credit_cost,
/// price_180 0 -> price_90).
fn product_from_body(body: &ProductBody, sort_order: i64) -> Product {
    let demo_credit_cost = body.demo_credit_cost.unwrap_or(60);
    let price_90_credits = body.price_90_credits.unwrap_or(demo_credit_cost);
    let price_180_credits = body.price_180_credits.unwrap_or(price_90_credits);
    let mut candidate = Product {
        id: new_id(),
        name: body
            .name
            .clone()
            .map(|s| s.trim().to_string())
            .unwrap_or_default(),
        network: body.network.clone().unwrap_or_else(|| "trc20".into()),
        simulated_usdt_amount: body.simulated_usdt_amount.unwrap_or(1000.0),
        demo_credit_cost,
        price_90_credits,
        price_180_credits,
        description: body.description.clone().unwrap_or_default(),
        icon: body.icon.clone().unwrap_or_else(|| "zap".into()),
        active: body.active.unwrap_or(true),
        sort_order,
        created_at: now(),
        updated_at: now(),
    };
    candidate.normalize_prices();
    candidate
}

/// Apply an admin update body to an existing product. Absent fields
/// keep their existing values; legacy demo_credit_cost sets price_90
/// only when price_90_credits is absent. Prices normalize afterwards
/// (explicit 0 = fallback, demo_credit_cost re-syncs to price_90).
fn apply_product_update(candidate: &mut Product, body: &ProductBody) {
    if let Some(name) = &body.name {
        candidate.name = name.trim().to_string();
    }
    if let Some(network) = &body.network {
        candidate.network = network.clone();
    }
    if let Some(amount) = body.simulated_usdt_amount {
        candidate.simulated_usdt_amount = amount;
    }
    if let Some(cost) = body.demo_credit_cost {
        if body.price_90_credits.is_none() {
            candidate.price_90_credits = cost;
        }
        candidate.demo_credit_cost = cost;
    }
    if let Some(price) = body.price_90_credits {
        candidate.price_90_credits = price;
    }
    if let Some(price) = body.price_180_credits {
        candidate.price_180_credits = price;
    }
    if let Some(description) = &body.description {
        candidate.description = description.clone();
    }
    if let Some(icon) = &body.icon {
        candidate.icon = icon.clone();
    }
    if let Some(active) = body.active {
        candidate.active = active;
    }
    if let Some(sort_order) = body.sort_order {
        candidate.sort_order = sort_order;
    }
    candidate.normalize_prices();
}

fn validate_product(candidate: &Product) -> Result<(), ApiErr> {
    if candidate.name.trim().len() < 3 || candidate.name.len() > 120 {
        return Err(bad("product name must be 3-120 characters"));
    }
    if !["trc20", "erc20", "bep20"].contains(&candidate.network.as_str()) {
        return Err(bad("network must be trc20, erc20 or bep20"));
    }
    if !candidate.simulated_usdt_amount.is_finite()
        || candidate.simulated_usdt_amount <= 0.0
        || candidate.simulated_usdt_amount > 1_000_000_000.0
    {
        return Err(bad(
            "amount must be finite, greater than 0 and at most 1,000,000,000",
        ));
    }
    // Both effective duration prices (and the legacy alias, which
    // admin writes keep synced to price_90) must be in range. A stored
    // 0 is the fallback sentinel and validates via its effective value.
    if !(1..=1_000_000).contains(&candidate.demo_credit_cost)
        || !(1..=1_000_000).contains(&candidate.effective_price_90())
        || !(1..=1_000_000).contains(&candidate.effective_price_180())
    {
        return Err(bad("credit cost must be between 1 and 1,000,000"));
    }
    if candidate.description.len() > 2000 {
        return Err(bad("description is too long"));
    }
    if candidate.icon.is_empty() || candidate.icon.len() > 64 {
        return Err(bad("icon must be 1-64 characters"));
    }
    if !(-100_000..=100_000).contains(&candidate.sort_order) {
        return Err(bad("sort_order out of range"));
    }
    Ok(())
}

async fn admin_create_product(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ProductBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let product = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        let sort_order = body
            .sort_order
            .unwrap_or_else(|| db.products.iter().map(|p| p.sort_order).max().unwrap_or(0) + 1);
        let candidate = product_from_body(&body, sort_order);
        validate_product(&candidate)?;
        db.products.push(candidate.clone());
        db.audit(
            Some(&admin),
            "admin.product_create",
            "product",
            Some(&candidate.id),
            format!(
                "{} price_90_credits={} price_180_credits={}",
                candidate.name, candidate.price_90_credits, candidate.price_180_credits
            ),
        );
        Ok(candidate)
    })?;
    state.emit("catalogue");
    Ok(Json(json!({ "product": product })))
}

async fn admin_update_product(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<ProductBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let updated = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        let idx = db
            .products
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| not_found("product"))?;
        let mut candidate = db.products[idx].clone();
        apply_product_update(&mut candidate, &body);
        validate_product(&candidate)?;
        candidate.updated_at = now();
        db.products[idx] = candidate.clone();
        db.audit(
            Some(&admin),
            "admin.product_update",
            "product",
            Some(&id),
            format!(
                "{} active={} cost={} price_90_credits={} price_180_credits={}",
                candidate.name,
                candidate.active,
                candidate.demo_credit_cost,
                candidate.price_90_credits,
                candidate.price_180_credits
            ),
        );
        Ok(candidate)
    })?;
    state.emit("catalogue");
    Ok(Json(json!({ "product": updated })))
}

async fn admin_delete_product(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        let before = db.products.len();
        db.products.retain(|p| p.id != id);
        if db.products.len() == before {
            return Err(not_found("product"));
        }
        db.audit(
            Some(&admin),
            "admin.product_delete",
            "product",
            Some(&id),
            "product removed from catalogue",
        );
        Ok(())
    })?;
    state.emit("catalogue");
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ReorderBody {
    ids: Vec<String>,
}

/// Reorder only when every id is known: an unknown id is a 400 and no
/// product's sort_order changes (no partial reorder).
fn reorder_products_db(db: &mut Db, ids: &[String]) -> Result<(), ApiErr> {
    for id in ids {
        if !db.products.iter().any(|p| &p.id == id) {
            return Err(bad(format!("unknown product id: {id}")));
        }
    }
    for (index, id) in ids.iter().enumerate() {
        if let Some(product) = db.products.iter_mut().find(|p| &p.id == id) {
            product.sort_order = (index + 1) as i64;
            product.updated_at = now();
        }
    }
    Ok(())
}

async fn admin_reorder_products(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ReorderBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    if body.ids.len() > 1000 {
        return Err(bad("too many ids"));
    }
    transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        reorder_products_db(db, &body.ids)?;
        db.audit(
            Some(&admin),
            "admin.product_reorder",
            "product",
            None,
            format!("{} products reordered", body.ids.len()),
        );
        Ok(())
    })?;
    state.emit("catalogue");
    Ok(Json(json!({ "ok": true })))
}

async fn admin_list_users(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    require_admin(&state, &headers).await?;
    let db = state.store.read_db();
    let mut items: Vec<PublicUser> = db
        .users
        .iter()
        .filter(|u| q.status.as_deref().map(|s| u.status == s).unwrap_or(true))
        .filter(|u| {
            q.matches(&format!(
                "{} {} {} {} {} {} {} {} {} {}",
                u.full_name,
                u.email,
                u.role.as_str(),
                u.registration_ip.as_deref().unwrap_or(""),
                u.last_login_ip.as_deref().unwrap_or(""),
                u.last_seen_ip.as_deref().unwrap_or(""),
                u.geo_country.as_deref().unwrap_or(""),
                u.geo_region.as_deref().unwrap_or(""),
                u.geo_city.as_deref().unwrap_or(""),
                u.last_device
                    .as_ref()
                    .and_then(|d| d.device_name.as_deref())
                    .unwrap_or("")
            ))
        })
        .map(PublicUser::admin_from)
        .collect();
    match q.sort.as_deref() {
        Some("name") => items.sort_by(|a, b| a.full_name.cmp(&b.full_name)),
        Some("email") => items.sort_by(|a, b| a.email.cmp(&b.email)),
        _ => items.sort_by_key(|a| a.created_at),
    }
    if q.dir.as_deref() == Some("desc") {
        items.reverse();
    }
    Ok(Json(paginate(items, q.page(), q.page_size())))
}

#[derive(Deserialize)]
struct AdminUpdateUserBody {
    status: Option<String>,
    role: Option<String>,
}

/// Pure RBAC decision for user role/status changes (see matrix above).
fn authorize_user_update(
    actor: &UserRecord,
    target: &UserRecord,
    new_role: Option<&Role>,
    new_status: Option<&str>,
    super_admin_count: usize,
) -> Result<(), ApiErr> {
    let role_change = new_role.map(|r| r != &target.role).unwrap_or(false);
    let status_change = new_status.map(|s| s != target.status).unwrap_or(false);
    if actor.id == target.id && (role_change || status_change) {
        return Err(forbidden("you cannot change your own role or status"));
    }
    if !actor.role.is_super() {
        // Plain admin: no role changes at all; status only for ordinary
        // users.
        if role_change {
            return Err(forbidden("only a super administrator can change roles"));
        }
        if status_change && target.role != Role::User {
            return Err(forbidden(
                "only a super administrator can change an administrator's status",
            ));
        }
    }
    // Last super_admin protection (demotion or suspension).
    if target.role == Role::SuperAdmin
        && super_admin_count <= 1
        && ((role_change && new_role != Some(&Role::SuperAdmin))
            || (status_change && new_status == Some("suspended")))
    {
        return Err(bad(
            "the last super administrator cannot be demoted or suspended",
        ));
    }
    Ok(())
}

fn recent20<T: Clone>(
    mut items: Vec<&T>,
    created_at: fn(&T) -> chrono::DateTime<chrono::Utc>,
) -> Vec<T> {
    items.sort_by_key(|item| std::cmp::Reverse(created_at(item)));
    items.into_iter().take(20).cloned().collect()
}

/// Full user info for admin detail view. PublicUser is an explicit
/// allowlist — password_hash/tokens/secrets are never returned.
async fn admin_user_detail(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult {
    require_admin(&state, &headers).await?;
    let db = state.store.read_db();
    let user = db
        .users
        .iter()
        .find(|u| u.id == id)
        .ok_or_else(|| not_found("user"))?;
    let balance = db
        .wallets
        .iter()
        .find(|w| w.user_id == id)
        .map(|w| w.demo_credit_balance)
        .unwrap_or(0);
    let mut last_activity = user.last_login_at;
    let mut bump = |t: Option<chrono::DateTime<chrono::Utc>>| {
        if let Some(t) = t {
            last_activity = Some(last_activity.map(|cur| cur.max(t)).unwrap_or(t));
        }
    };
    bump(
        db.simulations
            .iter()
            .filter(|r| r.user_id == id)
            .map(|r| r.created_at)
            .max(),
    );
    bump(
        db.ledger
            .iter()
            .filter(|e| e.user_id == id)
            .map(|e| e.created_at)
            .max(),
    );
    bump(
        db.notifications
            .iter()
            .filter(|n| n.user_id == id)
            .map(|n| n.created_at)
            .max(),
    );
    bump(
        db.invoices
            .iter()
            .filter(|i| i.user_id == id)
            .map(|i| i.created_at)
            .max(),
    );
    bump(
        db.credit_requests
            .iter()
            .filter(|r| r.user_id == id)
            .map(|r| r.created_at)
            .max(),
    );
    let now = chrono::Utc::now();
    // Pending orders first so they never fall off the 20 cap.
    let mut recent_runs: Vec<SimulationRun> = db
        .simulations
        .iter()
        .filter(|r| r.user_id == id)
        .cloned()
        .collect();
    recent_runs.sort_by(|a, b| {
        (a.status != "pending")
            .cmp(&(b.status != "pending"))
            .then_with(|| b.created_at.cmp(&a.created_at))
    });
    recent_runs.truncate(20);
    // In-app F USDT transfers (latest 20, both directions); amounts
    // are USDT (credits), in-app only.
    let mut user_transfers: Vec<&TransferRecord> = db
        .transfers
        .iter()
        .filter(|t| t.sender_id == id || t.receiver_id == id)
        .collect();
    user_transfers.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.id.cmp(&a.id))
    });
    let transfer_items: Vec<Value> = user_transfers
        .into_iter()
        .take(20)
        .map(|t| transfer_list_item(&db, t, &id))
        .collect();
    Ok(Json(json!({
        "user": PublicUser::admin_from(user),
        "device_history": recent20(db.device_history.iter().filter(|d| d.user_id == id).collect(), |d| d.created_at),
        "sessions": db.sessions.iter().filter(|x| x.user_id == id).map(|x| json!({
            "id": x.id, "client_type": x.client_type, "created_at": x.created_at,
            "last_used_at": x.last_used_at, "expires_at": x.expires_at, "revoked_at": x.revoked_at,
        })).collect::<Vec<_>>(),
        "demo_credit_balance": balance,
        "network_holdings": db.network_holdings(&id),
        "transfers": transfer_items,
        "last_activity_at": last_activity,
        "counts": {
            "runs": db.simulations.iter().filter(|r| r.user_id == id).count(),
            "ledger_entries": db.ledger.iter().filter(|e| e.user_id == id).count(),
            "credit_requests": db.credit_requests.iter().filter(|r| r.user_id == id).count(),
            "pending_credit_requests": db.credit_requests.iter().filter(|r| r.user_id == id && r.status == "pending").count(),
            "invoices": db.invoices.iter().filter(|i| i.user_id == id).count(),
            "paid_invoices": db.invoices.iter().filter(|i| i.user_id == id && i.status == "verified_paid").count(),
            "notifications": db.notifications.iter().filter(|n| n.user_id == id).count(),
            "unread_notifications": db.notifications.iter().filter(|n| n.user_id == id && !n.read).count(),
            "testnet_records": db.testnet_records.iter().filter(|r| r.user_id == id).count(),
            "transfers": db.transfers.iter().filter(|t| t.sender_id == id || t.receiver_id == id).count(),
            "active_sessions": db.sessions.iter().filter(|s| s.user_id == id && s.revoked_at.is_none() && s.expires_at > now).count(),
        },
        "recent": {
            "runs": recent_runs,
            "ledger": recent20(db.ledger.iter().filter(|e| e.user_id == id).collect(), |r| r.created_at),
            "invoices": recent20(db.invoices.iter().filter(|i| i.user_id == id).collect(), |r| r.created_at),
            "credit_requests": recent20(db.credit_requests.iter().filter(|r| r.user_id == id).collect(), |r| r.created_at),
            "notifications": recent20(db.notifications.iter().filter(|n| n.user_id == id).collect(), |r| r.created_at),
            "testnet_records": recent20(db.testnet_records.iter().filter(|r| r.user_id == id).collect(), |r| r.created_at),
        }
    })))
}

/// User deletion (owner rule 2026-12-20): plain `user` accounts only.
/// Admin/super-admin targets and self-delete are always rejected, whoever
/// asks. Mirrors PHP h_admin_delete_user.
fn authorize_user_delete(actor: &UserRecord, target: &UserRecord) -> Result<(), ApiErr> {
    if actor.id == target.id {
        return Err(forbidden("you cannot delete your own account"));
    }
    if target.role != Role::User {
        return Err(forbidden(
            "only plain user accounts can be deleted; admin and super-admin accounts cannot be deleted",
        ));
    }
    Ok(())
}

/// Hard-delete a plain user + all user-owned rows; nullify references from
/// other rows (reviewed_by / actor_id), keep audit logs (actor_email kept).
fn delete_user_db(
    db: &mut Db,
    actor: &UserRecord,
    id: &str,
) -> Result<(UserRecord, Vec<String>), ApiErr> {
    let idx = db
        .users
        .iter()
        .position(|u| u.id == id)
        .ok_or_else(|| not_found("user"))?;
    let target = db.users[idx].clone();
    authorize_user_delete(actor, &target)?;
    let invoice_ids: Vec<String> = db
        .invoices
        .iter()
        .filter(|i| i.user_id == id)
        .map(|i| i.id.clone())
        .collect();
    db.purge_user_ids.push(id.to_string());
    db.purge_invoice_ids.extend(invoice_ids.iter().cloned());
    db.payment_events
        .retain(|e| !invoice_ids.contains(&e.invoice_id));
    db.invoices.retain(|i| i.user_id != id);
    db.notifications.retain(|n| n.user_id != id);
    db.user_subscriptions.retain(|s| s.user_id != id);
    db.messages.retain(|m| m.user_id != id);
    for m in db.messages.iter_mut() {
        if m.sender_id.as_deref() == Some(id) {
            m.sender_id = None;
        }
    }
    let screenshot_files: Vec<String> = db
        .credit_requests
        .iter()
        .filter(|r| r.user_id == id)
        .filter_map(|r| r.screenshot_file.clone())
        .collect();
    db.credit_requests.retain(|r| r.user_id != id);
    for r in db.credit_requests.iter_mut() {
        if r.reviewed_by.as_deref() == Some(id) {
            r.reviewed_by = None;
        }
    }
    db.testnet_records.retain(|r| r.user_id != id);
    db.simulations.retain(|r| r.user_id != id);
    db.ledger.retain(|e| e.user_id != id);
    for e in db.ledger.iter_mut() {
        if e.actor_id.as_deref() == Some(id) {
            e.actor_id = None;
        }
    }
    db.wallets.retain(|w| w.user_id != id);
    db.password_resets.retain(|r| r.user_id != id);
    db.idempotency.retain(|r| r.user_id != id);
    db.sessions.retain(|s| s.user_id != id);
    db.device_history.retain(|d| d.user_id != id);
    for a in db.audit_logs.iter_mut() {
        if a.actor_id.as_deref() == Some(id) {
            a.actor_id = None;
        }
    }
    // db.transfers rows are intentionally retained (ids may dangle):
    // deleting them would corrupt the counterparty's derived network
    // holdings and transfer history.
    db.users.remove(idx);
    db.audit(
        Some(actor),
        "admin.user_delete",
        "user",
        Some(id),
        format!("deleted plain user {} ({})", target.email, target.full_name),
    );
    Ok((target, screenshot_files))
}

async fn admin_delete_user(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let (deleted, screenshot_files) = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        delete_user_db(db, &admin, &id)
    })?;
    for file in &screenshot_files {
        crate::uploads::delete_screenshot(&state.upload_dir, Some(file));
    }
    state.emit("users");
    Ok(Json(json!({
        "ok": true,
        "deleted_user": { "id": deleted.id, "email": deleted.email, "full_name": deleted.full_name }
    })))
}

async fn admin_update_user(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<AdminUpdateUserBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let new_role = match body.role.as_deref() {
        None => None,
        Some(raw) => {
            Some(Role::parse(raw).ok_or_else(|| bad("role must be user, admin or super_admin"))?)
        }
    };
    if let Some(status) = body.status.as_deref() {
        if !["active", "suspended"].contains(&status) {
            return Err(bad("status must be active or suspended"));
        }
    }
    let updated = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        let idx = db
            .users
            .iter()
            .position(|u| u.id == id)
            .ok_or_else(|| not_found("user"))?;
        let target = db.users[idx].clone();
        let super_count = db
            .users
            .iter()
            .filter(|u| u.role == Role::SuperAdmin)
            .count();
        authorize_user_update(
            &admin,
            &target,
            new_role.as_ref(),
            body.status.as_deref(),
            super_count,
        )?;
        let mut candidate = target.clone();
        if let Some(role) = &new_role {
            candidate.role = role.clone();
        }
        if let Some(status) = &body.status {
            candidate.status = status.clone();
        }
        let changed = candidate.role != target.role || candidate.status != target.status;
        if changed {
            candidate.auth_version = candidate.auth_version.saturating_add(1);
        }
        db.users[idx] = candidate.clone();
        if changed {
            db.revoke_user_sessions(&id);
        }
        db.audit(
            Some(&admin),
            "admin.user_update",
            "user",
            Some(&id),
            format!(
                "{} status={} role={}",
                candidate.email,
                candidate.status,
                candidate.role.as_str()
            ),
        );
        Ok(candidate)
    })?;
    state.emit("users");
    Ok(Json(json!({ "user": PublicUser::from(&updated) })))
}

#[derive(Deserialize)]
struct AdminResetPasswordBody {
    new_password: String,
}

/// Super-admin password reset for a local account: policy-checked,
/// auth_version bumped, all target sessions revoked, hash never returned.
async fn admin_reset_password(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<AdminResetPasswordBody>,
) -> ApiResult {
    let admin = require_super(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let issues = password_issues(&body.new_password);
    if !issues.is_empty() {
        return Err(bad(format!("password needs {}", issues.join(", "))));
    }
    let new_hash = hash_password(&body.new_password).map_err(|_| {
        err(
            StatusCode::INTERNAL_SERVER_ERROR,
            "hash_error",
            "could not hash password",
        )
    })?;
    let updated = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, true)?;
        let idx = db
            .users
            .iter()
            .position(|u| u.id == id)
            .ok_or_else(|| not_found("user"))?;
        if db.users[idx].auth_provider != "local" {
            return Err(bad(
                "password reset applies to local accounts only; Firebase accounts reset via Firebase",
            ));
        }
        db.users[idx].password_hash = Some(new_hash.clone());
        db.users[idx].auth_version = db.users[idx].auth_version.saturating_add(1);
        let updated = db.users[idx].clone();
        db.revoke_user_sessions(&id);
        db.audit(
            Some(&admin),
            "admin.user_password_reset",
            "user",
            Some(&id),
            "password reset by super administrator; all sessions revoked",
        );
        Ok(updated)
    })?;
    Ok(Json(
        json!({ "ok": true, "user": PublicUser::from(&updated) }),
    ))
}

async fn admin_user_simulations(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    require_admin(&state, &headers).await?;
    let db = state.store.read_db();
    if !db.users.iter().any(|u| u.id == id) {
        return Err(not_found("user"));
    }
    let mut items: Vec<SimulationRun> = db
        .simulations
        .iter()
        .filter(|r| r.user_id == id)
        .cloned()
        .collect();
    sort_runs(&mut items, &q);
    Ok(Json(paginate(items, q.page(), q.page_size())))
}

#[derive(Deserialize)]
struct AdjustCreditsBody {
    user_id: String,
    amount: i64,
    reason: String,
}

async fn admin_adjust_credits(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AdjustCreditsBody>,
) -> ApiResult {
    let admin = require_super(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    if body.user_id == admin.id {
        return Err(forbidden("you cannot adjust your own credits"));
    }
    let key = idempotency_key(&headers).ok_or_else(|| bad("Idempotency-Key header is required"))?;
    if body.amount == 0 || body.amount.abs() > 1_000_000 {
        return Err(bad("amount must be non-zero and within ±1,000,000 credits"));
    }
    if body.reason.trim().len() < 4 || body.reason.len() > 500 {
        return Err(bad("an adjustment reason is required for the audit log"));
    }
    let fingerprint = crate::db::sha256_hex(
        format!(
            "admin_credit_adjust:{}:{}:{}",
            body.user_id,
            body.amount,
            body.reason.trim()
        )
        .as_bytes(),
    );
    let response = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, true)?;
        match db.idempotent_replay("admin_credit_adjust", &key, &admin.id, &fingerprint) {
            Ok(Some(replay)) => return Ok(replay),
            Ok(None) => {}
            Err(e) => return Err(err(StatusCode::CONFLICT, "idempotency_conflict", e)),
        }
        if !db.users.iter().any(|u| u.id == body.user_id) {
            return Err(not_found("user"));
        }
        let entry_type = if body.amount > 0 {
            "admin_grant"
        } else {
            "admin_deduct"
        };
        let entry = db
            .apply_credit_delta(
                &body.user_id,
                body.amount,
                entry_type,
                body.reason.trim(),
                None,
                Some(&admin.id),
            )
            .map_err(|e| err(StatusCode::PAYMENT_REQUIRED, "insufficient_demo_credits", e))?;
        db.notify(
            &body.user_id,
            "Credits adjusted",
            &format!(
                "An administrator {} {} fictional credits. Reason: {}",
                if body.amount > 0 {
                    "granted"
                } else {
                    "deducted"
                },
                body.amount.abs(),
                body.reason.trim()
            ),
            "info",
        );
        db.audit(
            Some(&admin),
            "admin.credit_adjust",
            "demo_wallet",
            Some(&body.user_id),
            format!("{} credits: {}", body.amount, body.reason.trim()),
        );
        let response = json!({ "wallet": wallet_json(db, &body.user_id), "entry": entry });
        db.record_idempotency(
            "admin_credit_adjust",
            &key,
            &admin.id,
            &fingerprint,
            response.clone(),
        );
        Ok(response)
    })?;
    state.emit("credits");
    Ok(Json(response))
}

async fn admin_list_credit_requests(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    require_admin(&state, &headers).await?;
    let db = state.store.read_db();
    let mut requests: Vec<CreditRequest> = db
        .credit_requests
        .iter()
        .filter(|r| q.status.as_deref().map(|s| r.status == s).unwrap_or(true))
        .filter(|r| {
            let requester = db.users.iter().find(|u| u.id == r.user_id);
            q.matches(&format!(
                "{} {} {}",
                r.reason,
                requester.map(|u| u.full_name.as_str()).unwrap_or_default(),
                requester.map(|u| u.email.as_str()).unwrap_or_default()
            ))
        })
        .cloned()
        .collect();
    requests.sort_by_key(|x| std::cmp::Reverse(x.created_at));
    // Flag legacy duplicate tx hashes (new duplicates are blocked at
    // submit). Counts cover all requests, not just this page/filter.
    let mut hash_counts: std::collections::HashMap<String, usize> = Default::default();
    for r in &db.credit_requests {
        if let Some(hash) = &r.tx_hash {
            *hash_counts.entry(hash.to_ascii_lowercase()).or_default() += 1;
        }
    }
    let items: Vec<Value> = requests
        .iter()
        .map(|r| {
            let requester = db.users.iter().find(|u| u.id == r.user_id);
            let mut item = serde_json::to_value(r).unwrap_or_else(|_| json!({}));
            item["requester_name"] = json!(requester.map(|u| u.full_name.clone()));
            item["requester_email"] = json!(requester.map(|u| u.email.clone()));
            item["tx_hash_duplicate"] = json!(r
                .tx_hash
                .as_ref()
                .map(|h| hash_counts
                    .get(&h.to_ascii_lowercase())
                    .copied()
                    .unwrap_or(0)
                    > 1)
                .unwrap_or(false));
            item
        })
        .collect();
    Ok(Json(paginate(items, q.page(), q.page_size())))
}

#[derive(Deserialize)]
struct ReviewBody {
    approve: Option<bool>,
    action: Option<String>,
    note: Option<String>,
}

async fn admin_review_credit_request(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<ReviewBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let approve = body.approve.unwrap_or(false);
    let note = body
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string);
    if note.as_deref().map(|n| n.len() > 500).unwrap_or(false) {
        return Err(bad("review note is too long"));
    }
    if !approve && note.is_none() {
        return Err(bad("give a reason when rejecting a credit request"));
    }
    let updated = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        let idx = db
            .credit_requests
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| not_found("credit request"))?;
        if db.credit_requests[idx].user_id == admin.id {
            return Err(forbidden("you cannot review your own credit request"));
        }
        if db.credit_requests[idx].status != "pending" {
            return Err(err(
                StatusCode::CONFLICT,
                "already_reviewed",
                "this request was already reviewed",
            ));
        }
        let request = db.credit_requests[idx].clone();
        if approve {
            db.apply_credit_delta(
                &request.user_id,
                request.amount,
                "credit_request_approved",
                &format!("Approved credit request: {}", request.reason),
                Some(&request.id),
                Some(&admin.id),
            )
            .map_err(bad)?;
        }
        db.credit_requests[idx].status = if approve { "approved" } else { "rejected" }.into();
        db.credit_requests[idx].reviewed_by = Some(admin.id.clone());
        db.credit_requests[idx].review_note = note.clone();
        db.credit_requests[idx].reviewed_at = Some(now());
        let updated = db.credit_requests[idx].clone();
        db.notify(
            &request.user_id,
            if approve {
                "Credit request approved"
            } else {
                "Credit request rejected"
            },
            &format!(
                "{} fictional credits — {}",
                request.amount,
                note.clone()
                    .unwrap_or_else(|| "reviewed by administrator".into())
            ),
            if approve { "success" } else { "warning" },
        );
        db.audit(
            Some(&admin),
            "admin.credit_request_review",
            "credit_request",
            Some(&id),
            format!("{} {} credits", updated.status, request.amount),
        );
        Ok(updated)
    })?;
    state.emit("credits");
    Ok(Json(json!({ "request": updated })))
}

/// Review a pending order (core, unit-testable): complete moves
/// pending -> completed; reject moves pending -> refunded and refunds
/// the held credits atomically via the ledger (entry_type
/// refund_simulation) in the caller's transaction. Never your own
/// order; non-pending => 409 already_reviewed (second review too).
/// Fictional, in-app only — completing sends nothing to any external
/// wallet. Mirrors PHP h_admin_review_order.
fn review_order_db(
    db: &mut Db,
    admin: &UserRecord,
    id: &str,
    action: &str,
) -> Result<Value, ApiErr> {
    if !matches!(action, "complete" | "reject") {
        return Err(bad("action must be complete or reject"));
    }
    let idx = db
        .simulations
        .iter()
        .position(|r| r.id == id)
        .ok_or_else(|| not_found("order"))?;
    if db.simulations[idx].user_id == admin.id {
        return Err(forbidden("you cannot review your own order"));
    }
    if db.simulations[idx].status != "pending" {
        return Err(err(
            StatusCode::CONFLICT,
            "already_reviewed",
            "this order was already reviewed",
        ));
    }
    let run = db.simulations[idx].clone();
    // Refund is always the charged snapshot, whatever the product's
    // current prices are.
    let credits = run.demo_credits_spent;
    let duration_days = run.duration_days;
    if action == "complete" {
        db.simulations[idx].status = "completed".into();
        db.simulations[idx].steps =
            crate::simulator::completed_order_steps(run.simulated_usdt_amount, duration_days);
    } else {
        db.apply_credit_delta(
            &run.user_id,
            credits,
            "refund_simulation",
            &format!(
                "Refund for rejected order {}: {} ({duration_days} days, fictional credits)",
                run.reference, run.product_name
            ),
            Some(&run.id),
            Some(&admin.id),
        )
        .map_err(bad)?;
        db.simulations[idx].status = "refunded".into();
        db.simulations[idx].steps = crate::simulator::rejected_order_steps(credits, duration_days);
    }
    let updated = db.simulations[idx].clone();
    if action == "complete" {
        db.notify(
            &run.user_id,
            "Order completed",
            &format!(
                "{} — {} USDT, {duration_days} days (fictional, in-app only). Reference {}. Nothing was sent to any external wallet.",
                run.product_name,
                crate::simulator::format_amount(run.simulated_usdt_amount),
                run.reference
            ),
            "success",
        );
        db.audit(
            Some(admin),
            "admin.order_review",
            "order",
            Some(id),
            format!(
                "completed {} ({credits} credits held, {duration_days} days)",
                run.reference
            ),
        );
    } else {
        db.notify(
            &run.user_id,
            "Order rejected — credits refunded",
            &format!(
                "{} order {} ({duration_days} days) was rejected by an administrator. {credits} fictional credits were refunded to your in-app balance. Fictional and in-app only — nothing was sent to any external wallet.",
                run.product_name, run.reference
            ),
            "warning",
        );
        db.audit(
            Some(admin),
            "admin.order_review",
            "order",
            Some(id),
            format!(
                "rejected {}; refunded {credits} credits ({duration_days} days)",
                run.reference
            ),
        );
    }
    Ok(json!({ "run": updated, "wallet": wallet_json(db, &run.user_id) }))
}

#[derive(Deserialize)]
struct OrderReviewBody {
    action: Option<String>,
}

/// POST /admin/orders/{id}/review {action: "complete"|"reject"} —
/// admin + super_admin, same pattern as credit-request review.
async fn admin_review_order(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<OrderReviewBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let action = body.action.unwrap_or_default();
    if !matches!(action.as_str(), "complete" | "reject") {
        return Err(bad("action must be complete or reject"));
    }
    let response = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        review_order_db(db, &admin, &id, &action)
    })?;
    state.emit("orders");
    Ok(Json(response))
}

/// Serve a credit-request payment screenshot to admins only. There is no
/// public URL for screenshots; the stored random filename is never sent.
async fn admin_credit_request_screenshot(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResponse {
    require_admin(&state, &headers).await?;
    let (file, mime) = {
        let db = state.store.read_db();
        let request = db
            .credit_requests
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| not_found("credit request"))?;
        (
            request.screenshot_file.clone(),
            request.screenshot_mime.clone(),
        )
    };
    let mime = mime.filter(|m| crate::uploads::screenshot_ext(m).is_some());
    let path = crate::uploads::screenshot_path(&state.upload_dir, file.as_deref());
    let (path, mime) = match (path, mime) {
        (Some(path), Some(mime)) => (path, mime),
        _ => return Err(not_found("screenshot")),
    };
    let bytes = std::fs::read(&path).map_err(|_| not_found("screenshot"))?;
    let ext = crate::uploads::screenshot_ext(&mime).unwrap_or("png");
    let mut response = Response::new(axum::body::Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&mime).unwrap_or(HeaderValue::from_static("image/png")),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("inline; filename=\"payment-screenshot.{ext}\""))
            .unwrap_or(HeaderValue::from_static("inline")),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    Ok(response)
}

async fn admin_list_invoices(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    require_admin(&state, &headers).await?;
    let items = transact(&state, |db| {
        expire_invoices(db);
        let mut items: Vec<PaymentInvoice> = db
            .invoices
            .iter()
            .filter(|i| q.status.as_deref().map(|s| i.status == s).unwrap_or(true))
            .filter(|i| q.matches(&format!("{} {} {}", i.reference, i.plan_name, i.user_id)))
            .cloned()
            .collect();
        items.sort_by_key(|x| std::cmp::Reverse(x.created_at));
        Ok::<_, ApiErr>(items)
    })?;
    Ok(Json(paginate(items, q.page(), q.page_size())))
}

/// Manual review can only reject or mark refunded. It can NEVER grant access:
/// entitlement requires independently verified payment (webhook path).
/// Reject is admin+; mark_refunded is super_admin only; nobody reviews
/// their own invoice.
async fn admin_review_invoice(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<ReviewBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let action = body.action.clone().unwrap_or_default();
    if !["reject", "mark_refunded"].contains(&action.as_str()) {
        return Err(bad(
            "manual review cannot approve payments or grant access; only reject / mark_refunded are allowed. Access requires independently verified payment."));
    }
    if action == "mark_refunded" && !admin.role.is_super() {
        return Err(forbidden(
            "only a super administrator can mark an invoice refunded",
        ));
    }
    if body.note.as_deref().map(|n| n.len() > 500).unwrap_or(false) {
        return Err(bad("review note is too long"));
    }
    let updated = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, action == "mark_refunded")?;
        let idx = db
            .invoices
            .iter()
            .position(|i| i.id == id)
            .ok_or_else(|| not_found("invoice"))?;
        if db.invoices[idx].user_id == admin.id {
            return Err(forbidden("you cannot review your own payment"));
        }
        let updated = apply_admin_invoice_review(db, idx, &action)?;
        db.audit(
            Some(&admin),
            "admin.payment_review",
            "payment_invoice",
            Some(&id),
            format!("{}: {}", action, body.note.clone().unwrap_or_default()),
        );
        Ok(updated)
    })?;
    state.emit("payment");
    Ok(Json(json!({ "invoice": updated })))
}

async fn admin_get_settings(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    require_admin(&state, &headers).await?;
    let db = state.store.read_db();
    Ok(Json(json!({ "settings": db.settings })))
}

#[derive(Deserialize)]
struct SettingsBody {
    app_name: Option<String>,
    maintenance_mode: Option<bool>,
    maintenance_message: Option<String>,
    announcement_banner: Option<String>,
    feature_flags: Option<FeatureFlags>,
    payment_wallet_address: Option<String>,
    payment_wallet_network: Option<String>,
}

/// Validate + normalize the credit-purchase wallet settings (mirrors PHP
/// tl_validate_payment_wallet). Empty address/network = unset.
fn validate_payment_wallet(address: &str, network: &str) -> Result<(String, String), ApiErr> {
    let address = address.trim().to_string();
    let network = network.trim().to_ascii_uppercase();
    if address.len() > 128 {
        return Err(bad("payment wallet address is too long"));
    }
    if !address.is_empty() && !address.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(bad(
            "payment wallet address must contain only letters and numbers (no spaces)",
        ));
    }
    if !network.is_empty() && !["TRC20", "ERC20", "BEP20"].contains(&network.as_str()) {
        return Err(bad("payment wallet network must be TRC20, ERC20 or BEP20"));
    }
    Ok((address, network))
}

fn validate_settings(candidate: &SystemSettings) -> Result<(), ApiErr> {
    if candidate.app_name.trim().is_empty() || candidate.app_name.len() > 80 {
        return Err(bad("app name must be 1-80 characters"));
    }
    if candidate.maintenance_message.len() > 500 {
        return Err(bad("maintenance message is too long"));
    }
    if candidate.announcement_banner.len() > 500 {
        return Err(bad("announcement banner is too long"));
    }
    validate_payment_wallet(
        &candidate.payment_wallet_address,
        &candidate.payment_wallet_network,
    )?;
    Ok(())
}

async fn admin_update_settings(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<SettingsBody>,
) -> ApiResult {
    let admin = require_super(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let updated = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, true)?;
        let mut candidate = db.settings.clone().ok_or_else(|| not_found("settings"))?;
        if let Some(v) = &body.app_name {
            candidate.app_name = v.trim().to_string();
        }
        if let Some(v) = body.maintenance_mode {
            candidate.maintenance_mode = v;
        }
        if let Some(v) = &body.maintenance_message {
            candidate.maintenance_message = v.clone();
        }
        if let Some(v) = &body.announcement_banner {
            candidate.announcement_banner = v.clone();
        }
        if let Some(v) = &body.feature_flags {
            candidate.feature_flags = v.clone();
        }
        if body.payment_wallet_address.is_some() || body.payment_wallet_network.is_some() {
            let (address, network) = validate_payment_wallet(
                body.payment_wallet_address
                    .as_deref()
                    .unwrap_or(&candidate.payment_wallet_address),
                body.payment_wallet_network
                    .as_deref()
                    .unwrap_or(&candidate.payment_wallet_network),
            )?;
            candidate.payment_wallet_address = address;
            candidate.payment_wallet_network = network;
        }
        validate_settings(&candidate)?;
        candidate.updated_at = now();
        db.settings = Some(candidate.clone());
        db.audit(
            Some(&admin),
            "admin.settings_update",
            "system_settings",
            None,
            format!(
                "maintenance={} banner={:?} payment_wallet={}",
                candidate.maintenance_mode,
                candidate.announcement_banner,
                if candidate.payment_wallet_network.is_empty() {
                    "unset".to_string()
                } else {
                    format!(
                        "{} {}",
                        candidate.payment_wallet_network,
                        if candidate.payment_wallet_address.is_empty() {
                            "cleared"
                        } else {
                            "set"
                        }
                    )
                }
            ),
        );
        Ok(candidate)
    })?;
    state.emit("settings");
    Ok(Json(json!({ "settings": updated })))
}

#[derive(Deserialize)]
struct NotifyUsersBody {
    user_ids: Vec<String>,
    title: String,
    body: String,
}
fn notify_users_db(db: &mut Db, ids: &[String], title: &str, body: &str) -> Result<usize, ApiErr> {
    if ids.is_empty() || ids.len() > 500 {
        return Err(bad("user_ids must contain 1-500 ids"));
    }
    if title.trim().len() < 3 || title.len() > 200 {
        return Err(bad("title must be 3-200 characters"));
    }
    if body.trim().len() < 3 || body.len() > 5000 {
        return Err(bad("body must be 3-5000 characters"));
    }
    let mut uniq: Vec<String> = Vec::new();
    for id in ids {
        if !uniq.contains(id) {
            uniq.push(id.clone());
        }
    }
    for id in &uniq {
        if !db.users.iter().any(|u| &u.id == id) {
            return Err(bad("unknown user id"));
        }
    }
    for id in &uniq {
        db.notify(id, title.trim(), body.trim(), "admin");
    }
    Ok(uniq.len())
}
async fn admin_notify_users(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<NotifyUsersBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let notified = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        let n = notify_users_db(db, &body.user_ids, &body.title, &body.body)?;
        db.audit(
            Some(&admin),
            "admin.users_notify",
            "user",
            None,
            format!("{} -> {} users", body.title.trim(), n),
        );
        Ok(n)
    })?;
    state.emit("announcement");
    Ok(Json(json!({ "ok": true, "notified": notified })))
}

async fn admin_list_announcements(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult {
    require_admin(&state, &headers).await?;
    let db = state.store.read_db();
    let mut items = db.announcements.clone();
    items.sort_by_key(|x| std::cmp::Reverse(x.created_at));
    Ok(Json(json!({ "items": items })))
}

#[derive(Deserialize)]
struct AnnouncementBody {
    title: Option<String>,
    body: Option<String>,
    active: Option<bool>,
    /// Schedule bounds as ISO-8601 strings. The outer Option marks key
    /// presence (absent = keep current / open on create; explicit null
    /// = clear the bound), mirroring the PHP API. Value (not String) so
    /// a wrong-typed bound is our 400, not a deserializer rejection.
    #[serde(default, deserialize_with = "deserialize_present")]
    starts_at: Option<Value>,
    #[serde(default, deserialize_with = "deserialize_present")]
    ends_at: Option<Value>,
}

/// Wrap a present field in Some(..); absent fields stay None via default.
/// (Plain Option<Option<T>> cannot tell absent from explicit null.)
fn deserialize_present<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Value::deserialize(deserializer).map(Some)
}

/// Resolve one schedule bound from the request body against the stored
/// value. Invalid timestamps are a 400, never silently dropped.
fn parse_schedule_bound(
    value: &Option<Value>,
    key: &str,
    current: Option<DateTime<Utc>>,
) -> Result<Option<DateTime<Utc>>, ApiErr> {
    let invalid = || {
        bad(&format!(
            "announcement {key} must be an ISO-8601 timestamp or null"
        ))
    };
    match value {
        None => Ok(current),
        Some(Value::Null) => Ok(None),
        Some(Value::String(raw)) if raw.trim().is_empty() => Ok(None),
        Some(Value::String(raw)) => DateTime::parse_from_rfc3339(raw.trim())
            .map(|d| Some(d.with_timezone(&Utc)))
            .map_err(|_| invalid()),
        Some(_) => Err(invalid()),
    }
}

fn validate_announcement(candidate: &Announcement) -> Result<(), ApiErr> {
    if candidate.title.trim().len() < 3 || candidate.title.len() > 200 {
        return Err(bad("announcement title must be 3-200 characters"));
    }
    if candidate.body.trim().len() < 3 || candidate.body.len() > 5000 {
        return Err(bad("announcement body must be 3-5000 characters"));
    }
    if let (Some(starts), Some(ends)) = (candidate.starts_at, candidate.ends_at) {
        if ends <= starts {
            return Err(bad("announcement ends_at must be after starts_at"));
        }
    }
    Ok(())
}

/// Store an announcement; fan out to every user's notification center
/// only when it is live at `at`. A scheduled, expired or disabled
/// announcement notifies nobody (it still shows when its window opens).
fn insert_announcement(db: &mut Db, candidate: &Announcement, at: DateTime<Utc>) {
    db.announcements.push(candidate.clone());
    if announcement_is_live(candidate, at) {
        let user_ids: Vec<String> = db.users.iter().map(|u| u.id.clone()).collect();
        for user_id in user_ids {
            db.notify(&user_id, &candidate.title, &candidate.body, "announcement");
        }
    }
}

async fn admin_create_announcement(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AnnouncementBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let announcement = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        let candidate = Announcement {
            id: new_id(),
            title: body
                .title
                .clone()
                .map(|s| s.trim().to_string())
                .unwrap_or_default(),
            body: body
                .body
                .clone()
                .map(|s| s.trim().to_string())
                .unwrap_or_default(),
            active: body.active.unwrap_or(true),
            starts_at: parse_schedule_bound(&body.starts_at, "starts_at", None)?,
            ends_at: parse_schedule_bound(&body.ends_at, "ends_at", None)?,
            created_at: now(),
            updated_at: now(),
        };
        validate_announcement(&candidate)?;
        insert_announcement(db, &candidate, now());
        db.audit(
            Some(&admin),
            "admin.announcement_create",
            "announcement",
            Some(&candidate.id),
            candidate.title.clone(),
        );
        Ok(candidate)
    })?;
    state.emit("announcement");
    Ok(Json(json!({ "announcement": announcement })))
}

async fn admin_update_announcement(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<AnnouncementBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let updated = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        let idx = db
            .announcements
            .iter()
            .position(|a| a.id == id)
            .ok_or_else(|| not_found("announcement"))?;
        let mut candidate = db.announcements[idx].clone();
        if let Some(title) = &body.title {
            candidate.title = title.trim().to_string();
        }
        if let Some(text) = &body.body {
            candidate.body = text.trim().to_string();
        }
        if let Some(active) = body.active {
            candidate.active = active;
        }
        // Explicit null clears a bound; an absent key keeps the stored one.
        candidate.starts_at =
            parse_schedule_bound(&body.starts_at, "starts_at", candidate.starts_at)?;
        candidate.ends_at = parse_schedule_bound(&body.ends_at, "ends_at", candidate.ends_at)?;
        validate_announcement(&candidate)?;
        candidate.updated_at = now();
        db.announcements[idx] = candidate.clone();
        db.audit(
            Some(&admin),
            "admin.announcement_update",
            "announcement",
            Some(&id),
            candidate.title.clone(),
        );
        Ok(candidate)
    })?;
    state.emit("announcement");
    Ok(Json(json!({ "announcement": updated })))
}

async fn admin_delete_announcement(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        let before = db.announcements.len();
        db.announcements.retain(|a| a.id != id);
        if db.announcements.len() == before {
            return Err(not_found("announcement"));
        }
        db.audit(
            Some(&admin),
            "admin.announcement_delete",
            "announcement",
            Some(&id),
            "announcement removed",
        );
        Ok(())
    })?;
    state.emit("announcement");
    Ok(Json(json!({ "ok": true })))
}

async fn admin_list_networks(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    require_admin(&state, &headers).await?;
    let db = state.store.read_db();
    Ok(Json(json!({ "items": db.networks })))
}

/// Only `enabled` may be patched; unknown fields are rejected so network
/// identity/contract fields can never be rewritten through this endpoint.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NetworkBody {
    enabled: bool,
}

async fn admin_update_network(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<NetworkBody>,
) -> ApiResult {
    let admin = require_super(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let updated = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, true)?;
        let idx = db
            .networks
            .iter()
            .position(|n| n.id == id)
            .ok_or_else(|| not_found("network"))?;
        let mut candidate = db.networks[idx].clone();
        candidate.enabled = body.enabled;
        db.networks[idx] = candidate.clone();
        db.audit(
            Some(&admin),
            "admin.network_update",
            "network",
            Some(&id),
            format!("enabled={}", body.enabled),
        );
        Ok(candidate)
    })?;
    state.emit("networks");
    Ok(Json(json!({ "network": updated })))
}

async fn admin_list_plans(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    require_admin(&state, &headers).await?;
    let db = state.store.read_db();
    Ok(Json(json!({ "items": sorted_plans(&db, false) })))
}

#[derive(Deserialize, Default)]
struct PlanBody {
    name: Option<String>,
    /// String or number (legacy clients send a string).
    price_amount: Option<Value>,
    price_usdt: Option<f64>,
    price_currency: Option<String>,
    duration_days: Option<i64>,
    description: Option<String>,
    active: Option<Value>,
    price_credits: Option<i64>,
    credits_included: Option<i64>,
    /// Array of strings or newline-separated text.
    features: Option<Value>,
    features_text: Option<String>,
    popular: Option<Value>,
    sort_order: Option<i64>,
}

fn plan_bool(value: &Value, field: &str) -> Result<bool, ApiErr> {
    match value {
        Value::Bool(v) => Ok(*v),
        Value::Number(n) if n.as_i64() == Some(0) => Ok(false),
        Value::Number(n) if n.as_i64() == Some(1) => Ok(true),
        Value::String(v) => match v.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" => Ok(true),
            "0" | "false" | "no" => Ok(false),
            _ => Err(bad(format!("{field} must be a boolean"))),
        },
        _ => Err(bad(format!("{field} must be a boolean"))),
    }
}

fn validate_plan(candidate: &SubscriptionPlan) -> Result<(), ApiErr> {
    if candidate.name.trim().is_empty() || candidate.name.len() > 120 {
        return Err(bad("plan name must be 1-120 characters"));
    }
    let price: f64 = candidate
        .price_amount
        .trim()
        .parse()
        .map_err(|_| bad("price amount must be a number"))?;
    if !price.is_finite() || price < 0.0 || price > 1_000_000.0 {
        return Err(bad(
            "price amount must be finite, at least 0 and at most 1,000,000",
        ));
    }
    if !(3..=5).contains(&candidate.price_currency.len())
        || !candidate
            .price_currency
            .chars()
            .all(|c| c.is_ascii_uppercase())
    {
        return Err(bad("price currency must be a 3-5 letter code"));
    }
    if !(1..=3650).contains(&candidate.duration_days) {
        return Err(bad("duration must be 1-3650 days"));
    }
    if candidate.description.len() > 2000 {
        return Err(bad("description is too long"));
    }
    if !(0..=1_000_000).contains(&candidate.price_credits) {
        return Err(bad("price_credits must be between 0 and 1,000,000"));
    }
    if !(0..=1_000_000).contains(&candidate.credits_included) {
        return Err(bad("credits_included must be between 0 and 1,000,000"));
    }
    if !(-100_000..=100_000).contains(&candidate.sort_order) {
        return Err(bad("sort_order out of range"));
    }
    let features = candidate.features();
    if features.len() > 20 || features.iter().any(|f| f.len() > 100) {
        return Err(bad("features must be at most 20 items of 1-100 characters"));
    }
    Ok(())
}

/// Apply plan fields from an admin body onto a candidate (create/patch).
/// On create, when only one of price_credits / price_amount is given the
/// other is mirrored 1:1 (1 USDT = 1 credit); on patch, fields change
/// only when sent.
fn apply_plan_body(
    mut candidate: SubscriptionPlan,
    body: &PlanBody,
    is_create: bool,
) -> Result<SubscriptionPlan, ApiErr> {
    if let Some(v) = &body.name {
        candidate.name = v.trim().to_string();
    }
    let mut price_sent = false;
    if let Some(v) = body.price_usdt {
        if !v.is_finite() {
            return Err(bad("price_usdt must be a number"));
        }
        let mut text = format!("{v:.6}");
        while text.contains('.') && text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
        candidate.price_amount = if text == "-0" { "0".into() } else { text };
        price_sent = true;
    }
    if let Some(v) = &body.price_amount {
        candidate.price_amount = match v {
            Value::String(text) => text.trim().to_string(),
            Value::Number(n) => n.to_string(),
            _ => return Err(bad("price amount must be a number")),
        };
        price_sent = true;
    }
    if let Some(v) = &body.price_currency {
        candidate.price_currency = v.trim().to_uppercase();
    }
    if let Some(v) = body.duration_days {
        candidate.duration_days = v;
    }
    if let Some(v) = &body.description {
        candidate.description = v.clone();
    }
    if let Some(v) = &body.active {
        candidate.active = plan_bool(v, "active")?;
    }
    if let Some(v) = body.price_credits {
        candidate.price_credits = v;
    }
    if let Some(v) = body.credits_included {
        candidate.credits_included = v;
    }
    if let Some(v) = &body.popular {
        candidate.popular = plan_bool(v, "popular")?;
    }
    if let Some(v) = body.sort_order {
        candidate.sort_order = v;
    }
    if body.features.is_some() || body.features_text.is_some() {
        let lines: Vec<String> = match &body.features {
            Some(Value::Array(items)) => {
                let mut out = Vec::new();
                for item in items {
                    let Some(text) = item.as_str() else {
                        return Err(bad("features must be a list or newline text"));
                    };
                    let text = text.trim();
                    if !text.is_empty() {
                        out.push(text.to_string());
                    }
                }
                out
            }
            Some(Value::String(text)) => text
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect(),
            Some(_) => return Err(bad("features must be a list or newline text")),
            None => body
                .features_text
                .as_deref()
                .unwrap_or("")
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect(),
        };
        candidate.features_text = lines.join("\n");
    }
    if is_create {
        if price_sent && body.price_credits.is_none() {
            candidate.price_credits = candidate.price_usdt().round() as i64;
        } else if !price_sent && body.price_credits.is_some() {
            candidate.price_amount = candidate.price_credits.to_string();
        }
    }
    candidate.tier = "pro".into();
    validate_plan(&candidate)?;
    Ok(candidate)
}

async fn admin_update_plan(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<PlanBody>,
) -> ApiResult {
    let admin = require_super(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let updated = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, true)?;
        let idx = db
            .plans
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| not_found("plan"))?;
        let candidate = apply_plan_body(db.plans[idx].clone(), &body, false)?;
        db.plans[idx] = candidate.clone();
        db.audit(
            Some(&admin),
            "admin.plan_update",
            "subscription_plan",
            Some(&id),
            format!(
                "{} {} {} {} credits",
                candidate.name,
                candidate.price_amount,
                candidate.price_currency,
                candidate.price_credits
            ),
        );
        Ok(candidate)
    })?;
    state.emit("plans");
    Ok(Json(json!({ "plan": updated })))
}

/* ---------------- subscriptions + support messages ---------------- */

fn sorted_plans(db: &Db, active_only: bool) -> Vec<SubscriptionPlan> {
    let mut items: Vec<SubscriptionPlan> = db
        .plans
        .iter()
        .filter(|p| !active_only || p.active)
        .cloned()
        .collect();
    items.sort_by(|a, b| {
        a.sort_order
            .cmp(&b.sort_order)
            .then(a.duration_days.cmp(&b.duration_days))
            .then(a.name.cmp(&b.name))
    });
    items
}

fn subscription_json(sub: &UserSubscription, user: Option<&UserRecord>) -> Value {
    let mut value = serde_json::to_value(sub).unwrap_or(Value::Null);
    value["status"] = json!(sub.computed_status(now()));
    if let Some(user) = user {
        value["user_name"] = json!(user.full_name);
        value["user_email"] = json!(user.email);
    }
    value
}

/// Recompute tier/expiry from active subscriptions. A future expiry later
/// than every subscription (e.g. verified-invoice Pro, no matching row)
/// is preserved; otherwise free/null when nothing is active.
fn sync_user_tier(db: &mut Db, user_id: &str) {
    let at = now();
    let best = db
        .user_subscriptions
        .iter()
        .filter(|s| s.user_id == user_id && s.status == "active" && s.expires_at > at)
        .map(|s| s.expires_at)
        .max();
    let Some(user) = db.users.iter().find(|u| u.id == user_id) else {
        return;
    };
    let user_expiry = user.subscription_expires_at;
    let tier = user.subscription_tier.clone();
    let has_matching_row = user_expiry
        .map(|exp| {
            db.user_subscriptions
                .iter()
                .any(|s| s.user_id == user_id && s.expires_at == exp)
        })
        .unwrap_or(false);
    let Some(user) = db.users.iter_mut().find(|u| u.id == user_id) else {
        return;
    };
    match best {
        Some(expiry) => {
            user.subscription_tier = "pro".into();
            user.subscription_expires_at = Some(
                user_expiry
                    .filter(|e| *e > at)
                    .map_or(expiry, |e| e.max(expiry)),
            );
        }
        None => {
            if tier == "pro" && user_expiry.map(|e| e > at).unwrap_or(false) && !has_matching_row {
                // Pro from another source (verified invoice): leave alone.
                return;
            }
            user.subscription_tier = "free".into();
            user.subscription_expires_at = None;
        }
    }
}

/// Lazily mark active-but-past-expiry subscriptions expired (one user, or
/// all when `user_id` is None) and resync affected users' tiers.
fn expire_subscriptions(db: &mut Db, user_id: Option<&str>) {
    let at = now();
    let mut affected: Vec<String> = Vec::new();
    for sub in db.user_subscriptions.iter_mut() {
        if sub.status == "active"
            && sub.expires_at <= at
            && user_id.map(|id| id == sub.user_id).unwrap_or(true)
        {
            sub.status = "expired".into();
            sub.updated_at = at;
            if !affected.contains(&sub.user_id) {
                affected.push(sub.user_id.clone());
            }
        }
    }
    for id in affected {
        sync_user_tier(db, &id);
    }
}

fn current_subscription(db: &Db, user_id: &str) -> Option<UserSubscription> {
    let at = now();
    db.user_subscriptions
        .iter()
        .filter(|s| s.user_id == user_id && s.status == "active" && s.expires_at > at)
        .max_by_key(|s| (s.expires_at, s.created_at))
        .cloned()
}

/// Expiry base for a new/assigned subscription: stacks on remaining Pro.
fn subscription_base(db: &Db, user: &UserRecord) -> chrono::DateTime<chrono::Utc> {
    let mut base = now();
    if let Some(current) = current_subscription(db, &user.id) {
        base = base.max(current.expires_at);
    }
    if user.subscription_tier == "pro" {
        if let Some(expiry) = user.subscription_expires_at {
            base = base.max(expiry);
        }
    }
    base
}

fn create_subscription(
    db: &mut Db,
    user: &UserRecord,
    plan: &SubscriptionPlan,
    source: &str,
    credits_paid: i64,
) -> UserSubscription {
    let at = now();
    let expires_at = subscription_base(db, user) + Duration::days(plan.duration_days);
    let sub = UserSubscription {
        id: new_id(),
        user_id: user.id.clone(),
        plan_id: Some(plan.id.clone()),
        plan_name: plan.name.clone(),
        status: "active".into(),
        source: source.into(),
        credits_paid,
        started_at: at,
        expires_at,
        created_at: at,
        updated_at: at,
    };
    db.user_subscriptions.push(sub.clone());
    if let Some(record) = db.users.iter_mut().find(|u| u.id == user.id) {
        record.subscription_tier = "pro".into();
        record.subscription_expires_at = Some(expires_at);
    }
    sub
}

/// Wallet wire form incl. derived network_holdings (v0.1.45), used by
/// GET /wallet and every response embedding a wallet (buy, transfer,
/// subscription, admin adjust/order review). Mirrors PHP tl_wallet.
fn wallet_json(db: &Db, user_id: &str) -> Value {
    let (balance, updated_at) = match db.wallets.iter().find(|w| w.user_id == user_id) {
        Some(wallet) => (wallet.demo_credit_balance, wallet.updated_at),
        None => (0, now()),
    };
    json!({
        "user_id": user_id,
        "demo_credit_balance": balance,
        "updated_at": updated_at,
        "network_holdings": db.network_holdings(user_id),
    })
}

/// Buy/extend Pro with credits, atomically inside the caller's
/// transaction: balance check, ledger debit (subscription_purchase),
/// optional bonus grant (subscription_bonus), stacking subscription row,
/// tier update, audit, notification. No payment is taken here: credits
/// were bought earlier through the verified credit-request flow.
/// Idempotency-Key optional; replays return the stored response.
fn purchase_subscription_db(
    db: &mut Db,
    user: &UserRecord,
    plan_id: &str,
    key: Option<&str>,
) -> Result<Value, ApiErr> {
    let fingerprint = crate::db::sha256_hex(format!("subscription_purchase:{plan_id}").as_bytes());
    if let Some(key) = key {
        match db.idempotent_replay("subscription_purchase", key, &user.id, &fingerprint) {
            Ok(Some(replay)) => return Ok(replay),
            Ok(None) => {}
            Err(e) => return Err(err(StatusCode::CONFLICT, "idempotency_conflict", e)),
        }
    }
    expire_subscriptions(db, Some(&user.id));
    let user = db
        .users
        .iter()
        .find(|u| u.id == user.id)
        .cloned()
        .ok_or_else(|| not_found("user"))?;
    let plan = db
        .plans
        .iter()
        .find(|p| p.id == plan_id && p.active)
        .cloned()
        .ok_or_else(|| not_found("active plan"))?;
    let balance = db
        .wallets
        .iter()
        .find(|w| w.user_id == user.id)
        .map(|w| w.demo_credit_balance)
        .unwrap_or(0);
    if balance < plan.price_credits {
        return Err(err(
            StatusCode::PAYMENT_REQUIRED,
            "insufficient_credits",
            format!(
                "insufficient credits: balance {balance}, required {}",
                plan.price_credits
            ),
        ));
    }
    let sub = create_subscription(db, &user, &plan, "credits", plan.price_credits);
    db.apply_credit_delta(
        &user.id,
        -plan.price_credits,
        "subscription_purchase",
        &format!(
            "Subscription purchase: {} ({} days)",
            plan.name, plan.duration_days
        ),
        Some(&sub.id),
        Some(&user.id),
    )
    .map_err(|e| err(StatusCode::PAYMENT_REQUIRED, "insufficient_credits", e))?;
    if plan.credits_included > 0 {
        db.apply_credit_delta(
            &user.id,
            plan.credits_included,
            "subscription_bonus",
            &format!("Credits included with {}", plan.name),
            Some(&sub.id),
            Some(&user.id),
        )
        .map_err(|e| err(StatusCode::INTERNAL_SERVER_ERROR, "credit_error", e))?;
    }
    db.audit(
        Some(&user),
        "subscription.purchase",
        "subscription",
        Some(&sub.id),
        format!(
            "{} {} days for {} credits{}; expires {}",
            plan.name,
            plan.duration_days,
            plan.price_credits,
            if plan.credits_included > 0 {
                format!(", {} bonus credits", plan.credits_included)
            } else {
                String::new()
            },
            sub.expires_at.format("%Y-%m-%d")
        ),
    );
    db.notify(
        &user.id,
        "Subscription active",
        &format!(
            "{} is active until {}.{}",
            plan.name,
            sub.expires_at.format("%Y-%m-%d"),
            if plan.credits_included > 0 {
                format!(
                    " {} bonus credits were added to your balance.",
                    plan.credits_included
                )
            } else {
                String::new()
            }
        ),
        "success",
    );
    let wallet = wallet_json(db, &user.id);
    let balance = wallet["demo_credit_balance"].as_i64().unwrap_or(0);
    let response = json!({
        "subscription": subscription_json(&sub, None),
        "balance": balance,
        "demo_credit_balance": balance,
        "wallet": wallet,
    });
    if let Some(key) = key {
        db.record_idempotency(
            "subscription_purchase",
            key,
            &user.id,
            &fingerprint,
            response.clone(),
        );
    }
    Ok(response)
}

fn assign_subscription_db(
    db: &mut Db,
    admin: &UserRecord,
    user_id: &str,
    plan_id: &str,
) -> Result<Value, ApiErr> {
    expire_subscriptions(db, Some(user_id));
    let user = db
        .users
        .iter()
        .find(|u| u.id == user_id)
        .cloned()
        .ok_or_else(|| not_found("user"))?;
    // Admin assignment may use an inactive plan (comp/manual grant).
    let plan = db
        .plans
        .iter()
        .find(|p| p.id == plan_id)
        .cloned()
        .ok_or_else(|| not_found("plan"))?;
    let sub = create_subscription(db, &user, &plan, "admin", 0);
    db.audit(
        Some(admin),
        "admin.subscription_assign",
        "subscription",
        Some(&sub.id),
        format!(
            "{} assigned to {}; expires {}",
            plan.name,
            user.email,
            sub.expires_at.format("%Y-%m-%d")
        ),
    );
    db.notify(
        &user.id,
        "Subscription active",
        &format!(
            "{} is active until {}.",
            plan.name,
            sub.expires_at.format("%Y-%m-%d")
        ),
        "success",
    );
    Ok(subscription_json(&sub, Some(&user)))
}

fn extend_subscription_db(
    db: &mut Db,
    admin: &UserRecord,
    id: &str,
    days: i64,
) -> Result<Value, ApiErr> {
    if !(1..=3650).contains(&days) {
        return Err(bad("days must be 1-3650"));
    }
    let idx = db
        .user_subscriptions
        .iter()
        .position(|s| s.id == id)
        .ok_or_else(|| not_found("subscription"))?;
    if db.user_subscriptions[idx].status == "cancelled" {
        return Err(err(
            StatusCode::CONFLICT,
            "subscription_cancelled",
            "a cancelled subscription cannot be extended; assign a new one",
        ));
    }
    let at = now();
    let expires_at = db.user_subscriptions[idx].expires_at.max(at) + Duration::days(days);
    db.user_subscriptions[idx].status = "active".into();
    db.user_subscriptions[idx].expires_at = expires_at;
    db.user_subscriptions[idx].updated_at = at;
    let sub = db.user_subscriptions[idx].clone();
    let user = db.users.iter().find(|u| u.id == sub.user_id).cloned();
    if let Some(record) = db.users.iter_mut().find(|u| u.id == sub.user_id) {
        record.subscription_tier = "pro".into();
        record.subscription_expires_at = Some(
            record
                .subscription_expires_at
                .map_or(expires_at, |e| e.max(expires_at)),
        );
    }
    if let Some(user) = &user {
        db.notify(
            &user.id,
            "Subscription extended",
            &format!(
                "{} now runs until {}.",
                sub.plan_name,
                expires_at.format("%Y-%m-%d")
            ),
            "success",
        );
    }
    db.audit(
        Some(admin),
        "admin.subscription_extend",
        "subscription",
        Some(id),
        format!("+{days} days; expires {}", expires_at.format("%Y-%m-%d")),
    );
    Ok(subscription_json(&sub, user.as_ref()))
}

fn cancel_subscription_db(db: &mut Db, admin: &UserRecord, id: &str) -> Result<Value, ApiErr> {
    let idx = db
        .user_subscriptions
        .iter()
        .position(|s| s.id == id)
        .ok_or_else(|| not_found("subscription"))?;
    let at = now();
    let user = db
        .users
        .iter()
        .find(|u| u.id == db.user_subscriptions[idx].user_id)
        .cloned();
    let plan_name = db.user_subscriptions[idx].plan_name.clone();
    let user_id = db.user_subscriptions[idx].user_id.clone();
    if db.user_subscriptions[idx].status == "active" && db.user_subscriptions[idx].expires_at > at {
        db.user_subscriptions[idx].status = "cancelled".into();
        db.user_subscriptions[idx].updated_at = at;
        sync_user_tier(db, &user_id);
        if let Some(user) = &user {
            db.notify(
                &user.id,
                "Subscription cancelled",
                &format!("{plan_name} was cancelled by an administrator."),
                "warning",
            );
        }
        db.audit(
            Some(admin),
            "admin.subscription_cancel",
            "subscription",
            Some(id),
            format!(
                "{plan_name} cancelled for {}",
                user.as_ref().map(|u| u.email.as_str()).unwrap_or(&user_id)
            ),
        );
    } else if db.user_subscriptions[idx].status == "active" {
        db.user_subscriptions[idx].status = "expired".into();
        db.user_subscriptions[idx].updated_at = at;
        sync_user_tier(db, &user_id);
        db.audit(
            Some(admin),
            "admin.subscription_cancel",
            "subscription",
            Some(id),
            format!("{plan_name} already expired"),
        );
    }
    Ok(subscription_json(
        &db.user_subscriptions[idx].clone(),
        user.as_ref(),
    ))
}

fn validate_message_body(raw: &str) -> Result<String, ApiErr> {
    let text = raw.trim().to_string();
    let len = text.chars().count();
    if len < 1 || len > 2000 {
        return Err(bad("message body must be 1-2000 characters"));
    }
    Ok(text)
}

fn create_message_db(
    db: &mut Db,
    user_id: &str,
    sender: &str,
    sender_id: &str,
    body: String,
) -> SupportMessage {
    let message = SupportMessage {
        id: new_id(),
        user_id: user_id.to_string(),
        sender: sender.to_string(),
        sender_id: Some(sender_id.to_string()),
        body,
        read_by_user: sender == "user",
        read_by_admin: sender == "admin",
        created_at: now(),
    };
    db.messages.push(message.clone());
    message
}

fn thread_messages(db: &Db, user_id: &str) -> Vec<SupportMessage> {
    let mut items: Vec<SupportMessage> = db
        .messages
        .iter()
        .filter(|m| m.user_id == user_id)
        .cloned()
        .collect();
    items.sort_by_key(|m| m.created_at);
    items
}

fn admin_message_user_summary(user: &UserRecord) -> Value {
    json!({
        "ip": user.last_seen_ip.clone().or_else(|| user.last_login_ip.clone()).or_else(|| user.registration_ip.clone()),
        "last_seen_ip": user.last_seen_ip,
        "last_login_ip": user.last_login_ip,
        "registration_ip": user.registration_ip,
        "geo_country": user.geo_country,
        "geo_region": user.geo_region,
        "geo_city": user.geo_city,
        "device": user.last_device,
        "last_device": user.last_device,
    })
}

async fn list_subscription_plans(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult {
    authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    Ok(Json(json!({ "items": sorted_plans(&db, true) })))
}

async fn get_subscription(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone();
    let out = transact(&state, |db| {
        revalidate_user_session(db, &user, session_id.as_deref())?;
        expire_subscriptions(db, Some(&user.id));
        let record = db
            .users
            .iter()
            .find(|u| u.id == user.id)
            .cloned()
            .ok_or_else(|| not_found("user"))?;
        let current = current_subscription(db, &user.id);
        let mut history: Vec<UserSubscription> = db
            .user_subscriptions
            .iter()
            .filter(|s| s.user_id == user.id)
            .cloned()
            .collect();
        history.sort_by_key(|s| std::cmp::Reverse((s.created_at, s.expires_at)));
        let wallet = wallet_json(db, &user.id);
        let balance = wallet["demo_credit_balance"].as_i64().unwrap_or(0);
        Ok::<_, ApiErr>(json!({
            "current": current.as_ref().map(|s| subscription_json(s, None)),
            "history": history.iter().map(|s| subscription_json(s, None)).collect::<Vec<_>>(),
            "balance": balance,
            "demo_credit_balance": balance,
            "wallet": wallet,
            "subscription_tier": record.subscription_tier,
            "subscription_expires_at": record.subscription_expires_at,
        }))
    })?;
    Ok(Json(out))
}

#[derive(Deserialize)]
struct PurchaseBody {
    plan_id: String,
}

async fn purchase_subscription(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PurchaseBody>,
) -> ApiResult {
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone();
    maintenance_block(&state, &user)?;
    if body.plan_id.trim().is_empty() {
        return Err(bad("plan_id is required"));
    }
    if !state.rate_ok(&[(&format!("subscription-purchase:{}", user.id), 20)]) {
        return Err(rate_limited());
    }
    let key = idempotency_key(&headers);
    let response = transact(&state, |db| {
        revalidate_user_session(db, &user, session_id.as_deref())?;
        purchase_subscription_db(db, &user, body.plan_id.trim(), key.as_deref())
    })?;
    state.emit("subscriptions");
    Ok(Json(response))
}

#[derive(Deserialize)]
struct MessageBody {
    body: String,
}

async fn list_messages(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let user = authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    let unread = db
        .messages
        .iter()
        .filter(|m| m.user_id == user.id && m.sender == "admin" && !m.read_by_user)
        .count();
    Ok(Json(json!({
        "items": thread_messages(&db, &user.id),
        "unread": unread,
        "unread_count": unread,
    })))
}

async fn create_message(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    Json(body): Json<MessageBody>,
) -> ApiResult {
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone();
    let text = validate_message_body(&body.body)?;
    let ip = client_ip(&state, &headers, &connect);
    if !state.rate_ok(&[
        (&format!("message:{}", user.id), 20),
        (&format!("message-ip:{ip}"), 60),
    ]) {
        return Err(rate_limited());
    }
    let message = transact(&state, |db| {
        revalidate_user_session(db, &user, session_id.as_deref())?;
        Ok::<_, ApiErr>(create_message_db(db, &user.id, "user", &user.id, text))
    })?;
    state.emit("messages");
    Ok(Json(json!({ "message": message })))
}

async fn mark_messages_read(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone();
    transact(&state, |db| {
        revalidate_user_session(db, &user, session_id.as_deref())?;
        for message in db
            .messages
            .iter_mut()
            .filter(|m| m.user_id == user.id && m.sender == "admin")
        {
            message.read_by_user = true;
        }
        Ok::<(), ApiErr>(())
    })?;
    Ok(Json(json!({ "ok": true, "unread": 0, "unread_count": 0 })))
}

/* ---- admin: subscription plans / subscriptions / messages ---- */

async fn admin_list_subscription_plans(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult {
    require_admin(&state, &headers).await?;
    let db = state.store.read_db();
    Ok(Json(json!({ "items": sorted_plans(&db, false) })))
}

async fn admin_create_subscription_plan(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PlanBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let plan = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        let max_sort = db.plans.iter().map(|p| p.sort_order).max().unwrap_or(0);
        let candidate = apply_plan_body(
            SubscriptionPlan {
                id: new_id(),
                name: String::new(),
                tier: "pro".into(),
                duration_days: 30,
                price_amount: "0".into(),
                price_currency: "USDT".into(),
                description: String::new(),
                active: true,
                price_credits: 0,
                credits_included: 0,
                features_text: String::new(),
                popular: false,
                sort_order: max_sort + 1,
            },
            &body,
            true,
        )?;
        db.plans.push(candidate.clone());
        db.audit(
            Some(&admin),
            "admin.subscription_plan_create",
            "subscription_plan",
            Some(&candidate.id),
            format!(
                "{} {} days {} credits",
                candidate.name, candidate.duration_days, candidate.price_credits
            ),
        );
        Ok(candidate)
    })?;
    state.emit("plans");
    Ok(Json(json!({ "plan": plan })))
}

async fn admin_update_subscription_plan(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<PlanBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let plan = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        let idx = db
            .plans
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| not_found("plan"))?;
        let candidate = apply_plan_body(db.plans[idx].clone(), &body, false)?;
        db.plans[idx] = candidate.clone();
        db.audit(
            Some(&admin),
            "admin.subscription_plan_update",
            "subscription_plan",
            Some(&id),
            format!(
                "{} {} days {} credits active={}",
                candidate.name, candidate.duration_days, candidate.price_credits, candidate.active
            ),
        );
        Ok(candidate)
    })?;
    state.emit("plans");
    Ok(Json(json!({ "plan": plan })))
}

/// Hard-delete a plan with no subscriptions; a plan with subscription
/// history is disabled instead so history stays meaningful.
async fn admin_delete_subscription_plan(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let result = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        let idx = db
            .plans
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| not_found("plan"))?;
        let subs = db
            .user_subscriptions
            .iter()
            .filter(|s| s.plan_id.as_deref() == Some(id.as_str()))
            .count();
        if subs > 0 {
            db.plans[idx].active = false;
            let plan = db.plans[idx].clone();
            db.audit(
                Some(&admin),
                "admin.subscription_plan_delete",
                "subscription_plan",
                Some(&id),
                format!("{} disabled (has {subs} subscriptions)", plan.name),
            );
            Ok(json!({ "ok": true, "deleted": false, "disabled": true, "plan": plan }))
        } else {
            let plan = db.plans.remove(idx);
            db.audit(
                Some(&admin),
                "admin.subscription_plan_delete",
                "subscription_plan",
                Some(&id),
                format!("{} deleted", plan.name),
            );
            Ok(json!({ "ok": true, "deleted": true, "disabled": false }))
        }
    })?;
    state.emit("plans");
    Ok(Json(result))
}

async fn admin_list_subscriptions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    require_admin(&state, &headers).await?;
    let items = transact(&state, |db| {
        expire_subscriptions(db, None);
        let mut subs: Vec<UserSubscription> = db
            .user_subscriptions
            .iter()
            .filter(|s| {
                q.status
                    .as_deref()
                    .map(|status| s.computed_status(now()) == status)
                    .unwrap_or(true)
            })
            .filter(|s| {
                q.user_id
                    .as_deref()
                    .map(|user_id| s.user_id == user_id)
                    .unwrap_or(true)
            })
            .cloned()
            .collect();
        subs.sort_by_key(|s| std::cmp::Reverse((s.created_at, s.expires_at)));
        let items: Vec<Value> = subs
            .iter()
            .filter_map(|s| {
                let user = db.users.iter().find(|u| u.id == s.user_id);
                let haystack = format!(
                    "{} {} {}",
                    s.plan_name,
                    user.map(|u| u.full_name.as_str()).unwrap_or(""),
                    user.map(|u| u.email.as_str()).unwrap_or("")
                );
                if q.matches(&haystack) {
                    Some(subscription_json(s, user))
                } else {
                    None
                }
            })
            .collect();
        Ok::<_, ApiErr>(items)
    })?;
    Ok(Json(paginate(items, q.page(), q.page_size())))
}

#[derive(Deserialize)]
struct AssignSubscriptionBody {
    user_id: String,
    plan_id: String,
}

async fn admin_assign_subscription(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<AssignSubscriptionBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    if body.user_id.trim().is_empty() || body.plan_id.trim().is_empty() {
        return Err(bad("user_id and plan_id are required"));
    }
    let sub = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        assign_subscription_db(db, &admin, body.user_id.trim(), body.plan_id.trim())
    })?;
    state.emit("subscriptions");
    Ok(Json(json!({ "subscription": sub })))
}

#[derive(Deserialize)]
struct ExtendSubscriptionBody {
    days: i64,
}

async fn admin_extend_subscription(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<ExtendSubscriptionBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let sub = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        extend_subscription_db(db, &admin, &id, body.days)
    })?;
    state.emit("subscriptions");
    Ok(Json(json!({ "subscription": sub })))
}

async fn admin_cancel_subscription(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let sub = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        cancel_subscription_db(db, &admin, &id)
    })?;
    state.emit("subscriptions");
    Ok(Json(json!({ "subscription": sub })))
}

async fn admin_list_messages(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    require_admin(&state, &headers).await?;
    let db = state.store.read_db();
    let mut user_ids: Vec<String> = Vec::new();
    for message in &db.messages {
        if !user_ids.contains(&message.user_id) {
            user_ids.push(message.user_id.clone());
        }
    }
    let mut items: Vec<Value> = Vec::new();
    for user_id in user_ids {
        let Some(user) = db.users.iter().find(|u| u.id == user_id) else {
            continue;
        };
        let thread = thread_messages(&db, &user_id);
        let Some(last) = thread.last() else { continue };
        let unread_admin = thread
            .iter()
            .filter(|m| m.sender == "user" && !m.read_by_admin)
            .count();
        let mut item = json!({
            "user_id": user.id,
            "user_name": user.full_name,
            "user_email": user.email,
            "full_name": user.full_name,
            "email": user.email,
            "subscription_tier": user.subscription_tier,
            "last_message": last.body,
            "last_body": last.body,
            "last_sender": last.sender,
            "last_message_at": last.created_at,
            "last_at": last.created_at,
            "unread_admin": unread_admin,
            "unread": unread_admin,
            "total_messages": thread.len(),
        });
        if let (Some(obj), Value::Object(summary)) =
            (item.as_object_mut(), admin_message_user_summary(user))
        {
            obj.extend(summary);
        }
        items.push(item);
    }
    items.sort_by(|a, b| {
        b["last_message_at"]
            .as_str()
            .cmp(&a["last_message_at"].as_str())
    });
    let total = items.len();
    Ok(Json(json!({ "items": items, "total": total })))
}

async fn admin_message_thread(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
) -> ApiResult {
    require_admin(&state, &headers).await?;
    let db = state.store.read_db();
    let user = db
        .users
        .iter()
        .find(|u| u.id == user_id)
        .cloned()
        .ok_or_else(|| not_found("user"))?;
    let items = thread_messages(&db, &user_id);
    let unread_admin = items
        .iter()
        .filter(|m| m.sender == "user" && !m.read_by_admin)
        .count();
    let mut user_json = serde_json::to_value(PublicUser::admin_from(&user)).unwrap_or(Value::Null);
    if let (Some(obj), Value::Object(summary)) =
        (user_json.as_object_mut(), admin_message_user_summary(&user))
    {
        obj.extend(summary);
    }
    Ok(Json(json!({
        "user": user_json,
        "items": items,
        "unread_admin": unread_admin,
        "unread": unread_admin,
    })))
}

async fn admin_reply_message(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
    Json(body): Json<MessageBody>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    let text = validate_message_body(&body.body)?;
    let message = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, false)?;
        let user = db
            .users
            .iter()
            .find(|u| u.id == user_id)
            .cloned()
            .ok_or_else(|| not_found("user"))?;
        let message = create_message_db(db, &user_id, "admin", &admin.id, text.clone());
        db.notify(&user_id, "New message from support", &text, "info");
        db.audit(
            Some(&admin),
            "admin.message_reply",
            "message",
            Some(&message.id),
            format!("support reply to {}", user.email),
        );
        Ok(message)
    })?;
    state.emit("messages");
    Ok(Json(json!({ "message": message })))
}

async fn admin_mark_messages_read(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(user_id): Path<String>,
) -> ApiResult {
    let admin = require_admin(&state, &headers).await?;
    let _ = &admin;
    transact(&state, |db| {
        revalidate_actor(db, &admin, false)?;
        if !db.users.iter().any(|u| u.id == user_id) {
            return Err(not_found("user"));
        }
        for message in db
            .messages
            .iter_mut()
            .filter(|m| m.user_id == user_id && m.sender == "user")
        {
            message.read_by_admin = true;
        }
        Ok::<(), ApiErr>(())
    })?;
    Ok(Json(json!({ "ok": true, "unread_admin": 0, "unread": 0 })))
}

async fn admin_audit_logs(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult {
    require_admin(&state, &headers).await?;
    let db = state.store.read_db();
    let mut items: Vec<AuditLogEntry> = db
        .audit_logs
        .iter()
        .filter(|e| {
            q.matches(&format!(
                "{} {} {} {}",
                e.action,
                e.target_type,
                e.actor_email.clone().unwrap_or_default(),
                e.detail
            ))
        })
        .cloned()
        .collect();
    items.sort_by_key(|x| std::cmp::Reverse(x.created_at));
    Ok(Json(paginate(items, q.page(), q.page_size())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str, email: &str, provider: &str, subject: Option<&str>) -> UserRecord {
        UserRecord {
            id: id.into(),
            email: email.into(),
            full_name: "T".into(),
            role: Role::User,
            status: "active".into(),
            email_verified: true,
            auth_provider: provider.into(),
            password_hash: None,
            firebase_subject: subject.map(str::to_string),
            google_subject: None,
            avatar_url: None,
            google_linked_at: None,
            last_google_login_at: None,
            google_identity_json: None,
            google_login_count: 0,
            auth_version: 0,
            subscription_tier: "free".into(),
            subscription_expires_at: None,
            is_demonstration_account: false,
            created_at: now(),
            last_login_at: None,
            registration_ip: None,
            last_login_ip: None,
            last_seen_ip: None,
            last_seen_at: None,
            last_device: None,
            last_device_at: None,
            geo_country: None,
            geo_region: None,
            geo_city: None,
            geo_ip: None,
        }
    }

    #[test]
    fn test_payments_and_secret_fail_closed() {
        assert!(test_payments_enabled(Some("development"), Some("1")));
        assert!(test_payments_enabled(Some("test"), Some("1")));
        for env in [
            None,
            Some(""),
            Some("production"),
            Some("staging"),
            Some("local"),
        ] {
            assert!(!test_payments_enabled(env, Some("1")), "{env:?}");
        }
        for opt in [None, Some(""), Some("0"), Some("true"), Some("yes")] {
            assert!(!test_payments_enabled(Some("development"), opt), "{opt:?}");
        }
        assert_eq!(parse_webhook_secret(None), None);
        assert_eq!(parse_webhook_secret(Some("")), None);
        assert_eq!(parse_webhook_secret(Some("   ")), None);
        assert_eq!(
            parse_webhook_secret(Some(" s3cret ")).as_deref(),
            Some("s3cret")
        );
    }

    #[test]
    fn google_identity_requires_google_verified_email() {
        let ok = json!({
            "id": "sb-1", "email": "Person@Example.com",
            "email_confirmed_at": "2026-12-23T00:00:00Z",
            "app_metadata": {"provider": "google", "providers": ["google"]},
            "user_metadata": {"full_name": "Person Name", "given_name": "Person", "family_name": "Name", "locale": "en", "email_verified": true},
            "identities": [{"provider": "google", "id": "g-1",
                "identity_data": {"sub": "g-1", "email": "person@example.com", "email_verified": true}}]
        });
        let (subject, email, name, avatar, identity_json) = google_identity(&ok).unwrap();
        assert_eq!(avatar, None);
        let identity: Value = serde_json::from_str(&identity_json).unwrap();
        assert_eq!(identity["given_name"], "Person");
        assert_eq!(identity["family_name"], "Name");
        assert_eq!(identity["locale"], "en");
        assert_eq!(identity["supabase_user_id"], "sb-1");
        assert!(identity.get("hd").is_none());
        assert_eq!(subject, "g-1");
        assert_eq!(email, "person@example.com");
        assert_eq!(name, "Person Name");
        // Unverified email rejected.
        let mut unverified = ok.clone();
        unverified["email_confirmed_at"] = Value::Null;
        unverified["user_metadata"]["email_verified"] = json!(false);
        unverified["identities"][0]["identity_data"]["email_verified"] = json!(false);
        assert!(google_identity(&unverified).is_err());
        // Non-Google provider rejected even with verified email.
        let mut email_provider = ok.clone();
        email_provider["app_metadata"] = json!({"provider": "email", "providers": ["email"]});
        email_provider["identities"] = json!([]);
        assert!(google_identity(&email_provider).is_err());
        // Missing identity falls back to namespaced Supabase user id.
        let mut no_identity = ok.clone();
        no_identity["identities"] = json!([]);
        assert_eq!(google_identity(&no_identity).unwrap().0, "supabase:sb-1");
    }

    #[test]
    fn admin_google_decision_single_allowlisted_super_admin() {
        let allow = "roventistechnologies@gmail.com";
        let super_admin = (Role::SuperAdmin, "active", None);
        // The one allowlisted Gmail mapped to the super_admin: allowed,
        // unbound or bound to the same Google subject.
        assert!(admin_google_decision(allow, allow, Some((&super_admin.0, super_admin.1, super_admin.2)), "g-1").is_ok());
        assert!(admin_google_decision(allow, allow, Some((&Role::SuperAdmin, "active", Some("g-1"))), "g-1").is_ok());
        // Any other Google account: refused even if it were a super_admin.
        assert_eq!(
            admin_google_decision("other@gmail.com", allow, Some((&Role::SuperAdmin, "active", None)), "g-2"),
            Err("email_not_allowlisted")
        );
        // Allowlisted email but no such account / not super / suspended /
        // bound to a different Google subject: all refused, no creation.
        assert_eq!(admin_google_decision(allow, allow, None, "g-1"), Err("missing_super_admin"));
        assert_eq!(
            admin_google_decision(allow, allow, Some((&Role::Admin, "active", None)), "g-1"),
            Err("not_super_admin")
        );
        assert_eq!(
            admin_google_decision(allow, allow, Some((&Role::User, "active", None)), "g-1"),
            Err("not_super_admin")
        );
        assert_eq!(
            admin_google_decision(allow, allow, Some((&Role::SuperAdmin, "suspended", None)), "g-1"),
            Err("suspended")
        );
        assert_eq!(
            admin_google_decision(allow, allow, Some((&Role::SuperAdmin, "active", Some("g-other"))), "g-1"),
            Err("google_subject_mismatch")
        );
    }

    #[test]
    fn firebase_binding_by_subject_never_email() {
        let local_admin = record("u-admin", "admin@example.com", "local", None);
        let bound = record("u-fb", "fb@example.com", "firebase", Some("uid-1"));
        let legacy = record("uid-legacy", "legacy@example.com", "firebase", None);
        let users = vec![local_admin, bound, legacy];
        // Same subject signs in even if email changed.
        assert_eq!(
            resolve_firebase_binding(&users, "uid-1", "new@example.com"),
            FirebaseBinding::Existing("u-fb".into())
        );
        // Legacy profile (id == subject) binds.
        assert_eq!(
            resolve_firebase_binding(&users, "uid-legacy", "legacy@example.com"),
            FirebaseBinding::Existing("uid-legacy".into())
        );
        // Different subject with an existing (admin) email: conflict, no takeover.
        assert_eq!(
            resolve_firebase_binding(&users, "uid-attacker", "admin@example.com"),
            FirebaseBinding::Conflict
        );
        // Different subject with a bound account's email: conflict.
        assert_eq!(
            resolve_firebase_binding(&users, "uid-2", "fb@example.com"),
            FirebaseBinding::Conflict
        );
        // Fresh subject + fresh email creates.
        assert_eq!(
            resolve_firebase_binding(&users, "uid-3", "fresh@example.com"),
            FirebaseBinding::Create
        );
    }

    fn actor(id: &str, role: Role) -> UserRecord {
        let mut u = record(id, &format!("{id}@example.com"), "local", None);
        u.role = role;
        u
    }

    #[test]
    fn rbac_user_update_matrix() {
        let admin = actor("a1", Role::Admin);
        let super_admin = actor("s1", Role::SuperAdmin);
        let user = actor("u1", Role::User);
        let other_admin = actor("a2", Role::Admin);
        let other_super = actor("s2", Role::SuperAdmin);
        let suspended = Some("suspended");
        // Admin may suspend/reactivate ordinary users only.
        assert!(authorize_user_update(&admin, &user, None, suspended, 1).is_ok());
        assert!(authorize_user_update(&admin, &other_admin, None, suspended, 1).is_err());
        assert!(authorize_user_update(&admin, &other_super, None, suspended, 2).is_err());
        // Admin can never change roles (grant or demote).
        assert!(authorize_user_update(&admin, &user, Some(&Role::Admin), None, 1).is_err());
        assert!(authorize_user_update(&admin, &other_admin, Some(&Role::User), None, 1).is_err());
        assert!(authorize_user_update(&admin, &user, Some(&Role::SuperAdmin), None, 1).is_err());
        // Super can do all of the above on others.
        assert!(
            authorize_user_update(&super_admin, &user, Some(&Role::SuperAdmin), None, 1).is_ok()
        );
        assert!(
            authorize_user_update(&super_admin, &other_admin, Some(&Role::User), suspended, 1)
                .is_ok()
        );
        assert!(
            authorize_user_update(&super_admin, &other_super, Some(&Role::Admin), None, 2).is_ok()
        );
        // Nobody changes their own role/status; no-op same values allowed.
        assert!(
            authorize_user_update(&super_admin, &super_admin, Some(&Role::User), None, 2).is_err()
        );
        assert!(authorize_user_update(&super_admin, &super_admin, None, suspended, 2).is_err());
        assert!(authorize_user_update(&admin, &admin, None, suspended, 1).is_err());
        assert!(authorize_user_update(
            &super_admin,
            &super_admin,
            Some(&Role::SuperAdmin),
            Some("active"),
            1
        )
        .is_ok());
        // Last super_admin protected even from another super (count==1
        // means target is the only one).
        assert!(
            authorize_user_update(&super_admin, &other_super, Some(&Role::User), None, 1).is_err()
        );
        assert!(authorize_user_update(&super_admin, &other_super, None, suspended, 1).is_err());
    }

    #[test]
    fn user_delete_plain_user_only() {
        let admin = actor("a1", Role::Admin);
        let super_admin = actor("s1", Role::SuperAdmin);
        let user = actor("u1", Role::User);
        let other_admin = actor("a2", Role::Admin);
        let other_super = actor("s2", Role::SuperAdmin);
        // Plain user: deletable by admin and super-admin.
        assert!(authorize_user_delete(&admin, &user).is_ok());
        assert!(authorize_user_delete(&super_admin, &user).is_ok());
        // Admin/super-admin targets: never deletable, whoever asks.
        assert!(authorize_user_delete(&admin, &other_admin).is_err());
        assert!(authorize_user_delete(&super_admin, &other_admin).is_err());
        assert!(authorize_user_delete(&super_admin, &other_super).is_err());
        assert!(authorize_user_delete(&admin, &super_admin).is_err());
        // Self-delete: never.
        assert!(authorize_user_delete(&admin, &admin).is_err());
        assert!(authorize_user_delete(&super_admin, &super_admin).is_err());
    }

    fn product() -> Product {
        Product {
            id: "p1".into(),
            name: "Starter".into(),
            network: "trc20".into(),
            simulated_usdt_amount: 1000.0,
            demo_credit_cost: 60,
            price_90_credits: 60,
            price_180_credits: 100,
            description: "d".into(),
            icon: "zap".into(),
            active: true,
            sort_order: 1,
            created_at: now(),
            updated_at: now(),
        }
    }

    #[test]
    fn patch_validation_rejects_non_finite_and_out_of_range() {
        assert!(validate_product(&product()).is_ok());
        for amount in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            0.0,
            -1.0,
            1_000_000_001.0,
        ] {
            let mut c = product();
            c.simulated_usdt_amount = amount;
            assert!(validate_product(&c).is_err(), "{amount}");
        }
        let mut c = product();
        c.demo_credit_cost = -1;
        assert!(validate_product(&c).is_err());
        c = product();
        c.demo_credit_cost = 1_000_001;
        assert!(validate_product(&c).is_err());
        c = product();
        c.sort_order = 100_001;
        assert!(validate_product(&c).is_err());
        c = product();
        c.network = "btc".into();
        assert!(validate_product(&c).is_err());
        c = product();
        c.name = "ab".into();
        assert!(validate_product(&c).is_err());
        // Plan price: stringly-typed, NaN/inf spellings must not slip in.
        let plan = |price: &str| SubscriptionPlan {
            id: "plan1".into(),
            name: "Pro".into(),
            tier: "pro".into(),
            duration_days: 30,
            price_amount: price.into(),
            price_currency: "USD".into(),
            description: String::new(),
            active: true,
            price_credits: 10,
            credits_included: 0,
            features_text: String::new(),
            popular: false,
            sort_order: 0,
        };
        // A zero price is a deliberately free plan (admin-created).
        assert!(validate_plan(&plan("0")).is_ok());
        assert!(validate_plan(&plan("9.99")).is_ok());
        for price in ["NaN", "inf", "-inf", "-1", "1000001", "abc", ""] {
            assert!(validate_plan(&plan(price)).is_err(), "{price}");
        }
        let mut with_features = plan("10");
        with_features.features_text = "Fast support\nBonus credits".into();
        assert!(validate_plan(&with_features).is_ok());
        with_features.features_text = "x".repeat(101);
        assert!(validate_plan(&with_features).is_err());
        with_features.features_text = (0..21).map(|_| "x").collect::<Vec<_>>().join("\n");
        assert!(validate_plan(&with_features).is_err());
        // Settings / announcement bounds.
        let settings = SystemSettings {
            app_name: "TETHERLAB".into(),
            maintenance_mode: false,
            maintenance_message: String::new(),
            announcement_banner: String::new(),
            feature_flags: FeatureFlags {
                simulator_enabled: true,
                testnet_mode_visible: true,
                crypto_payments_enabled: false,
                credit_requests_enabled: true,
                registrations_open: true,
            },
            payment_wallet_address: String::new(),
            payment_wallet_network: String::new(),
            version: "1".into(),
            updated_at: now(),
        };
        assert!(validate_settings(&settings).is_ok());
        let mut bad_settings = settings.clone();
        bad_settings.app_name = "  ".into();
        assert!(validate_settings(&bad_settings).is_err());
        bad_settings = settings;
        bad_settings.announcement_banner = "x".repeat(501);
        assert!(validate_settings(&bad_settings).is_err());
        let announcement = Announcement {
            id: "a1".into(),
            title: "Hello".into(),
            body: "World".into(),
            active: true,
            starts_at: None,
            ends_at: None,
            created_at: now(),
            updated_at: now(),
        };
        assert!(validate_announcement(&announcement).is_ok());
        let mut bad_announcement = announcement;
        bad_announcement.title = "x".repeat(201);
        assert!(validate_announcement(&bad_announcement).is_err());
    }

    #[test]
    fn session_creation_stores_hash_only_and_absolute_expiry() {
        let mut db = Db::default();
        let user = actor("u1", Role::User);
        let issued = create_session(&mut db, &user, ClientType::Browser);
        assert_eq!(db.sessions.len(), 1);
        let session = &db.sessions[0];
        assert_eq!(
            session.refresh_hash,
            hash_opaque_token(&issued.refresh_token)
        );
        assert_ne!(session.refresh_hash, issued.refresh_token);
        assert_eq!(
            (session.expires_at - session.created_at).num_seconds(),
            SESSION_TTL_SECS
        );
        assert_eq!(session.client_type, "browser");
        assert!(session.previous_refresh_hashes.is_empty());
        assert!(session.last_rotated_at.is_none());
        let mut db = Db::default();
        let _ = create_session(&mut db, &user, ClientType::AdminBrowser);
        assert_eq!(db.sessions[0].client_type, "admin-browser");
        // Serialized store never contains the plaintext refresh token.
        let text = serde_json::to_string(&db).unwrap();
        assert!(!text.contains(&issued.refresh_token));
    }

    #[test]
    fn reset_record_hash_and_expiry_shape() {
        let token = random_opaque_token();
        let created = now();
        let reset = PasswordResetRecord {
            id: new_id(),
            user_id: "u1".into(),
            token_hash: hash_opaque_token(&token),
            expires_at: created + Duration::minutes(30),
            used_at: None,
            created_at: created,
        };
        assert_ne!(reset.token_hash, token);
        assert_eq!((reset.expires_at - reset.created_at).num_minutes(), 30);
        let text = serde_json::to_string(&reset).unwrap();
        assert!(!text.contains(&token));
    }

    #[test]
    fn cookie_parsing_and_csrf_checks() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            "other=1; tetherlab_refresh=abc123; x=y".parse().unwrap(),
        );
        assert_eq!(
            cookie_value(&headers, REFRESH_COOKIE_NAME).as_deref(),
            Some("abc123")
        );
        assert_eq!(cookie_value(&HeaderMap::new(), REFRESH_COOKIE_NAME), None);
        assert_eq!(cookie_value(&headers, ADMIN_REFRESH_COOKIE_NAME), None);
    }

    fn headers_with(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for (name, value) in pairs {
            headers.insert(
                axum::http::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                value.parse().unwrap(),
            );
        }
        headers
    }

    #[test]
    fn cookie_selection_per_app() {
        let both = "tetherlab_refresh=desktop-tok; tetherlab_admin_refresh=admin-tok";
        // Header selects explicitly when both cookies are present.
        let sel = select_refresh_cookie(&headers_with(&[
            ("cookie", both),
            ("x-tetherlab-app", "admin"),
        ]))
        .unwrap();
        assert_eq!(sel.name, Some(ADMIN_REFRESH_COOKIE_NAME));
        assert_eq!(sel.value.as_deref(), Some("admin-tok"));
        assert!(!sel.ambiguous);
        let sel = select_refresh_cookie(&headers_with(&[
            ("cookie", both),
            ("x-tetherlab-app", "desktop"),
        ]))
        .unwrap();
        assert_eq!(sel.name, Some(REFRESH_COOKIE_NAME));
        assert_eq!(sel.value.as_deref(), Some("desktop-tok"));
        // Both present, no header: ambiguous, never guessed.
        let sel = select_refresh_cookie(&headers_with(&[("cookie", both)])).unwrap();
        assert!(sel.ambiguous);
        assert_eq!(sel.name, None);
        assert_eq!(sel.value, None);
        assert!(sel.any_present);
        // Single cookie present: selected without a header.
        let sel = select_refresh_cookie(&headers_with(&[("cookie", "tetherlab_admin_refresh=a")]))
            .unwrap();
        assert_eq!(sel.name, Some(ADMIN_REFRESH_COOKIE_NAME));
        assert_eq!(sel.value.as_deref(), Some("a"));
        let sel =
            select_refresh_cookie(&headers_with(&[("cookie", "tetherlab_refresh=d")])).unwrap();
        assert_eq!(sel.name, Some(REFRESH_COOKIE_NAME));
        // Header selects the cookie to clear even when it is absent.
        let sel = select_refresh_cookie(&headers_with(&[("x-tetherlab-app", "admin")])).unwrap();
        assert_eq!(sel.name, Some(ADMIN_REFRESH_COOKIE_NAME));
        assert_eq!(sel.value, None);
        assert!(!sel.any_present);
        // No header, no cookie.
        let sel = select_refresh_cookie(&HeaderMap::new()).unwrap();
        assert_eq!(sel.name, None);
        assert!(!sel.ambiguous);
        assert!(!sel.any_present);
        // Unknown app header fails closed.
        assert!(select_refresh_cookie(&headers_with(&[("x-tetherlab-app", "mobile")])).is_err());
    }

    #[test]
    fn forwarded_for_uses_last_validated_entry() {
        assert_eq!(
            forwarded_for_ip("1.2.3.4, 5.6.7.8").as_deref(),
            Some("5.6.7.8")
        );
        assert_eq!(forwarded_for_ip("1.2.3.4").as_deref(), Some("1.2.3.4"));
        assert_eq!(
            forwarded_for_ip("  2001:db8::1 ").as_deref(),
            Some("2001:db8::1")
        );
        // Invalid last entry: no fallback to the spoofable first entry.
        assert_eq!(forwarded_for_ip("1.2.3.4, not-an-ip"), None);
        assert_eq!(forwarded_for_ip(""), None);
        assert_eq!(forwarded_for_ip("1.2.3.4,"), None);
    }

    #[test]
    fn native_client_type_rejected_from_browser_origin() {
        let browser = headers_with(&[("origin", "https://app.example.com")]);
        assert!(validate_client_type_origin(ClientType::Native, &browser).is_err());
        assert!(validate_client_type_origin(ClientType::Tauri, &browser).is_err());
        let browser_http = headers_with(&[("origin", "http://localhost:5173")]);
        assert!(validate_client_type_origin(ClientType::Native, &browser_http).is_err());
        // Cookie client types are exactly what browsers should use.
        assert!(validate_client_type_origin(ClientType::Browser, &browser).is_ok());
        assert!(validate_client_type_origin(ClientType::AdminBrowser, &browser).is_ok());
        // Tauri webview origins are allowed for tauri/native.
        for origin in [
            "tauri://localhost",
            "http://tauri.localhost",
            "https://tauri.localhost",
        ] {
            let h = headers_with(&[("origin", origin)]);
            assert!(
                validate_client_type_origin(ClientType::Tauri, &h).is_ok(),
                "{origin}"
            );
            assert!(!origin_is_browser(origin), "{origin}");
        }
        // No Origin (native app) is fine.
        assert!(validate_client_type_origin(ClientType::Native, &HeaderMap::new()).is_ok());
        assert!(origin_is_browser("https://evil.example.com"));
        assert!(!origin_is_browser("null"));
    }

    fn session_record(user_id: &str, refresh_hash: &str) -> SessionRecord {
        let created = now();
        SessionRecord {
            id: format!("sess-{user_id}"),
            user_id: user_id.into(),
            refresh_hash: refresh_hash.into(),
            previous_refresh_hashes: Vec::new(),
            auth_version: 0,
            client_type: "browser".into(),
            last_rotated_at: None,
            created_at: created,
            expires_at: created + Duration::hours(12),
            last_used_at: created,
            revoked_at: None,
        }
    }

    #[test]
    fn refresh_grace_window_boundaries() {
        let at = now();
        assert!(refresh_reuse_within_grace(Some(at), at));
        assert!(refresh_reuse_within_grace(
            Some(at - Duration::seconds(10)),
            at
        ));
        assert!(!refresh_reuse_within_grace(
            Some(at - Duration::seconds(11)),
            at
        ));
        assert!(!refresh_reuse_within_grace(None, at));
    }

    #[test]
    fn grace_conflict_only_for_immediately_previous_live_token() {
        let at = now();
        let mut db = Db::default();
        db.users.push(actor("u1", Role::User));
        let mut session = session_record("u1", "current-hash");
        session.previous_refresh_hashes = vec!["older-hash".into(), "prev-hash".into()];
        session.last_rotated_at = Some(at - Duration::seconds(5));
        db.sessions.push(session);
        // Immediately previous token within grace: conflict, no revoke.
        assert!(is_grace_conflict(&db, "prev-hash", at));
        // Older rotated-out token: not grace, even inside the window.
        assert!(!is_grace_conflict(&db, "older-hash", at));
        // Current token is not a conflict.
        assert!(!is_grace_conflict(&db, "current-hash", at));
        // After the grace window the same token is reuse.
        assert!(!is_grace_conflict(
            &db,
            "prev-hash",
            at + Duration::seconds(6)
        ));
        // Revoked session: no grace.
        db.sessions[0].revoked_at = Some(at);
        assert!(!is_grace_conflict(&db, "prev-hash", at));
        db.sessions[0].revoked_at = None;
        // Suspended user: no grace.
        db.users[0].status = "suspended".into();
        assert!(!is_grace_conflict(&db, "prev-hash", at));
    }

    #[test]
    fn revalidate_actor_against_current_state() {
        let mut db = Db::default();
        let admin = actor("a1", Role::Admin);
        let super_admin = actor("s1", Role::SuperAdmin);
        db.users.push(admin.clone());
        db.users.push(super_admin.clone());
        assert!(revalidate_actor(&db, &admin, false).is_ok());
        assert!(revalidate_actor(&db, &super_admin, true).is_ok());
        // Plain admin is not sufficient where super is required.
        assert!(revalidate_actor(&db, &admin, true).is_err());
        // Demoted since authentication.
        db.users[0].role = Role::User;
        assert!(revalidate_actor(&db, &admin, false).is_err());
        db.users[0].role = Role::Admin;
        // Suspended since authentication.
        db.users[0].status = "suspended".into();
        assert!(revalidate_actor(&db, &admin, false).is_err());
        db.users[0].status = "active".into();
        // auth_version bumped (password/role/status change) since snapshot.
        db.users[0].auth_version += 1;
        assert!(revalidate_actor(&db, &admin, false).is_err());
        db.users[0].auth_version -= 1;
        assert!(revalidate_actor(&db, &admin, false).is_ok());
        // Deleted actor.
        let ghost = actor("ghost", Role::SuperAdmin);
        assert!(revalidate_actor(&db, &ghost, true).is_err());
    }

    #[test]
    fn sse_session_validity_recheck() {
        let mut db = Db::default();
        db.users.push(actor("u1", Role::User));
        db.sessions.push(session_record("u1", "hash"));
        assert!(session_still_valid(&db, "u1", "sess-u1", 0));
        // Revoked.
        db.sessions[0].revoked_at = Some(now());
        assert!(!session_still_valid(&db, "u1", "sess-u1", 0));
        db.sessions[0].revoked_at = None;
        // Expired.
        db.sessions[0].expires_at = now() - Duration::seconds(1);
        assert!(!session_still_valid(&db, "u1", "sess-u1", 0));
        db.sessions[0].expires_at = now() + Duration::hours(1);
        // Suspended / auth_version moved / wrong session / wrong user.
        db.users[0].status = "suspended".into();
        assert!(!session_still_valid(&db, "u1", "sess-u1", 0));
        db.users[0].status = "active".into();
        db.users[0].auth_version = 1;
        assert!(!session_still_valid(&db, "u1", "sess-u1", 0));
        assert!(!session_still_valid(&db, "u1", "sess-other", 1));
        assert!(!session_still_valid(&db, "u2", "sess-u1", 1));
    }

    #[test]
    fn logout_all_refresh_identification() {
        let mut db = Db::default();
        db.users.push(actor("u1", Role::User));
        let mut session = session_record("u1", "current-hash");
        session.previous_refresh_hashes = vec!["prev-hash".into()];
        db.sessions.push(session);
        assert_eq!(
            user_for_refresh_token(&db, "current-hash").map(|u| u.id),
            Some("u1".to_string())
        );
        // Rotated-out, unknown, revoked and expired tokens identify nobody.
        assert!(user_for_refresh_token(&db, "prev-hash").is_none());
        assert!(user_for_refresh_token(&db, "nope").is_none());
        db.sessions[0].revoked_at = Some(now());
        assert!(user_for_refresh_token(&db, "current-hash").is_none());
        db.sessions[0].revoked_at = None;
        db.sessions[0].expires_at = now() - Duration::seconds(1);
        assert!(user_for_refresh_token(&db, "current-hash").is_none());
    }

    #[test]
    fn refresh_delivery_by_client_type() {
        assert_eq!(
            RefreshDelivery::for_client_type(ClientType::Browser),
            RefreshDelivery::Cookie(REFRESH_COOKIE_NAME)
        );
        assert_eq!(
            RefreshDelivery::for_client_type(ClientType::AdminBrowser),
            RefreshDelivery::Cookie(ADMIN_REFRESH_COOKIE_NAME)
        );
        assert_eq!(
            RefreshDelivery::for_client_type(ClientType::Native),
            RefreshDelivery::Body
        );
        assert_eq!(
            RefreshDelivery::for_client_type(ClientType::Tauri),
            RefreshDelivery::Body
        );
    }
    fn payment_db(invoice_status: &str) -> Db {
        let mut db = Db::default();
        db.users.push(actor("u1", Role::User));
        db.plans.push(SubscriptionPlan {
            id: "plan1".into(),
            name: "Pro 30".into(),
            tier: "pro".into(),
            duration_days: 30,
            price_amount: "10".into(),
            price_currency: "USDT".into(),
            description: String::new(),
            active: true,
            price_credits: 10,
            credits_included: 0,
            features_text: String::new(),
            popular: false,
            sort_order: 0,
        });
        db.invoices.push(PaymentInvoice {
            id: "inv1".into(),
            reference: "INV-1".into(),
            user_id: "u1".into(),
            plan_id: "plan1".into(),
            plan_name: "Pro 30".into(),
            network: "trc20".into(),
            currency: "USDT".into(),
            amount: "10".into(),
            status: invoice_status.into(),
            provider: "local_test_double".into(),
            provider_is_test_double: true,
            payment_address: None,
            provider_invoice_id: None,
            verification: "unverified".into(),
            created_at: now(),
            expires_at: now() + Duration::minutes(30),
            paid_at: None,
        });
        db
    }

    fn webhook(status: &str, amount: &str) -> WebhookBody {
        WebhookBody {
            reference: "INV-1".into(),
            status: status.into(),
            amount: amount.into(),
            currency: "USDT".into(),
        }
    }

    #[test]
    fn refund_transitions_revocation_and_repay_closed() {
        let mut db = payment_db("awaiting_payment");
        // Refund of an unpaid invoice is a 409, by admin and by webhook.
        let err = apply_admin_invoice_review(&mut db, 0, "mark_refunded").unwrap_err();
        assert_eq!(err.0, StatusCode::CONFLICT);
        assert!(matches!(
            process_verified_payment_db(&mut db, "local_test_double", &webhook("refunded", "10"))
                .unwrap(),
            PaymentOutcome::Conflict(_)
        ));
        assert_eq!(db.invoices[0].status, "awaiting_payment");
        assert_eq!(db.users[0].subscription_tier, "free");

        // Pay: Pro granted for ~30 days.
        assert!(matches!(
            process_verified_payment_db(&mut db, "local_test_double", &webhook("paid", "10"))
                .unwrap(),
            PaymentOutcome::Ok(_)
        ));
        assert_eq!(db.invoices[0].status, "verified_paid");
        assert_eq!(db.users[0].subscription_tier, "pro");
        let expiry = db.users[0].subscription_expires_at.unwrap();
        assert!((expiry - now()).num_days() >= 29);

        // Correct replay: already processed, no double extension.
        // Wrong-amount replay: mismatch, not already_processed.
        assert!(matches!(
            process_verified_payment_db(&mut db, "local_test_double", &webhook("paid", "10"))
                .unwrap(),
            PaymentOutcome::Ok(_)
        ));
        assert_eq!(db.users[0].subscription_expires_at, Some(expiry));
        assert!(matches!(
            process_verified_payment_db(&mut db, "local_test_double", &webhook("paid", "11"))
                .unwrap(),
            PaymentOutcome::Mismatch
        ));
        assert_eq!(db.users[0].subscription_expires_at, Some(expiry));

        // Rejecting a paid invoice is a 409; refunding revokes to free.
        let err = apply_admin_invoice_review(&mut db, 0, "reject").unwrap_err();
        assert_eq!(err.0, StatusCode::CONFLICT);
        let refunded = apply_admin_invoice_review(&mut db, 0, "mark_refunded").unwrap();
        assert_eq!(refunded.status, "refunded");
        assert_eq!(db.users[0].subscription_tier, "free");
        assert_eq!(db.users[0].subscription_expires_at, None);
        assert!(db
            .notifications
            .iter()
            .any(|n| n.title == "Payment refunded" && n.body.contains("Pro access revoked")));

        // Double-refund and reject-after-refund are 409s.
        for action in ["mark_refunded", "reject"] {
            let err = apply_admin_invoice_review(&mut db, 0, action).unwrap_err();
            assert_eq!(err.0, StatusCode::CONFLICT, "{action}");
        }
        // Repaying a refunded invoice is closed (409), grants nothing,
        // even with a wrong amount (closed is checked first).
        for amount in ["10", "999"] {
            assert!(matches!(
                process_verified_payment_db(&mut db, "local_test_double", &webhook("paid", amount))
                    .unwrap(),
                PaymentOutcome::Closed(_)
            ));
        }
        assert_eq!(db.users[0].subscription_tier, "free");
        assert_eq!(db.invoices[0].status, "refunded");
    }

    #[test]
    fn reject_and_expired_invoice_states() {
        let mut db = payment_db("awaiting_payment");
        let rejected = apply_admin_invoice_review(&mut db, 0, "reject").unwrap();
        assert_eq!(rejected.status, "rejected");
        for action in ["reject", "mark_refunded"] {
            let err = apply_admin_invoice_review(&mut db, 0, action).unwrap_err();
            assert_eq!(err.0, StatusCode::CONFLICT, "{action}");
        }
        assert!(matches!(
            process_verified_payment_db(&mut db, "local_test_double", &webhook("paid", "10"))
                .unwrap(),
            PaymentOutcome::Closed(_)
        ));
        assert_eq!(db.users[0].subscription_tier, "free");

        // Expired (by clock) awaiting invoice: reject 409, paid closed.
        let mut db = payment_db("awaiting_payment");
        db.invoices[0].expires_at = now() - Duration::minutes(1);
        let err = apply_admin_invoice_review(&mut db, 0, "reject").unwrap_err();
        assert_eq!(err.0, StatusCode::CONFLICT);
        assert_eq!(db.invoices[0].status, "expired");
        assert!(matches!(
            process_verified_payment_db(&mut db, "local_test_double", &webhook("paid", "10"))
                .unwrap(),
            PaymentOutcome::Closed(_)
        ));
        assert_eq!(db.users[0].subscription_tier, "free");
    }

    #[test]
    fn webhook_refunded_revokes_entitlement() {
        let mut db = payment_db("awaiting_payment");
        // Second invoice so two purchases stack to ~60 days.
        let mut second = db.invoices[0].clone();
        second.id = "inv2".into();
        second.reference = "INV-2".into();
        db.invoices.push(second);
        for reference in ["INV-1", "INV-2"] {
            let mut payload = webhook("paid", "10");
            payload.reference = reference.into();
            process_verified_payment_db(&mut db, "local_test_double", &payload).unwrap();
        }
        let stacked = db.users[0].subscription_expires_at.unwrap();
        assert!((stacked - now()).num_days() >= 59);

        // Wrong-amount refund webhook revokes nothing.
        assert!(matches!(
            process_verified_payment_db(&mut db, "local_test_double", &webhook("refunded", "11"))
                .unwrap(),
            PaymentOutcome::Mismatch
        ));
        assert_eq!(db.invoices[0].status, "verified_paid");
        assert_eq!(db.users[0].subscription_expires_at, Some(stacked));

        // Refunding one of two: still Pro, expiry reduced by 30 days.
        assert!(matches!(
            process_verified_payment_db(&mut db, "local_test_double", &webhook("refunded", "10"))
                .unwrap(),
            PaymentOutcome::Ok(_)
        ));
        assert_eq!(db.invoices[0].status, "refunded");
        assert_eq!(db.users[0].subscription_tier, "pro");
        assert_eq!(
            db.users[0].subscription_expires_at,
            Some(stacked - Duration::days(30))
        );
        assert!(db.audit_logs.iter().any(|a| a.action == "payment.refunded"));

        // Refunding the second drops the user to free.
        let mut payload = webhook("refunded", "10");
        payload.reference = "INV-2".into();
        process_verified_payment_db(&mut db, "local_test_double", &payload).unwrap();
        assert_eq!(db.users[0].subscription_tier, "free");
        assert_eq!(db.users[0].subscription_expires_at, None);
    }

    #[test]
    fn plan_usdt_currency_and_positive_price() {
        let plan = |price: &str, currency: &str| SubscriptionPlan {
            id: "plan1".into(),
            name: "Pro".into(),
            tier: "pro".into(),
            duration_days: 30,
            price_amount: price.into(),
            price_currency: currency.into(),
            description: String::new(),
            active: true,
            price_credits: 10,
            credits_included: 0,
            features_text: String::new(),
            popular: false,
            sort_order: 0,
        };
        // Seed plan currency USDT must validate (admin PATCH regression).
        assert!(validate_plan(&plan("10", "USDT")).is_ok());
        assert!(validate_plan(&plan("10", "USD")).is_ok());
        assert!(validate_plan(&plan("10", "USDTX")).is_ok());
        for currency in ["US", "USDTXX", "usdt", "US1", ""] {
            assert!(validate_plan(&plan("10", currency)).is_err(), "{currency}");
        }
        assert!(validate_plan(&plan("0", "USDT")).is_ok());
        assert!(validate_plan(&plan("-1", "USDT")).is_err());
        assert!(validate_plan(&plan("0.01", "USDT")).is_ok());
        // Product credit cost must be at least 1 (both duration
        // prices; demo_credit_cost mirrors price_90).
        let mut c = product();
        c.demo_credit_cost = 0;
        c.price_90_credits = 0;
        c.price_180_credits = 0;
        assert!(validate_product(&c).is_err());
        c.demo_credit_cost = 1;
        c.price_90_credits = 1;
        c.price_180_credits = 1;
        assert!(validate_product(&c).is_ok());
        // Out-of-range 180-day price rejected; 0 falls back to price_90.
        c.price_180_credits = 1_000_001;
        assert!(validate_product(&c).is_err());
        c.price_180_credits = -1;
        assert!(validate_product(&c).is_err());
        c.price_180_credits = 0;
        assert!(validate_product(&c).is_ok());
    }

    #[test]
    fn list_search_matches_literal_terms() {
        // Parity with PHP tl_search (ESCAPE '!'): plain substring, %/_ literal.
        let q = |s: &str| ListQuery {
            search: Some(s.into()),
            ..Default::default()
        };
        assert!(q("Starter").matches("TRC20 Starter trc20 pack"));
        assert!(q("FLASH").matches("flash starter pack erc20"));
        assert!(!q("%").matches("TRC20 Starter"));
        assert!(!q("_").matches("TRC20 Starter"));
        assert!(q("  ").matches("anything"));
    }

    #[test]
    fn reorder_unknown_id_rejected_without_partial_reorder() {
        let mut db = Db::default();
        for (id, sort) in [("p1", 1), ("p2", 2), ("p3", 3)] {
            let mut item = product();
            item.id = id.into();
            item.sort_order = sort;
            db.products.push(item);
        }
        let err =
            reorder_products_db(&mut db, &["p3".into(), "nope".into(), "p1".into()]).unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
        let sorts: Vec<i64> = db.products.iter().map(|p| p.sort_order).collect();
        assert_eq!(sorts, vec![1, 2, 3]);
        reorder_products_db(&mut db, &["p3".into(), "p1".into(), "p2".into()]).unwrap();
        let sorts: Vec<i64> = db.products.iter().map(|p| p.sort_order).collect();
        assert_eq!(sorts, vec![2, 3, 1]);
    }

    #[test]
    fn announcement_inactive_no_notification_fanout() {
        let mut db = Db::default();
        db.users.push(actor("u1", Role::User));
        db.users.push(actor("u2", Role::User));
        let announcement = |active: bool| Announcement {
            id: new_id(),
            title: "Hello".into(),
            body: "World".into(),
            active,
            starts_at: None,
            ends_at: None,
            created_at: now(),
            updated_at: now(),
        };
        insert_announcement(&mut db, &announcement(false), now());
        assert_eq!(db.announcements.len(), 1);
        assert!(db.notifications.is_empty());
        insert_announcement(&mut db, &announcement(true), now());
        assert_eq!(db.notifications.len(), 2);
    }

    #[test]
    fn announcement_schedule_filtering_validation_and_notify() {
        let at = DateTime::parse_from_rfc3339("2027-01-15T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let ts = |raw: &str| {
            Some(
                DateTime::parse_from_rfc3339(raw)
                    .unwrap()
                    .with_timezone(&Utc),
            )
        };
        let ann = |id: &str,
                   active: bool,
                   starts_at: Option<DateTime<Utc>>,
                   ends_at: Option<DateTime<Utc>>,
                   created_at: DateTime<Utc>| Announcement {
            id: id.into(),
            title: "Hello".into(),
            body: "World".into(),
            active,
            starts_at,
            ends_at,
            created_at,
            updated_at: created_at,
        };
        let mut db = Db::default();
        db.users.push(actor("u1", Role::User));
        // Open-ended, in-window, starting exactly now: live.
        // Scheduled, expired, ending exactly now, disabled: not live.
        db.announcements = vec![
            ann("open", true, None, None, at - Duration::days(3)),
            ann(
                "window",
                true,
                ts("2027-01-01T00:00:00Z"),
                ts("2027-02-01T00:00:00Z"),
                at - Duration::days(1),
            ),
            ann("starts-now", true, Some(at), None, at - Duration::days(2)),
            ann("scheduled", true, ts("2027-02-01T00:00:00Z"), None, at),
            ann("expired", true, None, ts("2027-01-01T00:00:00Z"), at),
            ann("ends-now", true, None, Some(at), at),
            ann("disabled", false, None, None, at),
        ];
        // Public/user list: only live ones, newest first.
        let live: Vec<String> = live_announcements(&db, at)
            .iter()
            .map(|a| a.id.clone())
            .collect();
        assert_eq!(live, vec!["window", "starts-now", "open"]);
        // Validation: ends must be after starts when both are set.
        let mut bad_window = ann(
            "bad",
            true,
            ts("2027-02-01T00:00:00Z"),
            ts("2027-02-01T00:00:00Z"),
            at,
        );
        assert!(validate_announcement(&bad_window).is_err());
        bad_window.ends_at = ts("2027-01-01T00:00:00Z");
        assert!(validate_announcement(&bad_window).is_err());
        bad_window.ends_at = ts("2027-03-01T00:00:00Z");
        assert!(validate_announcement(&bad_window).is_ok());
        // Body parsing: absent keeps, explicit null clears, ISO parses,
        // garbage is rejected.
        let absent: AnnouncementBody = serde_json::from_str("{}").unwrap();
        assert_eq!(
            parse_schedule_bound(&absent.starts_at, "starts_at", ts("2027-01-01T00:00:00Z"))
                .unwrap(),
            ts("2027-01-01T00:00:00Z")
        );
        let cleared: AnnouncementBody = serde_json::from_str(r#"{"starts_at":null}"#).unwrap();
        assert_eq!(
            parse_schedule_bound(&cleared.starts_at, "starts_at", ts("2027-01-01T00:00:00Z"))
                .unwrap(),
            None
        );
        let set: AnnouncementBody =
            serde_json::from_str(r#"{"ends_at":"2027-02-01T00:00:00.000Z"}"#).unwrap();
        assert_eq!(
            parse_schedule_bound(&set.ends_at, "ends_at", None).unwrap(),
            ts("2027-02-01T00:00:00Z")
        );
        let garbage: AnnouncementBody =
            serde_json::from_str(r#"{"starts_at":"next week"}"#).unwrap();
        assert!(parse_schedule_bound(&garbage.starts_at, "starts_at", None).is_err());
        // Notify on create only when live now: scheduled/expired stay silent.
        let mut notify_db = Db::default();
        notify_db.users.push(actor("u1", Role::User));
        insert_announcement(
            &mut notify_db,
            &ann("sched", true, ts("2027-02-01T00:00:00Z"), None, at),
            at,
        );
        insert_announcement(
            &mut notify_db,
            &ann("exp", true, None, ts("2027-01-01T00:00:00Z"), at),
            at,
        );
        assert!(notify_db.notifications.is_empty());
        insert_announcement(&mut notify_db, &ann("live", true, None, None, at), at);
        assert_eq!(notify_db.notifications.len(), 1);
    }

    #[test]
    fn bulk_notify_targeted_only() {
        let mut db = Db::default();
        db.users.push(actor("u1", Role::User));
        db.users.push(actor("u2", Role::User));
        assert_eq!(
            notify_users_db(&mut db, &["u1".into(), "u1".into()], "Hello", "Targeted").unwrap(),
            1
        );
        assert_eq!(db.notifications.len(), 1);
        assert!(notify_users_db(&mut db, &["missing".into()], "Hello", "Targeted").is_err());
        assert_eq!(db.notifications.len(), 1);
    }

    #[test]
    fn credit_purchase_validation() {
        // tx hash format per network + normalization.
        let tron = "A".repeat(64);
        assert_eq!(normalize_tx_hash("TRC20", &tron).unwrap(), "a".repeat(64));
        assert!(normalize_tx_hash("TRC20", &format!("0x{}", "a".repeat(64))).is_err());
        assert!(normalize_tx_hash("TRC20", "abc").is_err());
        assert!(normalize_tx_hash("TRC20", "").is_err());
        assert_eq!(
            normalize_tx_hash("ERC20", &format!("0x{}", "B".repeat(64))).unwrap(),
            format!("0x{}", "b".repeat(64))
        );
        assert_eq!(
            normalize_tx_hash("BEP20", &"c".repeat(64)).unwrap(),
            format!("0x{}", "c".repeat(64))
        );
        assert!(normalize_tx_hash("ERC20", "0x1234").is_err());
        // Wallet settings: empty = unset, network allowlist, no spaces.
        assert_eq!(
            validate_payment_wallet("", "").unwrap(),
            (String::new(), String::new())
        );
        assert_eq!(
            validate_payment_wallet(" TTest123 ", "trc20").unwrap(),
            ("TTest123".to_string(), "TRC20".to_string())
        );
        assert!(validate_payment_wallet("has spaces", "TRC20").is_err());
        assert!(validate_payment_wallet("TTest123", "XXX20").is_err());
        assert!(validate_payment_wallet(&"x".repeat(129), "TRC20").is_err());
        // Screenshot base64: required, strict, size-capped before decode.
        assert!(decode_screenshot_base64(None).is_err());
        assert!(decode_screenshot_base64(Some("")).is_err());
        assert!(decode_screenshot_base64(Some("!!!not-base64!!!")).is_err());
        assert_eq!(
            decode_screenshot_base64(Some("aGVsbG8=")).unwrap(),
            b"hello".to_vec()
        );
        let oversize = "A".repeat(8 * 1024 * 1024);
        let err = decode_screenshot_base64(Some(&oversize)).unwrap_err();
        assert_eq!(err.0, StatusCode::PAYLOAD_TOO_LARGE);
    }
    fn subscription_db() -> (Db, UserRecord, UserRecord) {
        let mut db = Db::default();
        let user = actor("u-sub", Role::User);
        let admin = actor("a-sub", Role::Admin);
        db.users.push(user.clone());
        db.users.push(admin.clone());
        db.plans.push(SubscriptionPlan {
            id: "plan-plus".into(),
            name: "Pro Plus".into(),
            tier: "pro".into(),
            duration_days: 30,
            price_amount: "50".into(),
            price_currency: "USDT".into(),
            description: String::new(),
            active: true,
            price_credits: 50,
            credits_included: 5,
            features_text: "Fast support\nBonus credits".into(),
            popular: true,
            sort_order: 0,
        });
        db.apply_credit_delta(&user.id, 200, "admin_grant", "test grant", None, None)
            .unwrap();
        (db, user, admin)
    }

    #[test]
    fn subscription_purchase_charges_bonus_stacks_and_replays() {
        let (mut db, user, _admin) = subscription_db();
        let first = purchase_subscription_db(&mut db, &user, "plan-plus", Some("k1")).unwrap();
        assert_eq!(first["balance"], 155); // 200 - 50 + 5 bonus
        assert_eq!(first["subscription"]["source"], "credits");
        assert_eq!(first["subscription"]["credits_paid"], 50);
        assert_eq!(first["subscription"]["status"], "active");
        assert_eq!(db.users[0].subscription_tier, "pro");
        assert!(db
            .ledger
            .iter()
            .any(|e| e.entry_type == "subscription_purchase" && e.amount == -50));
        assert!(db
            .ledger
            .iter()
            .any(|e| e.entry_type == "subscription_bonus" && e.amount == 5));
        assert!(db
            .audit_logs
            .iter()
            .any(|a| a.action == "subscription.purchase"));
        assert!(db.notifications.iter().any(|n| n.user_id == user.id));
        // Replay: same response, no second charge.
        let replay = purchase_subscription_db(&mut db, &user, "plan-plus", Some("k1")).unwrap();
        assert_eq!(replay["subscription"]["id"], first["subscription"]["id"]);
        assert_eq!(replay["balance"], 155);
        assert_eq!(db.user_subscriptions.len(), 1);
        // Second purchase stacks expiry ~30 days past the first.
        let second = purchase_subscription_db(&mut db, &user, "plan-plus", None).unwrap();
        assert_eq!(second["balance"], 110);
        assert!(
            second["subscription"]["expires_at"].as_str().unwrap()
                > first["subscription"]["expires_at"].as_str().unwrap()
        );
        assert_eq!(db.user_subscriptions.len(), 2);
    }

    #[test]
    fn subscription_purchase_insufficient_and_inactive() {
        let (mut db, user, _admin) = subscription_db();
        db.plans[0].price_credits = 10_000;
        let err = purchase_subscription_db(&mut db, &user, "plan-plus", None).unwrap_err();
        assert_eq!(err.0, StatusCode::PAYMENT_REQUIRED);
        assert_eq!(err.1, "insufficient_credits");
        assert!(db.user_subscriptions.is_empty());
        db.plans[0].price_credits = 50;
        db.plans[0].active = false;
        let err = purchase_subscription_db(&mut db, &user, "plan-plus", None).unwrap_err();
        assert_eq!(err.0, StatusCode::NOT_FOUND);
    }

    #[test]
    fn subscription_admin_assign_extend_cancel_and_lazy_expiry() {
        let (mut db, user, admin) = subscription_db();
        let assigned = assign_subscription_db(&mut db, &admin, &user.id, "plan-plus").unwrap();
        assert_eq!(assigned["source"], "admin");
        assert_eq!(assigned["credits_paid"], 0);
        assert_eq!(assigned["user_email"], "u-sub@example.com");
        let sub_id = assigned["id"].as_str().unwrap().to_string();
        let extended = extend_subscription_db(&mut db, &admin, &sub_id, 10).unwrap();
        assert!(
            extended["expires_at"].as_str().unwrap() > assigned["expires_at"].as_str().unwrap()
        );
        assert!(extend_subscription_db(&mut db, &admin, &sub_id, 0).is_err());
        let cancelled = cancel_subscription_db(&mut db, &admin, &sub_id).unwrap();
        assert_eq!(cancelled["status"], "cancelled");
        assert_eq!(db.users[0].subscription_tier, "free");
        assert_eq!(db.users[0].subscription_expires_at, None);
        let err = extend_subscription_db(&mut db, &admin, &sub_id, 5).unwrap_err();
        assert_eq!(err.0, StatusCode::CONFLICT);
        // Lazy expiry: assign again, force expiry into the past.
        let again = assign_subscription_db(&mut db, &admin, &user.id, "plan-plus").unwrap();
        let again_id = again["id"].as_str().unwrap().to_string();
        for sub in db.user_subscriptions.iter_mut() {
            if sub.id == again_id {
                sub.expires_at = now() - Duration::hours(1);
            }
        }
        db.users[0].subscription_expires_at = Some(now() - Duration::hours(1));
        assert_eq!(
            db.user_subscriptions
                .iter()
                .find(|s| s.id == again_id)
                .unwrap()
                .computed_status(now()),
            "expired"
        );
        expire_subscriptions(&mut db, Some(&user.id));
        assert_eq!(
            db.user_subscriptions
                .iter()
                .find(|s| s.id == again_id)
                .unwrap()
                .status,
            "expired"
        );
        assert_eq!(db.users[0].subscription_tier, "free");
        assert!(current_subscription(&db, &user.id).is_none());
        assert!(db
            .audit_logs
            .iter()
            .any(|a| a.action == "admin.subscription_assign"));
        assert!(db
            .audit_logs
            .iter()
            .any(|a| a.action == "admin.subscription_cancel"));
    }

    #[test]
    fn plan_body_mirrors_price_and_parses_features() {
        let base = SubscriptionPlan {
            id: "p".into(),
            name: String::new(),
            tier: "pro".into(),
            duration_days: 30,
            price_amount: "0".into(),
            price_currency: "USDT".into(),
            description: String::new(),
            active: true,
            price_credits: 0,
            credits_included: 0,
            features_text: String::new(),
            popular: false,
            sort_order: 1,
        };
        let body: PlanBody = serde_json::from_value(json!({
            "name": "Plus", "price_credits": 50,
            "features": ["A", " B "], "popular": true
        }))
        .unwrap();
        let plan = apply_plan_body(base.clone(), &body, true).unwrap();
        assert_eq!(plan.price_amount, "50");
        assert_eq!(plan.features(), vec!["A".to_string(), "B".to_string()]);
        assert!(plan.popular);
        let body: PlanBody = serde_json::from_value(json!({
            "name": "Plus", "price_usdt": 9.5, "features_text": "X\nY"
        }))
        .unwrap();
        let plan = apply_plan_body(base, &body, true).unwrap();
        assert_eq!(plan.price_amount, "9.5");
        assert_eq!(plan.price_credits, 10); // rounded mirror
        assert_eq!(plan.features().len(), 2);
    }

    #[test]
    fn support_messages_thread_and_validation() {
        let (mut db, user, admin) = subscription_db();
        assert!(validate_message_body("   ").is_err());
        assert!(validate_message_body(&"x".repeat(2001)).is_err());
        assert_eq!(validate_message_body(" hi ").unwrap(), "hi");
        let first = create_message_db(&mut db, &user.id, "user", &user.id, "hello".into());
        assert!(first.read_by_user);
        assert!(!first.read_by_admin);
        let reply = create_message_db(&mut db, &user.id, "admin", &admin.id, "hi there".into());
        assert!(!reply.read_by_user);
        assert!(reply.read_by_admin);
        let thread = thread_messages(&db, &user.id);
        assert_eq!(thread.len(), 2);
        assert_eq!(thread[0].body, "hello");
        assert_eq!(thread[1].body, "hi there");
        // Delete-user cascade removes subscriptions + messages.
        assign_subscription_db(&mut db, &admin, &user.id, "plan-plus").unwrap();
        let (deleted, _) = delete_user_db(&mut db, &admin, &user.id).unwrap();
        assert_eq!(deleted.id, user.id);
        assert!(db.user_subscriptions.is_empty());
        assert!(db.messages.is_empty());
        assert!(db.ledger.iter().all(|e| e.user_id != user.id));
    }

    #[test]
    fn subscriptions_and_messages_persist_and_cascade_on_delete() {
        let dir = std::env::temp_dir().join(format!("tetherlab-subs-test-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("store.db");
        let (user, admin) = {
            let store = crate::store::Store::load(path.clone());
            let (seed, user, admin) = subscription_db();
            // Ledger grant row owned by the user stays: delete cascade
            // must purge append-only history through diff-sync + FK checks.
            store
                .transact_persist(|db| {
                    db.users.extend(seed.users.iter().cloned());
                    db.plans.extend(seed.plans.iter().cloned());
                    db.wallets.extend(seed.wallets.iter().cloned());
                    purchase_subscription_db(db, &user, "plan-plus", Some("persist-1"))?;
                    create_message_db(db, &user.id, "user", &user.id, "hello".into());
                    Ok::<(), ApiErr>(())
                })
                .unwrap();
            (user, admin)
        };
        // Reload: plan fields, subscription, message and tier survive.
        let store = crate::store::Store::load(path.clone());
        {
            let db = store.read_db();
            let plan = db.plans.iter().find(|p| p.id == "plan-plus").unwrap();
            assert_eq!(plan.price_credits, 50);
            assert_eq!(plan.features().len(), 2);
            assert_eq!(db.user_subscriptions.len(), 1);
            assert_eq!(db.user_subscriptions[0].source, "credits");
            assert_eq!(db.messages.len(), 1);
            assert_eq!(db.messages[0].body, "hello");
            let record = db.users.iter().find(|u| u.id == user.id).unwrap();
            assert_eq!(record.subscription_tier, "pro");
        }
        // Delete cascade through a real transaction (deferred FKs on the
        // new tables): subscriptions + messages go with the user.
        store
            .transact_persist(|db| delete_user_db(db, &admin, &user.id).map(|_| ()))
            .unwrap();
        let store = crate::store::Store::load(path.clone());
        let db = store.read_db();
        assert!(!db.users.iter().any(|u| u.id == user.id));
        assert!(db.user_subscriptions.is_empty());
        assert!(db.messages.is_empty());
        assert!(db.ledger.iter().all(|e| e.user_id != user.id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn order_db() -> (Db, UserRecord, UserRecord) {
        let mut db = Db::default();
        crate::seed::seed_catalogue(&mut db);
        let user = actor("u-order", Role::User);
        let admin = actor("a-order", Role::Admin);
        db.users.push(user.clone());
        db.users.push(admin.clone());
        db.products.push(product()); // p1, trc20, 1000 USDT, 60 credits
        db.apply_credit_delta(&user.id, 500, "admin_grant", "test grant", None, None)
            .unwrap();
        (db, user, admin)
    }

    #[test]
    fn buy_creates_pending_order_and_admin_completes() {
        let (mut db, user, admin) = order_db();
        let bought = create_pending_order_db(&mut db, &user, "p1", 90, "ord-1", "fp-1").unwrap();
        assert_eq!(bought["run"]["status"], "pending");
        // Default duration: 90 days at the 90-day price.
        assert_eq!(bought["run"]["duration_days"], 90);
        assert_eq!(bought["run"]["demo_credits_spent"], 60);
        assert_eq!(bought["run"]["steps"].as_array().unwrap().len(), 1);
        assert_eq!(bought["run"]["steps"][0]["label"], "Pending admin review");
        // Credits held: debited atomically at buy time.
        assert_eq!(bought["wallet"]["demo_credit_balance"], 440);
        assert!(db
            .ledger
            .iter()
            .any(|e| e.entry_type == "simulation_spend" && e.amount == -60));
        assert!(db.notifications.iter().any(|n| {
            n.user_id == user.id
                && n.title == "Order pending"
                && n.body.contains("in-app only")
                && n.body.contains("external wallet")
        }));
        // Replay: same pending order, no second debit.
        let replay = create_pending_order_db(&mut db, &user, "p1", 90, "ord-1", "fp-1").unwrap();
        assert_eq!(replay["run"]["id"], bought["run"]["id"]);
        assert_eq!(db.simulations.len(), 1);

        let order_id = bought["run"]["id"].as_str().unwrap().to_string();
        // Invalid action and missing order fail before any change.
        assert_eq!(
            review_order_db(&mut db, &admin, &order_id, "approve")
                .unwrap_err()
                .0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            review_order_db(&mut db, &admin, "missing", "complete")
                .unwrap_err()
                .0,
            StatusCode::NOT_FOUND
        );
        let done = review_order_db(&mut db, &admin, &order_id, "complete").unwrap();
        assert_eq!(done["run"]["status"], "completed");
        assert_eq!(done["wallet"]["demo_credit_balance"], 440);
        assert!(db
            .notifications
            .iter()
            .any(|n| n.user_id == user.id && n.title == "Order completed"));
        assert!(db
            .audit_logs
            .iter()
            .any(|a| a.action == "admin.order_review" && a.detail.contains("completed")));
        // Second review conflicts, whichever action.
        let err = review_order_db(&mut db, &admin, &order_id, "reject").unwrap_err();
        assert_eq!(err.0, StatusCode::CONFLICT);
        assert_eq!(err.1, "already_reviewed");
    }

    #[test]
    fn admin_reject_refunds_held_credits() {
        let (mut db, user, admin) = order_db();
        let bought = create_pending_order_db(&mut db, &user, "p1", 90, "ord-2", "fp-2").unwrap();
        let order_id = bought["run"]["id"].as_str().unwrap().to_string();
        assert_eq!(bought["wallet"]["demo_credit_balance"], 440);
        let rejected = review_order_db(&mut db, &admin, &order_id, "reject").unwrap();
        assert_eq!(rejected["run"]["status"], "refunded");
        assert_eq!(rejected["wallet"]["demo_credit_balance"], 500);
        assert!(db.ledger.iter().any(|e| {
            e.entry_type == "refund_simulation"
                && e.amount == 60
                && e.reference_id.as_deref() == Some(order_id.as_str())
                && e.actor_id.as_deref() == Some(admin.id.as_str())
        }));
        assert!(db.notifications.iter().any(|n| {
            n.user_id == user.id
                && n.title == "Order rejected — credits refunded"
                && n.body.contains("refunded")
        }));
        assert!(db
            .audit_logs
            .iter()
            .any(|a| a.action == "admin.order_review" && a.detail.contains("refunded 60")));
        // No double refund: second review conflicts, balance unchanged.
        let err = review_order_db(&mut db, &admin, &order_id, "reject").unwrap_err();
        assert_eq!(err.0, StatusCode::CONFLICT);
        assert_eq!(
            db.wallets
                .iter()
                .find(|w| w.user_id == user.id)
                .unwrap()
                .demo_credit_balance,
            500
        );
    }

    #[test]
    fn admin_cannot_review_own_order() {
        let (mut db, _user, admin) = order_db();
        db.apply_credit_delta(&admin.id, 500, "admin_grant", "test grant", None, None)
            .unwrap();
        let bought = create_pending_order_db(&mut db, &admin, "p1", 90, "ord-3", "fp-3").unwrap();
        let order_id = bought["run"]["id"].as_str().unwrap().to_string();
        let err = review_order_db(&mut db, &admin, &order_id, "complete").unwrap_err();
        assert_eq!(err.0, StatusCode::FORBIDDEN);
        assert_eq!(db.simulations[0].status, "pending");
    }

    #[test]
    fn buy_180_charges_distinct_price_and_stores_duration() {
        // Fixture product: price_90=60, price_180=100, balance 500.
        let (mut db, user, admin) = order_db();
        let bought =
            create_pending_order_db(&mut db, &user, "p1", 180, "ord-180", "fp-180").unwrap();
        assert_eq!(bought["run"]["duration_days"], 180);
        assert_eq!(bought["run"]["demo_credits_spent"], 100);
        assert_eq!(bought["wallet"]["demo_credit_balance"], 400);
        assert_eq!(db.simulations[0].duration_days, 180);
        assert_eq!(db.simulations[0].demo_credits_spent, 100);
        // Duration is visible in steps, ledger, notification and audit.
        assert!(bought["run"]["steps"][0]["detail"]
            .as_str()
            .unwrap()
            .contains("180-day"));
        assert!(db.ledger.iter().any(|e| {
            e.entry_type == "simulation_spend" && e.amount == -100 && e.reason.contains("180 days")
        }));
        assert!(db
            .notifications
            .iter()
            .any(|n| n.title == "Order pending" && n.body.contains("180 days")));
        assert!(db
            .audit_logs
            .iter()
            .any(|a| { a.action == "simulation.create" && a.detail.contains("180 days") }));
        // Admin user-detail orders serialize the same run shape.
        let detail_run = serde_json::to_value(&db.simulations[0]).unwrap();
        assert_eq!(detail_run["duration_days"], 180);
        // Reject refunds the 180-day snapshot in full.
        let order_id = bought["run"]["id"].as_str().unwrap().to_string();
        let rejected = review_order_db(&mut db, &admin, &order_id, "reject").unwrap();
        assert_eq!(rejected["run"]["duration_days"], 180);
        assert_eq!(rejected["wallet"]["demo_credit_balance"], 500);
        assert!(db.ledger.iter().any(|e| {
            e.entry_type == "refund_simulation" && e.amount == 100 && e.reason.contains("180 days")
        }));
        assert!(db.audit_logs.iter().any(|a| {
            a.action == "admin.order_review"
                && a.detail.contains("180 days")
                && a.detail.contains("refunded 100")
        }));
    }

    #[test]
    fn buy_invalid_duration_rejected_without_debit() {
        let (mut db, user, _admin) = order_db();
        for duration in [0, 30, 91, 365, -90] {
            let err = create_pending_order_db(
                &mut db,
                &user,
                "p1",
                duration,
                &format!("ord-bad-{duration}"),
                "fp-bad",
            )
            .unwrap_err();
            assert_eq!(err.0, StatusCode::BAD_REQUEST, "{duration}");
        }
        assert!(db.simulations.is_empty());
        assert_eq!(
            db.wallets
                .iter()
                .find(|w| w.user_id == user.id)
                .unwrap()
                .demo_credit_balance,
            500
        );
        // Absent duration_days in the request body defaults to 90.
        let body: RunSimulationBody = serde_json::from_str(r#"{"product_id":"p1"}"#).unwrap();
        assert_eq!(body.duration_days.unwrap_or(90), 90);
        let body: RunSimulationBody =
            serde_json::from_str(r#"{"product_id":"p1","duration_days":180}"#).unwrap();
        assert_eq!(body.duration_days, Some(180));
    }

    #[test]
    fn admin_create_and_update_duration_prices() {
        // Distinct prices on create; demo_credit_cost syncs to price_90.
        let body = ProductBody {
            name: Some("Duration Pack".into()),
            price_90_credits: Some(50),
            price_180_credits: Some(90),
            ..Default::default()
        };
        let created = product_from_body(&body, 1);
        assert_eq!(created.price_90_credits, 50);
        assert_eq!(created.price_180_credits, 90);
        assert_eq!(created.demo_credit_cost, 50);
        assert!(validate_product(&created).is_ok());
        let v = serde_json::to_value(&created).unwrap();
        assert_eq!(v["demo_credit_cost"], 50);
        assert_eq!(v["price_90_credits"], 50);
        assert_eq!(v["price_180_credits"], 90);
        // Legacy create: demo_credit_cost alone sets both prices.
        let legacy = product_from_body(
            &ProductBody {
                name: Some("Legacy Pack".into()),
                demo_credit_cost: Some(70),
                ..Default::default()
            },
            2,
        );
        assert_eq!(legacy.price_90_credits, 70);
        assert_eq!(legacy.price_180_credits, 70);
        assert_eq!(legacy.demo_credit_cost, 70);
        // price_180 absent on create defaults to price_90.
        let only_90 = product_from_body(
            &ProductBody {
                name: Some("Only Ninety".into()),
                price_90_credits: Some(45),
                ..Default::default()
            },
            3,
        );
        assert_eq!(only_90.price_180_credits, 45);
        // Update keeps absent prices; legacy cost moves price_90 only.
        let mut candidate = created.clone();
        apply_product_update(
            &mut candidate,
            &ProductBody {
                demo_credit_cost: Some(55),
                ..Default::default()
            },
        );
        assert_eq!(candidate.price_90_credits, 55);
        assert_eq!(candidate.price_180_credits, 90);
        assert_eq!(candidate.demo_credit_cost, 55);
        // Explicit price_90 wins over a legacy cost in the same body.
        apply_product_update(
            &mut candidate,
            &ProductBody {
                demo_credit_cost: Some(999),
                price_90_credits: Some(60),
                ..Default::default()
            },
        );
        assert_eq!(candidate.price_90_credits, 60);
        assert_eq!(candidate.demo_credit_cost, 60);
        assert_eq!(candidate.price_180_credits, 90);
        // Out-of-range duration price fails validation.
        let bad = product_from_body(
            &ProductBody {
                name: Some("Bad Pack".into()),
                price_90_credits: Some(50),
                price_180_credits: Some(1_000_001),
                ..Default::default()
            },
            4,
        );
        assert!(validate_product(&bad).is_err());
    }
    /* ---- transfers (v0.1.45) ---- */

    fn completed_run(id: &str, user_id: &str, network: &str, amount: f64, status: &str) -> SimulationRun {
        SimulationRun {
            id: id.into(),
            reference: format!("TL-{id}"),
            user_id: user_id.into(),
            product_id: "p1".into(),
            product_name: "Pack".into(),
            network: network.into(),
            mode: "local_simulation".into(),
            simulated_usdt_amount: amount,
            demo_credits_spent: 10,
            duration_days: 90,
            status: status.into(),
            steps: vec![],
            created_at: now(),
        }
    }

    /// Sender (90 credits, 250.5 trc20 + 10 erc20 completed, 999 trc20
    /// pending), receiver, suspended receiver.
    fn transfer_db() -> (Db, UserRecord, UserRecord) {
        let sender = record("u-sender", "sender@example.com", "local", None);
        let receiver = record("u-receiver", "receiver@example.com", "local", None);
        let mut suspended = record("u-suspended", "suspended@example.com", "local", None);
        suspended.status = "suspended".into();
        let mut db = Db::default();
        db.users = vec![sender.clone(), receiver.clone(), suspended];
        db.apply_credit_delta(&sender.id, 90, "admin_grant", "test grant", None, None)
            .unwrap();
        db.simulations = vec![
            completed_run("r1", &sender.id, "trc20", 250.5, "completed"),
            completed_run("r2", &sender.id, "erc20", 10.0, "completed"),
            completed_run("r3", &sender.id, "trc20", 999.0, "pending"),
        ];
        (db, sender, receiver)
    }

    #[test]
    fn holdings_derive_from_completed_orders_canonical_order() {
        let (db, sender, receiver) = transfer_db();
        // Pending order excluded; trc20 before erc20.
        assert_eq!(
            db.network_holdings(&sender.id),
            vec![
                NetworkHolding { network: "trc20".into(), amount: 250.5, orders: 1 },
                NetworkHolding { network: "erc20".into(), amount: 10.0, orders: 1 },
            ]
        );
        assert!(db.network_holdings(&receiver.id).is_empty());
        let wallet = wallet_json(&db, &sender.id);
        assert_eq!(wallet["demo_credit_balance"], 90);
        assert_eq!(wallet["network_holdings"][0]["amount"], 250.5);
        assert_eq!(wallet["network_holdings"][0]["orders"], 1);
    }

    #[test]
    fn send_holding_and_balance_move_value_once() {
        let (mut db, sender, receiver) = transfer_db();
        // Holding send (case-insensitive receiver email).
        let resp = send_transfer_db(
            &mut db, &sender, "RECEIVER@example.com", 5025, "holding",
            Some("trc20"), "k-holding", "fp-holding",
        )
        .unwrap();
        assert_eq!(resp["transfer"]["status"], "completed");
        assert_eq!(resp["transfer"]["amount"], 50.25);
        assert_eq!(resp["transfer"]["receiver_email"], "receiver@example.com");
        assert_eq!(resp["wallet"]["network_holdings"][0]["amount"], 200.25);
        assert_eq!(resp["wallet"]["demo_credit_balance"], 90);
        assert_eq!(
            db.network_holdings(&receiver.id),
            vec![NetworkHolding { network: "trc20".into(), amount: 50.25, orders: 0 }]
        );
        // Idempotent replay: same response, no double debit.
        let replay = send_transfer_db(
            &mut db, &sender, "receiver@example.com", 5025, "holding",
            Some("trc20"), "k-holding", "fp-holding",
        )
        .unwrap();
        assert_eq!(replay["transfer"]["id"], resp["transfer"]["id"]);
        assert_eq!(db.transfers.len(), 1);
        assert_eq!(db.network_holdings(&sender.id)[0].amount, 200.25);
        // Same key, different request: conflict.
        let conflict = send_transfer_db(
            &mut db, &sender, "receiver@example.com", 100, "holding",
            Some("trc20"), "k-holding", "fp-other",
        )
        .unwrap_err();
        assert_eq!(conflict.0, StatusCode::CONFLICT);
        assert_eq!(conflict.1, "idempotency_conflict");
        // Balance send: whole credits through the ledger both sides.
        let resp = send_transfer_db(
            &mut db, &sender, "receiver@example.com", 3000, "balance",
            None, "k-balance", "fp-balance",
        )
        .unwrap();
        assert_eq!(resp["transfer"]["network"], Value::Null);
        assert_eq!(resp["wallet"]["demo_credit_balance"], 60);
        let receiver_balance = db
            .wallets
            .iter()
            .find(|w| w.user_id == receiver.id)
            .unwrap()
            .demo_credit_balance;
        assert_eq!(receiver_balance, 30);
        let sent = db.ledger.iter().find(|e| e.entry_type == "transfer_sent").unwrap();
        assert_eq!(sent.amount, -30);
        assert!(sent.reason.contains("receiver@example.com"));
        assert_eq!(sent.reference_id.as_deref(), resp["transfer"]["id"].as_str());
        let received = db
            .ledger
            .iter()
            .find(|e| e.entry_type == "transfer_received")
            .unwrap();
        assert_eq!(received.amount, 30);
        assert!(received.reason.contains("sender@example.com"));
        // Notifications + audit.
        assert!(db.notifications.iter().any(|n| n.user_id == sender.id && n.title == "USDT sent"));
        assert!(db.notifications.iter().any(|n| n.user_id == receiver.id && n.title == "USDT received"));
        assert_eq!(db.audit_logs.iter().filter(|a| a.action == "transfer.send").count(), 2);
        // List items: direction + counterparty both ways.
        let item = transfer_list_item(&db, &db.transfers[0], &sender.id);
        assert_eq!(item["direction"], "sent");
        assert_eq!(item["counterparty_email"], "receiver@example.com");
        let item = transfer_list_item(&db, &db.transfers[0], &receiver.id);
        assert_eq!(item["direction"], "received");
        assert_eq!(item["counterparty_email"], "sender@example.com");
    }

    #[test]
    fn send_transfer_rejections_change_nothing() {
        let (mut db, sender, _receiver) = transfer_db();
        let cases: Vec<(&str, i64, &str, Option<&str>, StatusCode, &str)> = vec![
            ("receiver@example.com", 999_900, "holding", Some("trc20"),
             StatusCode::UNPROCESSABLE_ENTITY, "insufficient_holding"),
            ("receiver@example.com", 999_900, "balance", None,
             StatusCode::UNPROCESSABLE_ENTITY, "insufficient_balance"),
            ("sender@example.com", 100, "balance", None,
             StatusCode::UNPROCESSABLE_ENTITY, "self_transfer"),
            ("nobody@example.com", 100, "balance", None,
             StatusCode::NOT_FOUND, "receiver_not_found"),
            ("suspended@example.com", 100, "balance", None,
             StatusCode::UNPROCESSABLE_ENTITY, "receiver_unavailable"),
            // Over the daily cap even though balance is also short.
            ("receiver@example.com", 10_000_100, "balance", None,
             StatusCode::UNPROCESSABLE_ENTITY, "daily_limit"),
        ];
        for (i, (email, cents, source, network, status, code)) in cases.into_iter().enumerate() {
            let err = send_transfer_db(
                &mut db, &sender, email, cents, source, network,
                &format!("k-err-{i}"), &format!("fp-err-{i}"),
            )
            .unwrap_err();
            assert_eq!(err.0, status, "{code}");
            assert_eq!(err.1, code);
        }
        assert!(db.transfers.is_empty());
        assert_eq!(db.network_holdings(&sender.id)[0].amount, 250.5);
        assert_eq!(
            db.wallets.iter().find(|w| w.user_id == sender.id).unwrap().demo_credit_balance,
            90
        );
    }

    #[test]
    fn daily_cap_exact_then_blocked_and_fully_sent_holding_shows_zero() {
        let (mut db, sender, _receiver) = transfer_db();
        db.apply_credit_delta(&sender.id, 100_000, "admin_grant", "cap grant", None, None)
            .unwrap();
        // Exactly 100,000 in one day is allowed...
        send_transfer_db(
            &mut db, &sender, "receiver@example.com", 10_000_000, "balance",
            None, "k-cap", "fp-cap",
        )
        .unwrap();
        // ...the next 1 (either source) hits the cap.
        let err = send_transfer_db(
            &mut db, &sender, "receiver@example.com", 100, "holding",
            Some("trc20"), "k-cap-2", "fp-cap-2",
        )
        .unwrap_err();
        assert_eq!(err.1, "daily_limit");

        // Fully-sent holding: amount 0 with orders > 0 still listed;
        // received-then-sent-back (amount 0, orders 0) disappears.
        let (mut db, sender, receiver) = transfer_db();
        db.simulations = vec![completed_run("r1", &sender.id, "trc20", 10.0, "completed")];
        send_transfer_db(
            &mut db, &sender, "receiver@example.com", 1000, "holding",
            Some("trc20"), "k-all", "fp-all",
        )
        .unwrap();
        assert_eq!(
            db.network_holdings(&sender.id),
            vec![NetworkHolding { network: "trc20".into(), amount: 0.0, orders: 1 }]
        );
        send_transfer_db(
            &mut db, &receiver, "sender@example.com", 1000, "holding",
            Some("trc20"), "k-back", "fp-back",
        )
        .unwrap();
        assert!(db.network_holdings(&receiver.id).is_empty());
        assert_eq!(db.network_holdings(&sender.id)[0].amount, 10.0);
    }

}
