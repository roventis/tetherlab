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
    ADMIN_REFRESH_COOKIE_NAME, GOOGLE_CHALLENGE_COOKIE_NAME, REFRESH_COOKIE_NAME, SESSION_TTL_SECS,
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
use chrono::Duration;
use serde::Deserialize;
use serde_json::{json, Value};
use std::convert::Infallible;
use std::net::SocketAddr;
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
    pub events: broadcast::Sender<String>,
    /// Argon2 hash of a random password, verified for unknown accounts so
    /// login timing does not reveal whether an email exists.
    dummy_password_hash: String,
}

impl AppState {
    pub fn new(store: Store, auth: AuthConfig, provider: Box<dyn PaymentProvider>) -> Self {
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

/// Test-payment simulation requires BOTH an explicit development/test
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
        .route("/auth/session", post(session_sync))
        .route("/auth/refresh", post(refresh))
        .route("/auth/logout", post(logout))
        .route("/auth/logout-all", post(logout_all))
        .route("/auth/forgot-password", post(forgot_password))
        .route("/auth/reset-password", post(reset_password))
        .route("/auth/me", get(me).patch(update_me))
        .route("/auth/change-password", post(change_password))
        .route("/auth/google/web/challenge", get(google_web_challenge))
        .route("/auth/google/web", post(google_web_login))
        .route("/auth/google/desktop", post(google_desktop_login))
        .route(
            "/auth/google/desktop/exchange",
            post(google_desktop_exchange).layer(axum::extract::DefaultBodyLimit::max(16 * 1024)),
        )
        .route("/auth/google/link", post(google_link))
        .route("/auth/identities", get(list_identities))
        .route(
            "/auth/identities/google",
            axum::routing::delete(google_unlink),
        )
        .route("/catalogue/products", get(list_products))
        .route("/networks", get(list_networks))
        .route("/announcements", get(list_announcements))
        .route("/dashboard", get(dashboard))
        .route("/simulations", get(list_simulations).post(run_simulation))
        .route("/testnet/records", get(testnet_records))
        .route("/wallet", get(get_wallet))
        .route("/wallet/ledger", get(list_ledger))
        .route(
            "/wallet/credit-requests",
            get(list_credit_requests).post(create_credit_request),
        )
        .route("/notifications", get(list_notifications))
        .route("/notifications/{id}/read", post(mark_notification_read))
        .route("/notifications/read-all", post(mark_all_notifications_read))
        .route("/payments/plans", get(list_plans))
        .route(
            "/payments/invoices",
            get(list_invoices).post(create_invoice),
        );
    // Test-payment simulation endpoint exists only in debug builds or with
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
        .route("/admin/users/{id}", patch(admin_update_user))
        .route(
            "/admin/users/{id}/reset-password",
            post(admin_reset_password),
        )
        .route("/admin/users/{id}/simulations", get(admin_user_simulations))
        .route("/admin/credits/adjust", post(admin_adjust_credits))
        .route("/admin/credit-requests", get(admin_list_credit_requests))
        .route(
            "/admin/credit-requests/{id}/review",
            post(admin_review_credit_request),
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
        // Google sign-in (Phase 6E): public client IDs only, never
        // secrets. The exchange flag is a boolean only; the desktop
        // client secret itself is server-only and never appears here.
        "google_login_enabled": state.auth.google.login_enabled(),
        "google_web_client_id": state.auth.google.web_client_id,
        "google_desktop_client_id": state.auth.google.desktop_client_id,
        "google_desktop_exchange_enabled": state.auth.google.desktop_exchange_enabled(),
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
            auth_version: 0,
            subscription_tier: "free".into(),
            subscription_expires_at: None,
            is_demonstration_account: false,
            created_at: now(),
            last_login_at: Some(now()),
        };
        let user_id = user.id.clone();
        db.users.push(user.clone());
        db.wallets.push(Wallet {
            user_id: user_id.clone(),
            demo_credit_balance: 0,
            updated_at: now(),
        });
        let _ = db.apply_credit_delta(
            &user_id,
            500,
            "welcome_grant",
            "Welcome grant — fictional demo credits, no cash value",
            None,
            None,
        );
        db.notify(&user_id, "Welcome to TETHERLAB",
            "You received 500 fictional demo credits for local simulations. Simulated USDT is educational only and never real.",
            "success");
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
                    auth_version: 0,
                    subscription_tier: "free".into(),
                    subscription_expires_at: None,
                    is_demonstration_account: false,
                    created_at: now(),
                    last_login_at: Some(now()),
                };
                let user_id = user.id.clone();
                db.users.push(user.clone());
                db.wallets.push(Wallet {
                    user_id: user_id.clone(),
                    demo_credit_balance: 0,
                    updated_at: now(),
                });
                let _ = db.apply_credit_delta(
                    &user_id,
                    500,
                    "welcome_grant",
                    "Welcome grant — fictional demo credits, no cash value",
                    None,
                    None,
                );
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

/* ---------------- Google sign-in (Phase 6E) ----------------
 *
 * Identity is the immutable Google `sub` in `external_identities`;
 * email is only a collision check. A verified Google email matching an
 * existing account is a 409 (no silent merge): the owner signs in with
 * the original method and links explicitly with recent reauth. New
 * accounts are always role=user with register-mirroring defaults; no
 * claim (hd/role/etc.) can promote. Sessions are the existing 6C
 * sessions: web = refresh cookie + access token in body, desktop =
 * refresh token in body (native client_type).
 */

const GOOGLE_PROVIDER: &str = "google";
const GOOGLE_CHALLENGE_TTL_SECS: i64 = 600;
const RECENT_REAUTH_SECS: i64 = 600;

fn google_disabled_err() -> ApiErr {
    err(
        StatusCode::SERVICE_UNAVAILABLE,
        "google_login_disabled",
        "Google sign-in is not enabled on this server",
    )
}

/// The configured client ID for a flow, or 503 when Google login (or
/// that client type) is not configured. Never reveals configuration
/// beyond the public client IDs already in /config/public.
fn google_client_id(state: &AppState, desktop: bool) -> Result<String, ApiErr> {
    if !state.auth.google.enabled {
        return Err(google_disabled_err());
    }
    let id = if desktop {
        state.auth.google.desktop_client_id.clone()
    } else {
        state.auth.google.web_client_id.clone()
    };
    id.ok_or_else(google_disabled_err)
}

fn google_verify_err(e: crate::google::GoogleVerifyError) -> ApiErr {
    match e {
        crate::google::GoogleVerifyError::Invalid(_) => unauthorized("invalid Google ID token"),
        crate::google::GoogleVerifyError::Unavailable(_) => err(
            StatusCode::SERVICE_UNAVAILABLE,
            "google_keys_unavailable",
            "Google sign-in is temporarily unavailable; try again",
        ),
    }
}

/// Rate-limit Google endpoints like login: per IP and per presented
/// token (hashed fragment only; the token itself is never stored/logged).
fn google_rate_ok(state: &AppState, ip: &str, token: &str) -> Result<(), ApiErr> {
    let token_key = format!("google-login-token:{}", &hash_opaque_token(token)[..16]);
    let ip_key = format!("google-login-ip:{ip}");
    if state.rate_ok(&[(ip_key.as_str(), 30), (token_key.as_str(), 20)]) {
        Ok(())
    } else {
        Err(rate_limited())
    }
}

/// Resolve a verified Google identity to a session, atomically:
/// existing (google, sub) signs in; new sub + existing email is a 409
/// with no merge; new sub + new email creates a normal user.
fn google_login_transact(
    state: &AppState,
    identity: &crate::google::GoogleIdentity,
    client_type: ClientType,
) -> Result<(UserRecord, IssuedSession), ApiErr> {
    transact(state, |db| {
        if let Some(existing) = db
            .external_identities
            .iter()
            .find(|i| i.provider == GOOGLE_PROVIDER && i.subject == identity.subject)
            .cloned()
        {
            let user = db
                .users
                .iter()
                .find(|u| u.id == existing.user_id)
                .cloned()
                .ok_or_else(|| unauthorized("invalid Google ID token"))?;
            if user.status != "active" {
                return Err(forbidden("account suspended; contact support"));
            }
            if let Some(row) = db
                .external_identities
                .iter_mut()
                .find(|i| i.id == existing.id)
            {
                row.last_used_at = Some(now());
                row.email_snapshot = identity.email.clone();
                row.email_verified = identity.email_verified;
            }
            if let Some(record) = db.users.iter_mut().find(|u| u.id == user.id) {
                record.last_login_at = Some(now());
            }
            db.audit(
                Some(&user),
                "auth.google_login",
                "user",
                Some(&user.id),
                "google sign-in",
            );
            let issued = create_session(db, &user, client_type);
            return Ok((user, issued));
        }
        if db.users.iter().any(|u| u.email == identity.email) {
            // No silent merge, ever: linking requires proof of control
            // of the existing account (POST /auth/google/link).
            return Err(err(
                StatusCode::CONFLICT,
                "account_link_required",
                "an account with this email already exists; sign in with the original method, then link Google from account settings",
            ));
        }
        if let Some(settings) = &db.settings {
            if !settings.feature_flags.registrations_open {
                return Err(forbidden(
                    "registrations are currently closed by the administrator",
                ));
            }
        }
        // Mirror register's safe defaults exactly. Role is always user;
        // no Google claim (hd, role, groups) is consulted.
        let user = UserRecord {
            id: new_id(),
            email: identity.email.clone(),
            full_name: identity.name.clone().unwrap_or_else(|| {
                identity
                    .email
                    .split('@')
                    .next()
                    .unwrap_or("User")
                    .to_string()
            }),
            role: Role::User,
            status: "active".into(),
            email_verified: true,
            auth_provider: "google".into(),
            password_hash: None,
            firebase_subject: None,
            auth_version: 0,
            subscription_tier: "free".into(),
            subscription_expires_at: None,
            is_demonstration_account: false,
            created_at: now(),
            last_login_at: Some(now()),
        };
        let user_id = user.id.clone();
        db.users.push(user.clone());
        db.external_identities.push(ExternalIdentity {
            id: new_id(),
            user_id: user_id.clone(),
            provider: GOOGLE_PROVIDER.into(),
            subject: identity.subject.clone(),
            email_snapshot: identity.email.clone(),
            email_verified: identity.email_verified,
            created_at: now(),
            last_used_at: Some(now()),
        });
        db.wallets.push(Wallet {
            user_id: user_id.clone(),
            demo_credit_balance: 0,
            updated_at: now(),
        });
        let _ = db.apply_credit_delta(
            &user_id,
            500,
            "welcome_grant",
            "Welcome grant — fictional demo credits, no cash value",
            None,
            None,
        );
        db.notify(&user_id, "Welcome to TETHERLAB",
            "You received 500 fictional demo credits for local simulations. Simulated USDT is educational only and never real.",
            "success");
        db.audit(
            Some(&user),
            "auth.google_register",
            "user",
            Some(&user_id),
            "google account created",
        );
        let issued = create_session(db, &user, client_type);
        Ok((user, issued))
    })
}

/// One-time double-submit challenge for unauthenticated Google web
/// login. Login itself is CSRF-exempt in this API (no ambient credential
/// is presented), but Google web login sets a session cookie, so a
/// cross-site form must not be able to drive it: the client first GETs
/// this challenge (HttpOnly cookie + token in body), then presents the
/// token in the `x-tetherlab-google-challenge` header on the POST. A
/// cross-site attacker can neither read the token nor set the header.
async fn google_web_challenge(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
) -> ApiResponse {
    google_client_id(&state, false)?;
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !state.auth.cors_origins.iter().any(|o| o == origin.trim()) {
            return Err(forbidden("origin not allowed"));
        }
    }
    let ip = client_ip(&state, &headers, &connect);
    if !state.rate_ok(&[(&format!("google-challenge-ip:{ip}"), 30)]) {
        return Err(rate_limited());
    }
    let challenge = random_opaque_token();
    let cookie = state.auth.refresh_cookie_named(
        GOOGLE_CHALLENGE_COOKIE_NAME,
        &challenge,
        GOOGLE_CHALLENGE_TTL_SECS,
    );
    let mut response = Json(json!({
        "challenge": challenge,
        // Alias used by the web client contract; same one-time value.
        "csrf_token": challenge,
        "expires_in": GOOGLE_CHALLENGE_TTL_SECS,
    }))
    .into_response();
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

fn check_google_challenge(headers: &HeaderMap) -> Result<(), ApiErr> {
    let cookie = cookie_value(headers, GOOGLE_CHALLENGE_COOKIE_NAME);
    let presented = headers
        .get("x-tetherlab-google-challenge")
        .or_else(|| headers.get("x-csrf-token"))
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty());
    match (cookie, presented) {
        (Some(cookie), Some(presented))
            if cookie.len() == presented.len()
                && hash_opaque_token(&cookie) == hash_opaque_token(presented) =>
        {
            Ok(())
        }
        _ => Err(forbidden(
            "missing or mismatched Google login challenge; request a new challenge",
        )),
    }
}

#[derive(Deserialize)]
struct GoogleWebBody {
    credential: String,
}

/// Web Google sign-in (Google Identity Services credential). Requires
/// an allowlisted Origin (when present), the double-submit challenge,
/// and issues a browser session (refresh cookie, access in body).
async fn google_web_login(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<GoogleWebBody>,
) -> ApiResponse {
    let client_id = google_client_id(&state, false)?;
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        if !state.auth.cors_origins.iter().any(|o| o == origin.trim()) {
            return Err(forbidden("origin not allowed"));
        }
    }
    check_google_challenge(&headers)?;
    let ip = client_ip(&state, &headers, &connect);
    google_rate_ok(&state, &ip, &body.credential)?;
    // Per-app refresh cookie selection, as refresh/logout: the admin web
    // app must not overwrite the desktop app's cookie in the same browser.
    let client_type = match headers
        .get("x-tetherlab-app")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
    {
        None | Some("desktop") => ClientType::Browser,
        Some("admin") => ClientType::AdminBrowser,
        Some(_) => return Err(bad("x-tetherlab-app must be admin or desktop")),
    };
    let identity = state
        .auth
        .google_verifier
        .verify(&body.credential, &client_id, None)
        .await
        .map_err(google_verify_err)?;
    let (user, issued) = google_login_transact(&state, &identity, client_type)?;
    // Clear the one-time challenge cookie alongside the refresh cookie.
    let mut response = session_response(&state, &user, client_type, &issued)?;
    if let Ok(value) = HeaderValue::from_str(
        &state
            .auth
            .clear_refresh_cookie_named(GOOGLE_CHALLENGE_COOKIE_NAME),
    ) {
        response.headers_mut().append(header::SET_COOKIE, value);
    }
    Ok(response)
}

#[derive(Deserialize)]
struct GoogleDesktopBody {
    id_token: String,
    nonce: String,
}

/// Desktop Google sign-in (system-browser OAuth + PKCE on the client;
/// the client sends the resulting ID token and the nonce it generated).
/// Nonce is required and verified. Issues a native session (refresh
/// token in body, like native login); browser origins are rejected so a
/// web page cannot exfiltrate the refresh token.
async fn google_desktop_login(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<GoogleDesktopBody>,
) -> ApiResponse {
    let client_id = google_client_id(&state, true)?;
    validate_client_type_origin(ClientType::Native, &headers)?;
    if body.nonce.trim().is_empty() || body.nonce.len() > 255 {
        return Err(bad("nonce is required"));
    }
    let ip = client_ip(&state, &headers, &connect);
    google_rate_ok(&state, &ip, &body.id_token)?;
    google_desktop_session(&state, &client_id, &body.id_token, body.nonce.trim()).await
}

/// Shared tail of both desktop flows (direct ID token and server-side
/// code exchange): verify the ID token against the desktop audience and
/// the client-generated nonce, then resolve the identity to a native
/// session (existing sub signs in, email collision is a 409
/// `account_link_required`, new identity registers as role=user).
async fn google_desktop_session(
    state: &AppState,
    client_id: &str,
    id_token: &str,
    nonce: &str,
) -> ApiResponse {
    let identity = state
        .auth
        .google_verifier
        .verify(id_token, client_id, Some(nonce))
        .await
        .map_err(google_verify_err)?;
    let (user, issued) = google_login_transact(state, &identity, ClientType::Native)?;
    session_response(state, &user, ClientType::Native, &issued)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GoogleDesktopExchangeBody {
    code: String,
    code_verifier: String,
    redirect_uri: String,
    nonce: String,
}

/// Exactly `http://127.0.0.1:{port}/callback`: loopback IPv4 literal,
/// decimal port 1-65535 with no leading zeros, fixed path, and by
/// construction no userinfo, query, fragment, or extra path segments.
/// `localhost`, other loopback forms, and https are all rejected; this
/// must byte-match the redirect URI the native app used in the
/// authorization request (and that Google recorded for the code).
fn validate_desktop_redirect_uri(value: &str) -> Result<(), ApiErr> {
    let port = value
        .strip_prefix("http://127.0.0.1:")
        .and_then(|rest| rest.strip_suffix("/callback"))
        .filter(|port| {
            !port.is_empty()
                && port.len() <= 5
                && port.bytes().all(|b| b.is_ascii_digit())
                && !port.starts_with('0')
        })
        .and_then(|port| port.parse::<u32>().ok())
        .filter(|port| (1..=65535).contains(port));
    match port {
        Some(_) => Ok(()),
        None => Err(bad("invalid redirect_uri")),
    }
}

/// Authorization code shape: bounded length, Google's code charset
/// (alphanumerics plus `- _ . / ~`; codes look like `4/0A...`). The
/// value is never echoed in errors or logs.
fn validate_authorization_code(value: &str) -> Result<(), ApiErr> {
    let valid = (1..=1024).contains(&value.len())
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '~'));
    if valid {
        Ok(())
    } else {
        Err(bad("invalid authorization code"))
    }
}

/// PKCE code verifier shape (RFC 7636): 43-128 chars of the unreserved
/// charset. Never echoed in errors or logs.
fn validate_code_verifier(value: &str) -> Result<(), ApiErr> {
    let valid = (43..=128).contains(&value.len())
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '~'));
    if valid {
        Ok(())
    } else {
        Err(bad("invalid code_verifier"))
    }
}

/// Nonce is required for the exchange flow and must byte-match the
/// nonce claim in the ID token Google returns.
fn validate_exchange_nonce(value: &str) -> Result<(), ApiErr> {
    let valid = (1..=255).contains(&value.len()) && value.chars().all(|c| c.is_ascii_graphic());
    if valid {
        Ok(())
    } else {
        Err(bad("nonce is required"))
    }
}

fn google_exchange_err(e: crate::google::GoogleTokenError) -> ApiErr {
    match e {
        crate::google::GoogleTokenError::Invalid => err(
            StatusCode::UNAUTHORIZED,
            "google_exchange_failed",
            "Google sign-in failed; try again",
        ),
        crate::google::GoogleTokenError::Unavailable => err(
            StatusCode::SERVICE_UNAVAILABLE,
            "google_exchange_unavailable",
            "Google sign-in is temporarily unavailable; try again",
        ),
    }
}

/// Server-side desktop code exchange: the native app sends the
/// authorization code + PKCE verifier + loopback redirect URI + nonce
/// from its system-browser flow, and this server exchanges the code at
/// Google's token endpoint using the desktop client secret held only
/// in server configuration — so no secret ever ships in the native
/// executable. Only the returned ID token is kept (Google
/// access/refresh tokens are discarded by the exchanger) and verified
/// via the shared desktop session path. When Google login and the
/// desktop client ID are configured but the secret is missing, this
/// endpoint alone returns 503 `google_desktop_exchange_unavailable`;
/// every other flow is unaffected. Browser origins are rejected and
/// attempts are rate-limited exactly like desktop login. Codes,
/// verifiers, nonces, secrets and tokens are never logged, and Google
/// error details are never surfaced.
async fn google_desktop_exchange(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<GoogleDesktopExchangeBody>,
) -> ApiResponse {
    let client_id = google_client_id(&state, true)?;
    validate_client_type_origin(ClientType::Native, &headers)?;
    validate_authorization_code(&body.code)?;
    validate_code_verifier(&body.code_verifier)?;
    validate_desktop_redirect_uri(&body.redirect_uri)?;
    validate_exchange_nonce(&body.nonce)?;
    let Some(client_secret) = state.auth.google.desktop_client_secret.clone() else {
        return Err(err(
            StatusCode::SERVICE_UNAVAILABLE,
            "google_desktop_exchange_unavailable",
            "Google desktop sign-in is not available on this server",
        ));
    };
    let ip = client_ip(&state, &headers, &connect);
    google_rate_ok(&state, &ip, &body.code)?;
    let id_token = state
        .auth
        .google_token_exchanger
        .exchange(crate::google::DesktopExchangeRequest {
            code: body.code,
            code_verifier: body.code_verifier,
            redirect_uri: body.redirect_uri,
            client_id: client_id.clone(),
            client_secret,
        })
        .await
        .map_err(google_exchange_err)?;
    google_desktop_session(&state, &client_id, &id_token, &body.nonce).await
}

/// Recent-reauth gate for link/unlink: password accounts must present
/// the current password; accounts without a password (Google-only) must
/// hold a session issued within the last 10 minutes. Checked against
/// the pre-transaction snapshot; the transaction revalidates the
/// session and password hash so a concurrent change cannot slip past.
fn check_recent_reauth(
    state: &AppState,
    user: &UserRecord,
    session_id: &str,
    current_password: Option<&str>,
) -> Result<(), ApiErr> {
    if let Some(hash) = user.password_hash.as_deref() {
        let ok = current_password
            .map(|p| verify_password(p, hash))
            .unwrap_or(false);
        if !ok {
            return Err(err(
                StatusCode::UNAUTHORIZED,
                "reauth_required",
                "enter your current password to continue",
            ));
        }
        return Ok(());
    }
    let db = state.store.read_db();
    let recent = db.sessions.iter().any(|s| {
        s.id == session_id
            && s.user_id == user.id
            && s.revoked_at.is_none()
            && s.created_at >= now() - Duration::seconds(RECENT_REAUTH_SECS)
    });
    if recent {
        Ok(())
    } else {
        Err(err(
            StatusCode::UNAUTHORIZED,
            "reauth_required",
            "sign in again to continue",
        ))
    }
}

#[derive(Deserialize, Default)]
struct GoogleLinkBody {
    credential: Option<String>,
    id_token: Option<String>,
    nonce: Option<String>,
    /// "web" (default, with `credential`) or "desktop" (with
    /// `id_token` + `nonce`). Audience is exact per client type.
    client_type: Option<String>,
    current_password: Option<String>,
}

/// Link a Google identity to the authenticated account. Requires recent
/// reauth. A Google subject already linked to a different account is a
/// 409; re-linking the same subject to the same account is idempotent.
async fn google_link(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<GoogleLinkBody>,
) -> ApiResult {
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone().unwrap_or_default();
    let desktop = match body.client_type.as_deref() {
        None | Some("web") => false,
        Some("desktop") => true,
        Some(_) => return Err(bad("client_type must be web or desktop")),
    };
    let client_id = google_client_id(&state, desktop)?;
    let (token, nonce) = if desktop {
        let token = body
            .id_token
            .clone()
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| bad("id_token is required for desktop linking"))?;
        let nonce = body
            .nonce
            .clone()
            .filter(|n| !n.trim().is_empty() && n.len() <= 255)
            .ok_or_else(|| bad("nonce is required for desktop linking"))?;
        (token, Some(nonce))
    } else {
        if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
            if origin_is_browser(origin)
                && !state.auth.cors_origins.iter().any(|o| o == origin.trim())
            {
                return Err(forbidden("origin not allowed"));
            }
        }
        let token = body
            .credential
            .clone()
            .filter(|t| !t.trim().is_empty())
            .ok_or_else(|| bad("credential is required for web linking"))?;
        (token, None)
    };
    let ip = client_ip(&state, &headers, &connect);
    google_rate_ok(&state, &ip, &token)?;
    check_recent_reauth(&state, &user, &session_id, body.current_password.as_deref())?;
    let identity = state
        .auth
        .google_verifier
        .verify(&token, &client_id, nonce.as_deref())
        .await
        .map_err(google_verify_err)?;
    let expected_hash = user.password_hash.clone();
    let user_id = user.id.clone();
    let linked = transact(&state, |db| {
        revalidate_user_session(db, &user, Some(&session_id))?;
        let current = db.users.iter().find(|u| u.id == user_id).cloned().unwrap();
        if current.password_hash != expected_hash {
            return Err(err(
                StatusCode::UNAUTHORIZED,
                "reauth_required",
                "enter your current password to continue",
            ));
        }
        if let Some(existing) = db
            .external_identities
            .iter()
            .find(|i| i.provider == GOOGLE_PROVIDER && i.subject == identity.subject)
            .cloned()
        {
            if existing.user_id != user_id {
                return Err(err(
                    StatusCode::CONFLICT,
                    "identity_already_linked",
                    "this Google account is already linked to a different account",
                ));
            }
            // Idempotent re-link of the same subject to the same account.
            if let Some(row) = db
                .external_identities
                .iter_mut()
                .find(|i| i.id == existing.id)
            {
                row.last_used_at = Some(now());
                row.email_snapshot = identity.email.clone();
                row.email_verified = identity.email_verified;
            }
            return Ok(existing);
        }
        let row = ExternalIdentity {
            id: new_id(),
            user_id: user_id.clone(),
            provider: GOOGLE_PROVIDER.into(),
            subject: identity.subject.clone(),
            email_snapshot: identity.email.clone(),
            email_verified: identity.email_verified,
            created_at: now(),
            last_used_at: Some(now()),
        };
        db.external_identities.push(row.clone());
        db.audit(
            Some(&current),
            "auth.google_link",
            "user",
            Some(&user_id),
            "google identity linked",
        );
        Ok(row)
    })?;
    Ok(Json(json!({
        "ok": true,
        "identity": {
            "provider": linked.provider,
            "email": linked.email_snapshot,
            "linked_at": linked.created_at,
        },
    })))
}

/// List the authenticated account's external identities. Subject is
/// omitted (data minimization); it is not needed by clients.
async fn list_identities(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let user = authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    let items: Vec<Value> = db
        .external_identities
        .iter()
        .filter(|i| i.user_id == user.id)
        .map(|i| {
            json!({
                "provider": i.provider,
                "email": i.email_snapshot,
                "linked_at": i.created_at,
                "last_used_at": i.last_used_at,
            })
        })
        .collect();
    Ok(Json(json!({
        "items": items,
        "has_password": user.password_hash.is_some(),
    })))
}

#[derive(Deserialize, Default)]
struct UnlinkBody {
    current_password: Option<String>,
}

/// Unlink Google from the authenticated account. Requires recent
/// reauth and refuses to remove the last login method (no password and
/// no other identity). Audited.
async fn google_unlink(
    State(state): State<Arc<AppState>>,
    connect: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult {
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone().unwrap_or_default();
    let parsed: UnlinkBody = if body.is_empty() {
        UnlinkBody::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| bad("invalid request body"))?
    };
    let ip = client_ip(&state, &headers, &connect);
    if !state.rate_ok(&[
        (&format!("google-unlink:{}:{ip}", user.id), 10),
        (&format!("google-unlink-ip:{ip}"), 30),
    ]) {
        return Err(rate_limited());
    }
    check_recent_reauth(
        &state,
        &user,
        &session_id,
        parsed.current_password.as_deref(),
    )?;
    let expected_hash = user.password_hash.clone();
    let user_id = user.id.clone();
    transact(&state, |db| {
        revalidate_user_session(db, &user, Some(&session_id))?;
        let current = db.users.iter().find(|u| u.id == user_id).cloned().unwrap();
        if current.password_hash != expected_hash {
            return Err(err(
                StatusCode::UNAUTHORIZED,
                "reauth_required",
                "enter your current password to continue",
            ));
        }
        let google_rows: Vec<String> = db
            .external_identities
            .iter()
            .filter(|i| i.user_id == user_id && i.provider == GOOGLE_PROVIDER)
            .map(|i| i.id.clone())
            .collect();
        if google_rows.is_empty() {
            return Err(not_found("google identity"));
        }
        let other_identities = db
            .external_identities
            .iter()
            .filter(|i| i.user_id == user_id && i.provider != GOOGLE_PROVIDER)
            .count();
        if current.password_hash.is_none() && other_identities == 0 {
            return Err(err(
                StatusCode::CONFLICT,
                "last_login_method",
                "this is your only sign-in method; set a password before unlinking Google",
            ));
        }
        db.external_identities
            .retain(|i| !google_rows.contains(&i.id));
        db.audit(
            Some(&current),
            "auth.google_unlink",
            "user",
            Some(&user_id),
            "google identity unlinked",
        );
        Ok(())
    })?;
    Ok(Json(json!({ "ok": true })))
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
        Some("cost") => items.sort_by_key(|p| p.demo_credit_cost),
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

async fn list_announcements(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    authenticate(&state, &headers).await?;
    let db = state.store.read_db();
    let mut items: Vec<Announcement> = db
        .announcements
        .iter()
        .filter(|a| a.active)
        .cloned()
        .collect();
    items.sort_by_key(|x| std::cmp::Reverse(x.created_at));
    Ok(Json(json!({ "items": items })))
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
    let volume: f64 = runs.iter().map(|r| r.simulated_usdt_amount).sum();
    let mut breakdown = Vec::new();
    for network in ["trc20", "erc20", "bep20"] {
        let subset: Vec<&&SimulationRun> = runs.iter().filter(|r| r.network == network).collect();
        breakdown.push(json!({
            "network": network,
            "runs": subset.len(),
            "simulated_volume": subset.iter().map(|r| r.simulated_usdt_amount).sum::<f64>(),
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
            "simulated_volume": subset.iter().map(|r| r.simulated_usdt_amount).sum::<f64>(),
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
        "contains_demonstration_data": user.is_demonstration_account,
    })))
}

/* ---------------- simulations ---------------- */

#[derive(Deserialize)]
struct RunSimulationBody {
    product_id: String,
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
        .ok_or_else(|| bad("Idempotency-Key header is required for simulation runs"))?;
    let fingerprint = crate::db::sha256_hex(format!("simulation:{}", body.product_id).as_bytes());
    // One SQL transaction: idempotency check, balance debit, ledger entry,
    // simulation record, notification and idempotency record commit or
    // roll back together. Concurrent duplicates serialize on BEGIN
    // IMMEDIATE, so a second request replays instead of double-spending.
    let response = transact(&state, |db| {
        revalidate_user_session(db, &user, session_id.as_deref())?;
        match db.idempotent_replay("simulation", &key, &user.id, &fingerprint) {
            Ok(Some(replay)) => return Ok(replay),
            Ok(None) => {}
            Err(e) => return Err(err(StatusCode::CONFLICT, "idempotency_conflict", e)),
        }
        if let Some(settings) = &db.settings {
            if !settings.feature_flags.simulator_enabled && !user.role.is_admin() {
                return Err(forbidden(
                    "the simulator is currently disabled by the administrator",
                ));
            }
        }
        let product = db
            .products
            .iter()
            .find(|p| p.id == body.product_id && p.active)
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
        let run_id = new_id();
        db.apply_credit_delta(
            &user.id,
            -product.demo_credit_cost,
            "simulation_spend",
            &format!(
                "Local simulation: {} (fictional demo credits)",
                product.name
            ),
            Some(&run_id),
            Some(&user.id),
        )
        .map_err(|e| err(StatusCode::PAYMENT_REQUIRED, "insufficient_demo_credits", e))?;
        let run = SimulationRun {
            id: run_id,
            reference: reference("SIM"),
            user_id: user.id.clone(),
            product_id: product.id.clone(),
            product_name: product.name.clone(),
            network: product.network.clone(),
            mode: "local_simulation".into(),
            simulated_usdt_amount: product.simulated_usdt_amount,
            demo_credits_spent: product.demo_credit_cost,
            status: "completed".into(),
            steps: crate::simulator::educational_steps(&product),
            created_at: now(),
        };
        db.simulations.push(run.clone());
        db.notify(
            &user.id,
            "Simulation completed",
            &format!(
                "{} — {} simulated USDT (fictional, local only). Reference {}",
                product.name, product.simulated_usdt_amount, run.reference
            ),
            "success",
        );
        let wallet = db
            .wallets
            .iter()
            .find(|w| w.user_id == user.id)
            .cloned()
            .unwrap();
        let response = json!({ "run": run, "wallet": wallet });
        db.record_idempotency("simulation", &key, &user.id, &fingerprint, response.clone());
        Ok(response)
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
    let wallet = db
        .wallets
        .iter()
        .find(|w| w.user_id == user.id)
        .cloned()
        .unwrap_or(Wallet {
            user_id: user.id.clone(),
            demo_credit_balance: 0,
            updated_at: now(),
        });
    Ok(Json(json!({ "wallet": wallet })))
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

#[derive(Deserialize)]
struct CreditRequestBody {
    amount: i64,
    reason: String,
}

async fn create_credit_request(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<CreditRequestBody>,
) -> ApiResult {
    let (user, claims) = authenticate_claims(&state, &headers).await?;
    let session_id = claims.sid.clone();
    let key = idempotency_key(&headers).ok_or_else(|| bad("Idempotency-Key header is required"))?;
    if body.amount <= 0 || body.amount > 100_000 {
        return Err(bad("amount must be between 1 and 100,000 demo credits"));
    }
    if body.reason.trim().len() < 4 {
        return Err(bad("give a short reason for the request"));
    }
    let fingerprint = crate::db::sha256_hex(
        format!("credit_request:{}:{}", body.amount, body.reason.trim()).as_bytes(),
    );
    let response = transact(&state, |db| {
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
        }
        let request = CreditRequest {
            id: new_id(),
            user_id: user.id.clone(),
            amount: body.amount,
            reason: body.reason.trim().to_string(),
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
    })?;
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
    let items: Vec<SubscriptionPlan> = db.plans.iter().filter(|p| p.active).cloned().collect();
    Ok(Json(json!({ "items": items })))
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

fn process_verified_payment(state: &AppState, payload: &WebhookBody) -> ApiResult {
    // One SQL transaction: event uniqueness, invoice state, entitlement,
    // notification and audit commit or roll back together. Concurrent
    // duplicate webhooks serialize; the second replays as already
    // processed and cannot grant a second entitlement.
    enum Outcome {
        Ok(Value),
        Mismatch,
        Closed(String),
    }
    let provider_name = state.provider.name().to_string();
    let outcome = transact(state, |db| {
        expire_invoices(db);
        let idx = db
            .invoices
            .iter()
            .position(|i| i.reference == payload.reference)
            .ok_or_else(|| not_found("invoice"))?;
        let invoice = db.invoices[idx].clone();
        if invoice.status == "verified_paid" {
            return Ok(Outcome::Ok(
                json!({ "ok": true, "already_processed": true }),
            ));
        }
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
            return Ok(Outcome::Mismatch);
        }
        if payload.status != "paid" {
            return Ok(Outcome::Ok(
                json!({ "ok": true, "ignored_status": payload.status }),
            ));
        }
        if invoice.status == "expired" || invoice.status == "rejected" {
            return Ok(Outcome::Closed(invoice.status.clone()));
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
            return Ok(Outcome::Ok(
                json!({ "ok": true, "already_processed": true }),
            ));
        }
        db.payment_events.push(PaymentEventRecord {
            id: new_id(),
            provider: provider_name.clone(),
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
        let plan_days = db
            .plans
            .iter()
            .find(|p| p.id == invoice.plan_id)
            .map(|p| p.duration_days)
            .unwrap_or(30);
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
            &format!("Payment for {} was independently verified; Pro access is active. This bought software access only — no tokens or demo credits.",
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
        Ok(Outcome::Ok(json!({ "ok": true })))
    })?;
    match outcome {
        Outcome::Ok(value) => {
            state.emit("payment");
            Ok(Json(value))
        }
        Outcome::Mismatch => Err(bad("webhook amount/currency does not match invoice")),
        Outcome::Closed(status) => Err(err(
            StatusCode::CONFLICT,
            "invoice_closed",
            format!("invoice is {status}; payment requires manual refund handling"),
        )),
    }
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
            "test payment simulation is disabled (requires local test-double provider and ALLOW_TEST_PAYMENTS=1)"));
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
            "test payment simulation requires an explicitly configured webhook secret",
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
    let _ = process_verified_payment(&state, &payload)?;
    let db = state.store.read_db();
    let updated = db.invoices.iter().find(|i| i.id == id).cloned().unwrap();
    Ok(Json(json!({ "invoice": updated, "test_event": true })))
}

/* ---------------- admin ---------------- */
// RBAC matrix (Phase 6C):
// - admin + super_admin: stats, products CRUD/reorder, announcements,
//   users list/simulations, credit-request list/review (not own),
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

#[derive(Deserialize)]
struct ProductBody {
    name: Option<String>,
    network: Option<String>,
    simulated_usdt_amount: Option<f64>,
    demo_credit_cost: Option<i64>,
    description: Option<String>,
    icon: Option<String>,
    active: Option<bool>,
    sort_order: Option<i64>,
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
            "simulated amount must be finite, greater than 0 and at most 1,000,000,000",
        ));
    }
    if !(0..=1_000_000).contains(&candidate.demo_credit_cost) {
        return Err(bad("demo credit cost must be between 0 and 1,000,000"));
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
        let candidate = Product {
            id: new_id(),
            name: body
                .name
                .clone()
                .map(|s| s.trim().to_string())
                .unwrap_or_default(),
            network: body.network.clone().unwrap_or_else(|| "trc20".into()),
            simulated_usdt_amount: body.simulated_usdt_amount.unwrap_or(1000.0),
            demo_credit_cost: body.demo_credit_cost.unwrap_or(60),
            description: body.description.clone().unwrap_or_default(),
            icon: body.icon.clone().unwrap_or_else(|| "zap".into()),
            active: body.active.unwrap_or(true),
            sort_order: body
                .sort_order
                .unwrap_or_else(|| db.products.iter().map(|p| p.sort_order).max().unwrap_or(0) + 1),
            created_at: now(),
            updated_at: now(),
        };
        validate_product(&candidate)?;
        db.products.push(candidate.clone());
        db.audit(
            Some(&admin),
            "admin.product_create",
            "product",
            Some(&candidate.id),
            candidate.name.clone(),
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
            candidate.demo_credit_cost = cost;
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
        validate_product(&candidate)?;
        candidate.updated_at = now();
        db.products[idx] = candidate.clone();
        db.audit(
            Some(&admin),
            "admin.product_update",
            "product",
            Some(&id),
            format!(
                "{} active={} cost={}",
                candidate.name, candidate.active, candidate.demo_credit_cost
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
        for (index, id) in body.ids.iter().enumerate() {
            if let Some(product) = db.products.iter_mut().find(|p| &p.id == id) {
                product.sort_order = (index + 1) as i64;
                product.updated_at = now();
            }
        }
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
        .filter(|u| q.matches(&format!("{} {} {}", u.full_name, u.email, u.role.as_str())))
        .map(PublicUser::from)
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
        return Err(forbidden("you cannot adjust your own demo credits"));
    }
    let key = idempotency_key(&headers).ok_or_else(|| bad("Idempotency-Key header is required"))?;
    if body.amount == 0 || body.amount.abs() > 1_000_000 {
        return Err(bad(
            "amount must be non-zero and within ±1,000,000 demo credits",
        ));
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
            "Demo credits adjusted",
            &format!(
                "An administrator {} {} fictional demo credits. Reason: {}",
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
            format!("{} demo credits: {}", body.amount, body.reason.trim()),
        );
        let wallet = db
            .wallets
            .iter()
            .find(|w| w.user_id == body.user_id)
            .cloned()
            .unwrap();
        let response = json!({ "wallet": wallet, "entry": entry });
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
    let mut items: Vec<CreditRequest> = db
        .credit_requests
        .iter()
        .filter(|r| q.status.as_deref().map(|s| r.status == s).unwrap_or(true))
        .cloned()
        .collect();
    items.sort_by_key(|x| std::cmp::Reverse(x.created_at));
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
    if body.note.as_deref().map(|n| n.len() > 500).unwrap_or(false) {
        return Err(bad("review note is too long"));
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
        db.credit_requests[idx].review_note = body.note.clone();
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
                "{} fictional demo credits — {}",
                request.amount,
                body.note
                    .clone()
                    .unwrap_or_else(|| "reviewed by administrator".into())
            ),
            if approve { "success" } else { "warning" },
        );
        db.audit(
            Some(&admin),
            "admin.credit_request_review",
            "credit_request",
            Some(&id),
            format!("{} {} demo credits", updated.status, request.amount),
        );
        Ok(updated)
    })?;
    state.emit("credits");
    Ok(Json(json!({ "request": updated })))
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
        db.invoices[idx].status = if action == "reject" {
            "rejected"
        } else {
            "refunded"
        }
        .into();
        let updated = db.invoices[idx].clone();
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
        validate_settings(&candidate)?;
        candidate.updated_at = now();
        db.settings = Some(candidate.clone());
        db.audit(
            Some(&admin),
            "admin.settings_update",
            "system_settings",
            None,
            format!(
                "maintenance={} banner={:?}",
                candidate.maintenance_mode, candidate.announcement_banner
            ),
        );
        Ok(candidate)
    })?;
    state.emit("settings");
    Ok(Json(json!({ "settings": updated })))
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
}

fn validate_announcement(candidate: &Announcement) -> Result<(), ApiErr> {
    if candidate.title.trim().len() < 3 || candidate.title.len() > 200 {
        return Err(bad("announcement title must be 3-200 characters"));
    }
    if candidate.body.trim().len() < 3 || candidate.body.len() > 5000 {
        return Err(bad("announcement body must be 3-5000 characters"));
    }
    Ok(())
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
            created_at: now(),
            updated_at: now(),
        };
        validate_announcement(&candidate)?;
        db.announcements.push(candidate.clone());
        // Fan out to every user's notification center.
        let user_ids: Vec<String> = db.users.iter().map(|u| u.id.clone()).collect();
        for user_id in user_ids {
            db.notify(&user_id, &candidate.title, &candidate.body, "announcement");
        }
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
    Ok(Json(json!({ "items": db.plans })))
}

#[derive(Deserialize)]
struct PlanBody {
    name: Option<String>,
    price_amount: Option<String>,
    price_currency: Option<String>,
    duration_days: Option<i64>,
    description: Option<String>,
    active: Option<bool>,
    /// Validated for bounds if sent; plans have no stored features field
    /// in this schema, so a non-empty value is rejected rather than
    /// silently dropped.
    features: Option<Vec<String>>,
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
    if !price.is_finite() || !(0.0..=1_000_000.0).contains(&price) {
        return Err(bad(
            "price amount must be finite and between 0 and 1,000,000",
        ));
    }
    if candidate.price_currency.len() != 3
        || !candidate
            .price_currency
            .chars()
            .all(|c| c.is_ascii_uppercase())
    {
        return Err(bad("price currency must be a 3-letter code"));
    }
    if !(1..=3650).contains(&candidate.duration_days) {
        return Err(bad("duration must be 1-3650 days"));
    }
    if candidate.description.len() > 2000 {
        return Err(bad("description is too long"));
    }
    Ok(())
}

fn validate_plan_features(features: &Option<Vec<String>>) -> Result<(), ApiErr> {
    if let Some(features) = features {
        if features.len() > 20 || features.iter().any(|f| f.is_empty() || f.len() > 100) {
            return Err(bad("features must be at most 20 items of 1-100 characters"));
        }
        if !features.is_empty() {
            return Err(bad("plan features are not supported by this schema"));
        }
    }
    Ok(())
}

async fn admin_update_plan(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(body): Json<PlanBody>,
) -> ApiResult {
    let admin = require_super(&state, &headers).await?;
    admin_rate_ok(&state, &admin)?;
    validate_plan_features(&body.features)?;
    let updated = transact(&state, |db| {
        let admin = revalidate_actor(db, &admin, true)?;
        let idx = db
            .plans
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| not_found("plan"))?;
        let mut candidate = db.plans[idx].clone();
        if let Some(v) = &body.name {
            candidate.name = v.trim().to_string();
        }
        if let Some(v) = &body.price_amount {
            candidate.price_amount = v.trim().to_string();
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
        if let Some(v) = body.active {
            candidate.active = v;
        }
        validate_plan(&candidate)?;
        db.plans[idx] = candidate.clone();
        db.audit(
            Some(&admin),
            "admin.plan_update",
            "subscription_plan",
            Some(&id),
            format!(
                "{} {} {}",
                candidate.name, candidate.price_amount, candidate.price_currency
            ),
        );
        Ok(candidate)
    })?;
    state.emit("plans");
    Ok(Json(json!({ "plan": updated })))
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
            auth_version: 0,
            subscription_tier: "free".into(),
            subscription_expires_at: None,
            is_demonstration_account: false,
            created_at: now(),
            last_login_at: None,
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

    fn product() -> Product {
        Product {
            id: "p1".into(),
            name: "Starter".into(),
            network: "trc20".into(),
            simulated_usdt_amount: 1000.0,
            demo_credit_cost: 60,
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
        };
        assert!(validate_plan(&plan("0")).is_ok());
        assert!(validate_plan(&plan("9.99")).is_ok());
        for price in ["NaN", "inf", "-inf", "-1", "1000001", "abc", ""] {
            assert!(validate_plan(&plan(price)).is_err(), "{price}");
        }
        assert!(validate_plan_features(&None).is_ok());
        assert!(validate_plan_features(&Some(vec![])).is_ok());
        assert!(validate_plan_features(&Some(vec!["x".into()])).is_err());
        assert!(validate_plan_features(&Some(vec!["x".repeat(101)])).is_err());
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

    /* ---- Google sign-in (Phase 6E) ---- */

    use crate::google::test_support::*;

    fn google_state(enabled: bool) -> Arc<AppState> {
        google_state_with(
            enabled,
            crate::google::GoogleVerifier::new(Arc::new(StaticJwksProvider {
                keys: vec![jwks_key(KID_1), jwks_key(KID_2)],
                fail: false,
            })),
        )
    }

    fn google_state_with(enabled: bool, verifier: crate::google::GoogleVerifier) -> Arc<AppState> {
        google_state_full(
            enabled,
            verifier,
            Arc::new(StaticTokenExchanger::failure(
                crate::google::GoogleTokenError::Unavailable,
            )),
            Some(DESKTOP_CLIENT_SECRET),
        )
    }

    fn google_state_full(
        enabled: bool,
        verifier: crate::google::GoogleVerifier,
        exchanger: Arc<dyn crate::google::GoogleTokenExchanger>,
        desktop_client_secret: Option<&str>,
    ) -> Arc<AppState> {
        let dir = std::env::temp_dir().join(format!("tetherlab-6e-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = Store::load(dir.join("store.db"));
        let google = crate::google::GoogleConfig {
            enabled,
            web_client_id: Some(WEB_CLIENT_ID.to_string()),
            desktop_client_id: Some(DESKTOP_CLIENT_ID.to_string()),
            desktop_client_secret: desktop_client_secret.map(str::to_string),
        };
        Arc::new(AppState::new(
            store,
            AuthConfig::for_test_with_exchanger(google, Arc::new(verifier), exchanger),
            Box::new(crate::payments::LocalTestDoubleProvider),
        ))
    }

    /// State whose token exchanger returns `result`, plus the capture
    /// log of what would have been sent to Google.
    fn google_exchange_state(
        result: Result<String, crate::google::GoogleTokenError>,
        desktop_client_secret: Option<&str>,
    ) -> (Arc<AppState>, Arc<std::sync::Mutex<Vec<CapturedExchange>>>) {
        let exchanger = Arc::new(match result {
            Ok(id_token) => StaticTokenExchanger::success(id_token),
            Err(e) => StaticTokenExchanger::failure(e),
        });
        let captured = exchanger.captured.clone();
        let state = google_state_full(
            true,
            crate::google::GoogleVerifier::new(Arc::new(StaticJwksProvider {
                keys: vec![jwks_key(KID_1), jwks_key(KID_2)],
                fail: false,
            })),
            exchanger,
            desktop_client_secret,
        );
        (state, captured)
    }

    fn exchange_body(nonce: &str) -> GoogleDesktopExchangeBody {
        GoogleDesktopExchangeBody {
            code: "4/0AY0e-g7_test-code.value~1".into(),
            code_verifier: "v".repeat(64),
            redirect_uri: "http://127.0.0.1:54321/callback".into(),
            nonce: nonce.into(),
        }
    }

    async fn run_exchange(
        state: &Arc<AppState>,
        headers: HeaderMap,
        body: GoogleDesktopExchangeBody,
    ) -> (StatusCode, HeaderMap, Value) {
        match google_desktop_exchange(State(state.clone()), None, headers, Json(body)).await {
            Ok(response) => body_json(response).await,
            Err(e) => body_json(e.into_response()).await,
        }
    }

    async fn body_json(response: Response) -> (StatusCode, HeaderMap, Value) {
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = axum::body::to_bytes(response.into_body(), 1_000_000)
            .await
            .unwrap();
        let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, headers, value)
    }

    fn set_cookies(headers: &HeaderMap) -> Vec<String> {
        headers
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok().map(str::to_string))
            .collect()
    }

    /// GET challenge, then POST web login with the double-submit header.
    async fn web_login(
        state: &Arc<AppState>,
        credential: String,
    ) -> (StatusCode, HeaderMap, Value) {
        let challenge =
            match google_web_challenge(State(state.clone()), None, HeaderMap::new()).await {
                Ok(response) => response,
                Err(e) => return body_json(e.into_response()).await,
            };
        let (_, headers, body) = body_json(challenge).await;
        let cookie = set_cookies(&headers)
            .into_iter()
            .find(|c| c.starts_with(GOOGLE_CHALLENGE_COOKIE_NAME))
            .expect("challenge cookie set");
        let cookie_pair = cookie.split(';').next().unwrap().to_string();
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, cookie_pair.parse().unwrap());
        headers.insert(
            "x-tetherlab-google-challenge",
            body["challenge"].as_str().unwrap().parse().unwrap(),
        );
        match google_web_login(
            State(state.clone()),
            None,
            headers,
            Json(GoogleWebBody { credential }),
        )
        .await
        {
            Ok(response) => body_json(response).await,
            Err(e) => body_json(e.into_response()).await,
        }
    }

    fn seed_local_user(state: &AppState, email: &str, password: &str) -> UserRecord {
        let hash = hash_password(password).unwrap();
        let email = email.to_string();
        transact(state, |db| {
            let user = UserRecord {
                id: new_id(),
                email: email.clone(),
                full_name: "Local User".into(),
                role: Role::User,
                status: "active".into(),
                email_verified: false,
                auth_provider: "local".into(),
                password_hash: Some(hash.clone()),
                firebase_subject: None,
                auth_version: 0,
                subscription_tier: "free".into(),
                subscription_expires_at: None,
                is_demonstration_account: false,
                created_at: now(),
                last_login_at: None,
            };
            db.users.push(user.clone());
            db.wallets.push(Wallet {
                user_id: user.id.clone(),
                demo_credit_balance: 0,
                updated_at: now(),
            });
            Ok(user)
        })
        .unwrap()
    }

    fn bearer_headers(state: &AppState, user: &UserRecord) -> HeaderMap {
        let issued = transact(state, |db| {
            let current = db.users.iter().find(|u| u.id == user.id).unwrap().clone();
            Ok(create_session(db, &current, ClientType::Browser))
        })
        .unwrap();
        let token = state
            .auth
            .issue_access_token(
                &user.id,
                &user.email,
                &user.role,
                &issued.session_id,
                user.auth_version,
            )
            .unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            header::AUTHORIZATION,
            format!("Bearer {token}").parse().unwrap(),
        );
        headers
    }

    #[tokio::test]
    async fn google_disabled_by_default_fails_closed() {
        let state = google_state(false);
        let config = public_config(State(state.clone())).await.0;
        assert_eq!(config["google_login_enabled"], json!(false));
        // Challenge and both logins are 503, never a silent fallback.
        let err = google_web_challenge(State(state.clone()), None, HeaderMap::new())
            .await
            .unwrap_err();
        assert_eq!(err.0, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(err.1, "google_login_disabled");
        let claims = TestClaims::valid(WEB_CLIENT_ID, "sub-1", "a@example.com");
        let (status, _, body) = web_login(&state, mint(&claims, KID_1)).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["error"]["code"], json!("google_login_disabled"));
        let err = google_desktop_login(
            State(state.clone()),
            None,
            HeaderMap::new(),
            Json(GoogleDesktopBody {
                id_token: mint(
                    &TestClaims::valid(DESKTOP_CLIENT_ID, "sub-1", "a@example.com"),
                    KID_1,
                ),
                nonce: "n-1".into(),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(err.0, StatusCode::SERVICE_UNAVAILABLE);
        assert!(state.store.read_db().external_identities.is_empty());
        assert!(state.store.read_db().users.is_empty());
    }

    #[tokio::test]
    async fn google_web_login_creates_normal_user_and_returning_signs_in() {
        let state = google_state(true);
        let config = public_config(State(state.clone())).await.0;
        assert_eq!(config["google_login_enabled"], json!(true));
        assert_eq!(config["google_web_client_id"], json!(WEB_CLIENT_ID));
        assert_eq!(config["google_desktop_client_id"], json!(DESKTOP_CLIENT_ID));

        // Promotion attempt via claims is ignored.
        let mut claims = TestClaims::valid(WEB_CLIENT_ID, "sub-g1", "g1@example.com");
        claims.role = Some("super_admin".into());
        claims.hd = Some("example.com".into());
        let token = mint(&claims, KID_1);
        // Without the challenge header: 403.
        let err = google_web_login(
            State(state.clone()),
            None,
            HeaderMap::new(),
            Json(GoogleWebBody {
                credential: token.clone(),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(err.0, StatusCode::FORBIDDEN);
        // Cross-site origin: 403 even with a challenge.
        let mut headers = HeaderMap::new();
        headers.insert(header::ORIGIN, "https://evil.example.com".parse().unwrap());
        let err = google_web_login(
            State(state.clone()),
            None,
            headers,
            Json(GoogleWebBody {
                credential: token.clone(),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(err.0, StatusCode::FORBIDDEN);

        let (status, headers, body) = web_login(&state, token.clone()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["user"]["role"], json!("user"));
        assert_eq!(body["user"]["auth_provider"], json!("google"));
        assert_eq!(body["expires_in"], json!(900));
        assert!(
            body.get("refresh_token").is_none(),
            "cookie client: no refresh in body"
        );
        let cookies = set_cookies(&headers);
        assert!(cookies
            .iter()
            .any(|c| c.starts_with(REFRESH_COOKIE_NAME) && c.contains("HttpOnly")));
        let user_id = body["user"]["id"].as_str().unwrap().to_string();
        {
            let db = state.store.read_db();
            assert_eq!(db.users.len(), 1);
            assert_eq!(db.external_identities.len(), 1);
            assert_eq!(db.external_identities[0].subject, "sub-g1");
            assert_eq!(
                db.wallets
                    .iter()
                    .find(|w| w.user_id == user_id)
                    .unwrap()
                    .demo_credit_balance,
                500,
                "register-mirroring welcome grant"
            );
            assert!(db
                .audit_logs
                .iter()
                .any(|a| a.action == "auth.google_register"));
        }
        // Returning sign-in: same account, no duplicates.
        let (status, _, body) = web_login(&state, token).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["user"]["id"], json!(user_id));
        let db = state.store.read_db();
        assert_eq!(db.users.len(), 1);
        assert_eq!(db.external_identities.len(), 1);
        assert!(db.external_identities[0].last_used_at.is_some());
    }

    #[tokio::test]
    async fn google_matching_email_conflict_never_merges_and_suspended_refused() {
        let state = google_state(true);
        let local = seed_local_user(&state, "taken@example.com", "Local-Pass-123");
        let claims = TestClaims::valid(WEB_CLIENT_ID, "sub-new", "taken@example.com");
        let (status, _, body) = web_login(&state, mint(&claims, KID_1)).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"]["code"], json!("account_link_required"));
        {
            let db = state.store.read_db();
            assert_eq!(db.users.len(), 1);
            assert!(db.external_identities.is_empty(), "no silent merge");
            assert_eq!(db.users[0].id, local.id);
        }

        // Suspended Google account is refused.
        let claims = TestClaims::valid(WEB_CLIENT_ID, "sub-sus", "sus@example.com");
        let token = mint(&claims, KID_1);
        let (status, _, _) = web_login(&state, token.clone()).await;
        assert_eq!(status, StatusCode::OK);
        transact(&state, |db| {
            let user = db
                .users
                .iter_mut()
                .find(|u| u.email == "sus@example.com")
                .unwrap();
            user.status = "suspended".into();
            Ok(())
        })
        .unwrap();
        let (status, _, _) = web_login(&state, token).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn google_desktop_login_nonce_and_body_refresh() {
        let state = google_state(true);
        let mut claims = TestClaims::valid(DESKTOP_CLIENT_ID, "sub-d1", "d1@example.com");
        claims.nonce = Some("nonce-123".into());
        let token = mint(&claims, KID_1);
        // Empty nonce: 400. Wrong nonce: 401.
        let err = google_desktop_login(
            State(state.clone()),
            None,
            HeaderMap::new(),
            Json(GoogleDesktopBody {
                id_token: token.clone(),
                nonce: " ".into(),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
        let err = google_desktop_login(
            State(state.clone()),
            None,
            HeaderMap::new(),
            Json(GoogleDesktopBody {
                id_token: token.clone(),
                nonce: "wrong".into(),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(err.0, StatusCode::UNAUTHORIZED);
        // Browser origin cannot claim the native refresh-in-body flow.
        let mut headers = HeaderMap::new();
        headers.insert(header::ORIGIN, "https://app.example.com".parse().unwrap());
        let err = google_desktop_login(
            State(state.clone()),
            None,
            headers,
            Json(GoogleDesktopBody {
                id_token: token.clone(),
                nonce: "nonce-123".into(),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(err.0, StatusCode::BAD_REQUEST);
        // Web-audience token on the desktop endpoint: 401 (aud exact).
        let mut web_claims = TestClaims::valid(WEB_CLIENT_ID, "sub-d1", "d1@example.com");
        web_claims.nonce = Some("nonce-123".into());
        let err = google_desktop_login(
            State(state.clone()),
            None,
            HeaderMap::new(),
            Json(GoogleDesktopBody {
                id_token: mint(&web_claims, KID_1),
                nonce: "nonce-123".into(),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(err.0, StatusCode::UNAUTHORIZED);
        // Success: refresh token in body like native login.
        let response = google_desktop_login(
            State(state.clone()),
            None,
            HeaderMap::new(),
            Json(GoogleDesktopBody {
                id_token: token,
                nonce: "nonce-123".into(),
            }),
        )
        .await
        .unwrap();
        let (status, _, body) = body_json(response).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["refresh_token"]
            .as_str()
            .is_some_and(|t| !t.is_empty()));
        assert_eq!(body["user"]["role"], json!("user"));
    }

    #[tokio::test]
    async fn google_link_requires_reauth_and_conflicts_across_accounts() {
        let state = google_state(true);
        let local = seed_local_user(&state, "link@example.com", "Local-Pass-123");
        let headers = bearer_headers(&state, &local);
        let claims = TestClaims::valid(WEB_CLIENT_ID, "sub-link", "link@example.com");
        let token = mint(&claims, KID_1);
        let link = |password: Option<String>| GoogleLinkBody {
            credential: Some(token.clone()),
            id_token: None,
            nonce: None,
            client_type: None,
            current_password: password,
        };
        // No password / wrong password: reauth required.
        for password in [None, Some("Wrong-Pass-123".to_string())] {
            let err = google_link(
                State(state.clone()),
                None,
                headers.clone(),
                Json(link(password)),
            )
            .await
            .unwrap_err();
            assert_eq!(err.0, StatusCode::UNAUTHORIZED);
            assert_eq!(err.1, "reauth_required");
        }
        assert!(state.store.read_db().external_identities.is_empty());
        // Correct password links atomically.
        let body = google_link(
            State(state.clone()),
            None,
            headers.clone(),
            Json(link(Some("Local-Pass-123".to_string()))),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(body["identity"]["provider"], json!("google"));
        assert!(body["identity"].get("subject").is_none());
        // Idempotent re-link to the same account.
        let _ = google_link(
            State(state.clone()),
            None,
            headers.clone(),
            Json(link(Some("Local-Pass-123".to_string()))),
        )
        .await
        .unwrap();
        assert_eq!(state.store.read_db().external_identities.len(), 1);
        // Google sign-in now lands on the local account.
        let (status, _, body) = web_login(&state, token.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["user"]["id"], json!(local.id));
        // A different account cannot link the same Google subject.
        let other = seed_local_user(&state, "other@example.com", "Other-Pass-123");
        let other_headers = bearer_headers(&state, &other);
        let err = google_link(
            State(state.clone()),
            None,
            other_headers,
            Json(link(Some("Other-Pass-123".to_string()))),
        )
        .await
        .unwrap_err();
        assert_eq!(err.0, StatusCode::CONFLICT);
        assert_eq!(err.1, "identity_already_linked");
    }

    #[tokio::test]
    async fn identities_list_and_unlink_rules() {
        let state = google_state(true);
        // Google-only account: unlink refused (last login method), even
        // with a fresh session.
        let claims = TestClaims::valid(WEB_CLIENT_ID, "sub-only", "only@example.com");
        let (status, _, body) = web_login(&state, mint(&claims, KID_1)).await;
        assert_eq!(status, StatusCode::OK);
        let google_user: UserRecord = state
            .store
            .read_db()
            .users
            .iter()
            .find(|u| u.id == body["user"]["id"].as_str().unwrap())
            .unwrap()
            .clone();
        let headers = bearer_headers(&state, &google_user);
        let list = list_identities(State(state.clone()), headers.clone())
            .await
            .unwrap()
            .0;
        assert_eq!(list["items"][0]["provider"], json!("google"));
        assert_eq!(list["items"][0]["email"], json!("only@example.com"));
        assert!(list["items"][0].get("subject").is_none());
        let err = google_unlink(
            State(state.clone()),
            None,
            headers.clone(),
            Bytes::from("{}"),
        )
        .await
        .unwrap_err();
        assert_eq!(err.0, StatusCode::CONFLICT);
        assert_eq!(err.1, "last_login_method");
        assert_eq!(state.store.read_db().external_identities.len(), 1);

        // Stale session (>10 min) for a Google-only account cannot link.
        transact(&state, |db| {
            for session in db.sessions.iter_mut() {
                if session.user_id == google_user.id {
                    session.created_at = now() - Duration::seconds(3600);
                }
            }
            Ok(())
        })
        .unwrap();
        let claims2 = TestClaims::valid(WEB_CLIENT_ID, "sub-second", "only@example.com");
        let err = google_link(
            State(state.clone()),
            None,
            headers.clone(),
            Json(GoogleLinkBody {
                credential: Some(mint(&claims2, KID_1)),
                id_token: None,
                nonce: None,
                client_type: None,
                current_password: None,
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(err.1, "reauth_required");

        // Password account with linked Google: unlink needs the password,
        // then succeeds and is audited.
        let local = seed_local_user(&state, "unlink@example.com", "Local-Pass-123");
        let local_headers = bearer_headers(&state, &local);
        let claims3 = TestClaims::valid(WEB_CLIENT_ID, "sub-unlink", "unlink@example.com");
        let _ = google_link(
            State(state.clone()),
            None,
            local_headers.clone(),
            Json(GoogleLinkBody {
                credential: Some(mint(&claims3, KID_1)),
                id_token: None,
                nonce: None,
                client_type: None,
                current_password: Some("Local-Pass-123".into()),
            }),
        )
        .await
        .unwrap();
        let err = google_unlink(
            State(state.clone()),
            None,
            local_headers.clone(),
            Bytes::from("{}"),
        )
        .await
        .unwrap_err();
        assert_eq!(err.1, "reauth_required");
        let body = google_unlink(
            State(state.clone()),
            None,
            local_headers.clone(),
            Bytes::from(r#"{"current_password":"Local-Pass-123"}"#),
        )
        .await
        .unwrap()
        .0;
        assert_eq!(body["ok"], json!(true));
        {
            let db = state.store.read_db();
            assert!(!db.external_identities.iter().any(|i| i.user_id == local.id));
            assert!(db
                .audit_logs
                .iter()
                .any(|a| a.action == "auth.google_unlink"));
        }
        // Unlinking again: 404.
        let err = google_unlink(
            State(state.clone()),
            None,
            local_headers,
            Bytes::from(r#"{"current_password":"Local-Pass-123"}"#),
        )
        .await
        .unwrap_err();
        assert_eq!(err.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn google_jwks_unavailable_is_503_not_401() {
        let state = google_state_with(true, verifier_unavailable());
        let claims = TestClaims::valid(WEB_CLIENT_ID, "sub-1", "a@example.com");
        let (status, _, body) = web_login(&state, mint(&claims, KID_1)).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert_eq!(body["error"]["code"], json!("google_keys_unavailable"));
        assert!(state.store.read_db().users.is_empty());
    }

    /* ---- desktop code exchange (server-held secret) ---- */

    #[tokio::test]
    async fn google_desktop_exchange_success_issues_native_session() {
        let mut claims = TestClaims::valid(DESKTOP_CLIENT_ID, "sub-x1", "x1@example.com");
        claims.nonce = Some("nonce-exchange-1".into());
        let id_token = mint(&claims, KID_1);
        let (state, captured) =
            google_exchange_state(Ok(id_token.clone()), Some(DESKTOP_CLIENT_SECRET));
        let (status, _, body) =
            run_exchange(&state, HeaderMap::new(), exchange_body("nonce-exchange-1")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["user"]["role"], json!("user"));
        assert_eq!(body["user"]["auth_provider"], json!("google"));
        assert!(body["refresh_token"]
            .as_str()
            .is_some_and(|t| !t.is_empty()));
        assert_eq!(body["expires_in"], json!(900));
        // Exactly what was sent to (mock) Google: code, verifier,
        // redirect, desktop client ID and the server-held secret.
        let captured = captured.lock().unwrap();
        assert_eq!(captured.len(), 1);
        assert_eq!(captured[0].code, "4/0AY0e-g7_test-code.value~1");
        assert_eq!(captured[0].code_verifier, "v".repeat(64));
        assert_eq!(captured[0].redirect_uri, "http://127.0.0.1:54321/callback");
        assert_eq!(captured[0].client_id, DESKTOP_CLIENT_ID);
        assert_eq!(captured[0].client_secret, DESKTOP_CLIENT_SECRET);
        drop(captured);
        // Nothing sensitive comes back to the client.
        let rendered = body.to_string();
        for secret in [
            DESKTOP_CLIENT_SECRET,
            "4/0AY0e-g7_test-code.value~1",
            &"v".repeat(64),
            id_token.as_str(),
        ] {
            assert!(!rendered.contains(secret), "response leaked {secret}");
        }
        let db = state.store.read_db();
        assert_eq!(db.users.len(), 1);
        assert_eq!(db.external_identities.len(), 1);
        assert_eq!(db.external_identities[0].subject, "sub-x1");
    }

    #[tokio::test]
    async fn google_desktop_exchange_secret_missing_503_other_flows_unaffected() {
        let mut claims = TestClaims::valid(DESKTOP_CLIENT_ID, "sub-x2", "x2@example.com");
        claims.nonce = Some("nonce-exchange-2".into());
        let id_token = mint(&claims, KID_1);
        // Google enabled + desktop ID set, but no server secret.
        let (state, captured) = google_exchange_state(Ok(id_token.clone()), None);
        let config = public_config(State(state.clone())).await.0;
        assert_eq!(config["google_login_enabled"], json!(true));
        assert_eq!(config["google_desktop_exchange_enabled"], json!(false));
        let (status, _, body) =
            run_exchange(&state, HeaderMap::new(), exchange_body("nonce-exchange-2")).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert_eq!(
            body["error"]["code"],
            json!("google_desktop_exchange_unavailable")
        );
        assert!(
            captured.lock().unwrap().is_empty(),
            "Google must not be contacted without the secret"
        );
        assert!(state.store.read_db().users.is_empty());
        // Other flows unaffected: direct desktop ID-token login works.
        let response = google_desktop_login(
            State(state.clone()),
            None,
            HeaderMap::new(),
            Json(GoogleDesktopBody {
                id_token,
                nonce: "nonce-exchange-2".into(),
            }),
        )
        .await
        .unwrap();
        let (status, _, body) = body_json(response).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert!(body["refresh_token"]
            .as_str()
            .is_some_and(|t| !t.is_empty()));
    }

    #[tokio::test]
    async fn google_desktop_exchange_rejects_bad_redirect_and_shapes() {
        let (state, captured) =
            google_exchange_state(Ok("unused".into()), Some(DESKTOP_CLIENT_SECRET));
        for redirect in [
            "https://127.0.0.1:54321/callback",
            "http://localhost:54321/callback",
            "http://[::1]:54321/callback",
            "http://127.0.0.2:54321/callback",
            "http://0.0.0.0:54321/callback",
            "http://user@127.0.0.1:54321/callback",
            "http://127.0.0.1:54321/callback?code=x",
            "http://127.0.0.1:54321/callback#fragment",
            "http://127.0.0.1:54321/callback/extra",
            "http://127.0.0.1:54321/callback/",
            "http://127.0.0.1/callback",
            "http://127.0.0.1:0/callback",
            "http://127.0.0.1:65536/callback",
            "http://127.0.0.1:054321/callback",
            "http://127.0.0.1:+54321/callback",
            "HTTP://127.0.0.1:54321/callback",
            "http://127.0.0.1:54321/CALLBACK",
            "http://127.0.0.1:54321",
            "",
        ] {
            let mut body = exchange_body("nonce-1");
            body.redirect_uri = redirect.into();
            let (status, _, resp) = run_exchange(&state, HeaderMap::new(), body).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{redirect}: {resp}");
            assert_eq!(resp["error"]["code"], json!("validation_error"));
        }
        // Boundary ports are valid.
        for redirect in [
            "http://127.0.0.1:1/callback",
            "http://127.0.0.1:65535/callback",
        ] {
            assert!(
                validate_desktop_redirect_uri(redirect).is_ok(),
                "{redirect}"
            );
        }
        // Bad code / verifier / nonce shapes.
        let mut bad_bodies = Vec::new();
        for code in ["", "has space", "bad!code", &"c".repeat(1025)] {
            let mut body = exchange_body("nonce-1");
            body.code = code.to_string();
            bad_bodies.push(body);
        }
        for verifier in [
            "v".repeat(42),
            "v".repeat(129),
            format!("{}+", "v".repeat(63)),
            format!("{}=", "v".repeat(63)),
        ] {
            let mut body = exchange_body("nonce-1");
            body.code_verifier = verifier;
            bad_bodies.push(body);
        }
        for nonce in ["", " ", "has space", &"n".repeat(256)] {
            bad_bodies.push(exchange_body(nonce));
        }
        for body in bad_bodies {
            let (status, _, resp) = run_exchange(&state, HeaderMap::new(), body).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{resp}");
        }
        assert!(
            captured.lock().unwrap().is_empty(),
            "invalid requests must never reach Google"
        );
        assert!(state.store.read_db().users.is_empty());
    }

    #[tokio::test]
    async fn google_desktop_exchange_google_error_sanitized() {
        for (error, status_expected, code_expected) in [
            (
                crate::google::GoogleTokenError::Invalid,
                StatusCode::UNAUTHORIZED,
                "google_exchange_failed",
            ),
            (
                crate::google::GoogleTokenError::Unavailable,
                StatusCode::SERVICE_UNAVAILABLE,
                "google_exchange_unavailable",
            ),
        ] {
            let (state, captured) = google_exchange_state(Err(error), Some(DESKTOP_CLIENT_SECRET));
            let (status, _, body) =
                run_exchange(&state, HeaderMap::new(), exchange_body("nonce-err")).await;
            assert_eq!(status, status_expected, "{body}");
            assert_eq!(body["error"]["code"], json!(code_expected));
            let rendered = body.to_string();
            for secret in [
                DESKTOP_CLIENT_SECRET,
                "4/0AY0e-g7_test-code.value~1",
                &"v".repeat(64),
                "nonce-err",
                "invalid_grant",
            ] {
                assert!(!rendered.contains(secret), "error leaked {secret}: {body}");
            }
            assert_eq!(captured.lock().unwrap().len(), 1);
            assert!(state.store.read_db().users.is_empty());
        }
    }

    #[tokio::test]
    async fn google_desktop_exchange_nonce_mismatch_and_browser_origin() {
        let mut claims = TestClaims::valid(DESKTOP_CLIENT_ID, "sub-x3", "x3@example.com");
        claims.nonce = Some("real-nonce".into());
        let (state, captured) =
            google_exchange_state(Ok(mint(&claims, KID_1)), Some(DESKTOP_CLIENT_SECRET));
        // Browser origin rejected like desktop login, before any exchange.
        let mut headers = HeaderMap::new();
        headers.insert(header::ORIGIN, "https://app.example.com".parse().unwrap());
        let (status, _, body) = run_exchange(&state, headers, exchange_body("real-nonce")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(captured.lock().unwrap().is_empty());
        // Nonce mismatch: exchange happens, verification refuses, and no
        // account/session is created.
        let (status, _, body) =
            run_exchange(&state, HeaderMap::new(), exchange_body("wrong-nonce")).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{body}");
        assert_eq!(captured.lock().unwrap().len(), 1);
        let db = state.store.read_db();
        assert!(db.users.is_empty());
        assert!(db.external_identities.is_empty());
        assert!(db.sessions.is_empty());
    }

    #[tokio::test]
    async fn google_desktop_exchange_email_collision_is_409_link_required() {
        let mut claims = TestClaims::valid(DESKTOP_CLIENT_ID, "sub-x4", "taken-x@example.com");
        claims.nonce = Some("nonce-x4".into());
        let (state, _captured) =
            google_exchange_state(Ok(mint(&claims, KID_1)), Some(DESKTOP_CLIENT_SECRET));
        let local = seed_local_user(&state, "taken-x@example.com", "Local-Pass-123");
        let (status, _, body) =
            run_exchange(&state, HeaderMap::new(), exchange_body("nonce-x4")).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"]["code"], json!("account_link_required"));
        let db = state.store.read_db();
        assert_eq!(db.users.len(), 1, "no silent merge or duplicate");
        assert_eq!(db.users[0].id, local.id);
        assert!(db.external_identities.is_empty());
        assert!(db.sessions.is_empty());
    }

    #[tokio::test]
    async fn google_desktop_secret_absent_from_public_config() {
        let state = google_state(true);
        let config = public_config(State(state.clone())).await.0;
        assert_eq!(config["google_desktop_exchange_enabled"], json!(true));
        let rendered = config.to_string();
        assert!(
            !rendered.contains(DESKTOP_CLIENT_SECRET),
            "public config leaked the desktop secret"
        );
        assert!(
            !rendered.to_ascii_lowercase().contains("secret"),
            "public config must not carry any secret field: {rendered}"
        );
    }
}
