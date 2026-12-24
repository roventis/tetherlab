//! TETHERLAB Android — Rust + Slint, same theme/style/design as the
//! desktop software, connected to the live website API
//! (https://tetherlab.gt.tc/api, incl. the InfinityFree AES challenge
//! handling inside the shared ApiClient). Reuses the desktop crate's
//! api/models/session/format/validation modules; only the layout is
//! adapted to phone portrait (rail -> bottom navigation).
//!
//! Boundaries: F USDT is fictional in-app value; Buy never asks for a
//! wallet address; password is never stored; Remember me saves email
//! only plus the rotating refresh token in app-private storage.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use slint::{ComponentHandle, Global, ModelRc, VecModel};
use tetherlab_desktop_native::api::{
    google_authorize_url, new_idempotency_key, new_pkce, parse_auth_callback, ApiClient,
};
use tetherlab_desktop_native::avatar::fetch_avatar_cached;
use tetherlab_desktop_native::format::{avatar_initials, format_date, format_number, status_label};
use tetherlab_desktop_native::models::*;
use tetherlab_desktop_native::session::{
    clear_session_entries, format_remember_pref, load_refresh_token, parse_remember_pref,
    persist_refresh_token, RememberPref, SecretStore,
};

pub mod update;

slint::include_modules!();

pub const API_BASE: &str = "https://tetherlab.gt.tc/api";

/// App-private file store (Android internal storage is sandboxed per
/// app). Holds the rotating refresh token only — never a password.
struct FileStore {
    dir: PathBuf,
}
impl SecretStore for FileStore {
    fn get(&self, user: &str) -> Result<Option<String>, String> {
        match std::fs::read_to_string(self.dir.join(format!("secret-{user}.txt"))) {
            Ok(v) if !v.trim().is_empty() => Ok(Some(v.trim().to_owned())),
            Ok(_) => Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }
    fn set(&self, user: &str, value: &str) -> Result<(), String> {
        if value.is_empty() || value.len() > 8192 {
            return Err("invalid session token".into());
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        std::fs::write(self.dir.join(format!("secret-{user}.txt")), value)
            .map_err(|e| e.to_string())
    }
    fn clear(&self, user: &str) -> Result<(), String> {
        let _ = std::fs::remove_file(self.dir.join(format!("secret-{user}.txt")));
        Ok(())
    }
}

/// In-app navigation history for the Android back button (v0.1.41):
/// back returns to the previous page instead of exiting the app.
/// Root (overview) back is handled by the caller (double-back exit).
#[derive(Debug, Clone, PartialEq)]
pub struct NavHistory {
    stack: Vec<String>,
}
impl NavHistory {
    pub fn new(root: &str) -> Self { Self { stack: vec![root.to_owned()] } }
    pub fn reset(&mut self, root: &str) { self.stack.clear(); self.stack.push(root.to_owned()); }
    pub fn current(&self) -> &str { self.stack.last().map(String::as_str).unwrap_or("overview") }
    /// Push a page; re-tapping the current tab is not a new entry.
    pub fn navigate(&mut self, route: &str) {
        if self.current() != route {
            self.stack.push(route.to_owned());
            // Cap history so a long session cannot grow it unbounded.
            if self.stack.len() > 32 { self.stack.remove(1); }
        }
    }
    /// Pop to the previous page. None at root (caller: exit flow).
    pub fn back(&mut self) -> Option<String> {
        if self.stack.len() > 1 {
            self.stack.pop();
            Some(self.current().to_owned())
        } else { None }
    }
    pub fn depth(&self) -> usize { self.stack.len() }
}

struct State {
    nav: NavHistory,
    last_root_back: Option<std::time::Instant>,
    api: Arc<ApiClient>,
    store: Arc<FileStore>,
    data_dir: PathBuf,
    config: Option<PublicConfig>,
    user: Option<User>,
    balance: f64,
    products: Vec<Product>,
    selected_duration: i64,
    selected_network: String,
    pending_buy: Option<(String, i64)>,
    tx_rows: Vec<RowData>,
    pending_update: Option<update::AndroidUpdate>,
    downloaded_apk: Option<PathBuf>,
    update_busy: bool,
}

static STATE: OnceLock<Mutex<State>> = OnceLock::new();
fn state() -> &'static Mutex<State> {
    STATE.get().expect("state init")
}
/// Poison-tolerant lock: a panic in one task must not crash-loop the app.
fn lock_state() -> std::sync::MutexGuard<'static, State> {
    state().lock().unwrap_or_else(|e| e.into_inner())
}
fn runtime() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap_or_else(|_| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("tokio runtime")
            })
    })
}
fn spawn<F: std::future::Future<Output = ()> + Send + 'static>(f: F) {
    runtime().spawn(f);
}

fn model(rows: Vec<RowData>) -> ModelRc<RowData> {
    ModelRc::new(VecModel::from(rows))
}
fn row(id: &str, title: &str, subtitle: &str, meta: &str, badge: &str, value: &str, detail: &str) -> RowData {
    RowData {
        id: id.into(), title: title.into(), subtitle: subtitle.into(), meta: meta.into(),
        badge: badge.into(), value: value.into(), detail: detail.into(),
        price_90: "".into(), price_180: "".into(), duration: 90, flag: false,
        amount: "".into(), network: "".into(), balance_label: "".into(), affordable: false,
    }
}

fn pref_read(name: &str) -> Option<String> {
    let dir = lock_state().data_dir.clone();
    std::fs::read_to_string(dir.join(name)).ok()
}
fn pref_write(name: &str, contents: &str) {
    let dir = lock_state().data_dir.clone();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join(name), contents);
}
fn remember_pref() -> RememberPref {
    parse_remember_pref(pref_read("remember.txt").as_deref())
}

fn set_error(app: &AppWindow, msg: &str) {
    app.set_error(msg.into());
    app.set_busy(false);
}
fn set_notice(app: &AppWindow, msg: &str) {
    app.set_notice(msg.into());
    app.set_error("".into());
    app.set_busy(false);
}

/// Never show raw server auth text ("missing bearer token") to the user.
fn friendly_error(msg: &str) -> String {
    let m = msg.to_lowercase();
    if m.contains("route not found") {
        // Live API older than the Google endpoint (deploy pending).
        return "Server update pending. Google sign-in will work once the server is updated — try again later.".into();
    }
    if m.contains("missing bearer") || m.contains("bearer token")
        || m.contains("unauthorized") || m.contains("invalid token")
        || m.contains("session expired") || m.contains("token expired") {
        "Your session expired. Please sign in again.".into()
    } else { msg.to_owned() }
}
fn is_auth_error(msg: &str) -> bool {
    let m = msg.to_lowercase();
    m.contains("missing bearer") || m.contains("bearer token")
        || m.contains("unauthorized") || m.contains("invalid token")
        || m.contains("session expired") || m.contains("token expired")
}
fn show_error(app: &AppWindow, msg: &str) {
    if is_auth_error(msg) {
        lock_state().user = None;
        app.set_screen("login".into());
    }
    app.set_error(friendly_error(msg).into());
    app.set_busy(false);
}

fn apply_user(app: &AppWindow, user: &User) {
    app.set_user_name(user.full_name.clone().into());
    app.set_user_email(user.email.clone().into());
    app.set_settings_name(user.full_name.clone().into());
    app.set_initials(avatar_initials(&user.full_name).into());
    load_avatar(app, user.avatar_url.as_deref());
}

/// Download+cache the Google profile photo async; initials stay until
/// it lands, and forever if there is no photo / fetch fails.
static AVATAR_URL: Mutex<Option<String>> = Mutex::new(None);
fn load_avatar(app: &AppWindow, url: Option<&str>) {
    let Some(url) = url.filter(|u| !u.is_empty()) else {
        app.set_avatar_loaded(false);
        *AVATAR_URL.lock().unwrap_or_else(|e| e.into_inner()) = None;
        return;
    };
    {
        let mut guard = AVATAR_URL.lock().unwrap_or_else(|e| e.into_inner());
        if guard.as_deref() == Some(url) && app.get_avatar_loaded() { return; }
        *guard = Some(url.to_owned());
    }
    let cache_dir = lock_state().data_dir.join("avatar-cache");
    let url = url.to_owned();
    let weak = app.as_weak();
    spawn(async move {
        if let Some(path) = fetch_avatar_cached(&url, cache_dir).await {
            let _ = weak.upgrade_in_event_loop(move |app| {
                if let Ok(image) = slint::Image::load_from_path(&path) {
                    app.set_avatar_image(image);
                    app.set_avatar_loaded(true);
                }
            });
        }
    });
}
/// Mini-card balance state (v0.1.44): affordable shows nothing extra;
/// insufficient shows only the exact shortfall ("Need 200 more").
fn product_balance_state(balance: f64, price: f64) -> (bool, String) {
    if balance >= price {
        (true, String::new())
    } else {
        (false, format!("Need {} more", format_number(price - balance)))
    }
}

/// Overview activity date without year ("22 Dec") so amount · duration
/// · date fits one clean line; History keeps the full date.
fn short_date(raw: &str) -> String {
    let full = format_date(raw);
    match full.rsplit_once(' ') {
        Some((head, year)) if year.len() == 4 && year.chars().all(|c| c.is_ascii_digit()) => {
            head.to_owned()
        }
        _ => full,
    }
}

fn apply_balance(app: &AppWindow) {
    let b = lock_state().balance;
    app.set_balance(format_number(b).into());
}
/// Networks present in the catalogue (dynamic: new admin products /
/// networks appear automatically), canonical order first, then A-Z.
/// A selected network with no products stays listed so its empty
/// state is reachable and the selection is never silently lost.
fn networks_from(products: &[Product], selected: &str) -> Vec<String> {
    let mut nets: Vec<String> = Vec::new();
    for p in products {
        let n = p.network.to_uppercase();
        if !n.is_empty() && !nets.contains(&n) { nets.push(n); }
    }
    if !selected.is_empty() && !nets.iter().any(|n| n == selected) {
        nets.push(selected.to_owned());
    }
    let rank = |n: &str| match n { "TRC20" => 0, "BEP20" => 1, "ERC20" => 2, _ => 3 };
    nets.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.cmp(b)));
    nets
}
fn product_count_label(count: usize) -> String {
    if count == 1 { "1 package".to_owned() } else { format!("{count} packages") }
}

fn apply_products(app: &AppWindow) {
    // One global duration + one network filter for every package
    // (v0.1.44 mini cards). ALL products render in the scrolling
    // grid — no take/limit anywhere in this path.
    let (products, duration, balance, network) = {
        let g = lock_state();
        (g.products.clone(), g.selected_duration, g.balance,
         g.selected_network.clone())
    };
    app.set_selected_duration(duration as i32);
    app.set_selected_network(network.clone().into());
    app.set_networks(ModelRc::new(VecModel::from(
        networks_from(&products, &network).into_iter()
            .map(slint::SharedString::from).collect::<Vec<_>>())));
    let visible: Vec<&Product> = products.iter()
        .filter(|p| network.is_empty()
            || p.network.to_uppercase() == network)
        .collect();
    app.set_product_count(product_count_label(visible.len()).into());
    app.set_products(model(visible.iter().map(|p| {
        let mut r = row(&p.id, &p.name,
            &format!("{} USDT · {}", format_number(p.simulated_usdt_amount), p.network.to_uppercase()),
            "", "F", "", &p.description);
        r.price_90 = format_number(p.price_90()).into();
        r.price_180 = format_number(p.price_180()).into();
        r.duration = duration as i32;
        r.amount = format_number(p.simulated_usdt_amount).into();
        r.network = p.network.to_uppercase().into();
        let (affordable, balance_label) =
            product_balance_state(balance, p.price_for(r.duration as i64));
        r.affordable = affordable;
        r.balance_label = balance_label.into();
        r
    }).collect()));
}

fn finish_sign_in(app: &AppWindow, user: User) {
    apply_user(app, &user);
    {
        let mut st = lock_state();
        st.user = Some(user);
        st.nav.reset("overview");
        st.last_root_back = None;
    }
    app.set_screen("app".into());
    app.set_route("overview".into());
    app.set_error("".into());
    load_route(app);
    load_announcements(app);
}

fn load_announcements(app: &AppWindow) {
    let api = lock_state().api.clone();
    let weak = app.as_weak();
    spawn(async move {
        if let Ok(items) = api.announcements().await {
            if let Some(a) = items.items.iter().find(|a| a.active) {
                let text = if a.body.is_empty() { a.title.clone() } else { format!("{} — {}", a.title, a.body) };
                let _ = weak.upgrade_in_event_loop(move |app| app.set_announcement(text.into()));
            }
        }
    });
}

fn load_route(app: &AppWindow) {
    let route = app.get_route().to_string();
    app.set_busy(true);
    app.set_error("".into());
    let api = lock_state().api.clone();
    let weak = app.as_weak();
    spawn(async move {
        let result: Result<(), String> = async {
            match route.as_str() {
                "overview" => {
                    let dash = api.dashboard("30d").await.map_err(|e| e.message)?;
                    let rows: Vec<RowData> = dash.recent_simulations.iter().map(|s| {
                        row(&s.id, &s.product_name,
                            &format!("{} USDT · {} days", format_number(s.simulated_usdt_amount), s.duration_days),
                            &short_date(&s.created_at), &status_label(&s.status),
                            &format!("-{} cr", format_number(s.demo_credits_spent)), "")
                    }).collect();
                    let _ = weak.upgrade_in_event_loop(move |app| {
                        lock_state().balance = dash.demo_credit_balance;
                        apply_balance(&app);
                        app.set_stat_runs(dash.total_simulation_runs.to_string().into());
                        app.set_stat_usdt(format_number(dash.total_simulated_usdt_volume).into());
                        app.set_rows(model(rows));
                    });
                }
                "usdt" => {
                    // Fetch every page: grid shows ALL products,
                    // scrolling — no cap (API page_size max 100).
                    let fetch_all = async {
                        let first = api.products("?page=1&page_size=100").await
                            .map_err(|e| e.message)?;
                        let total = first.total;
                        let mut items = first.items;
                        let mut page = 2i64;
                        while (items.len() as i64) < total {
                            let next = api.products(
                                &format!("?page={page}&page_size=100")).await
                                .map_err(|e| e.message)?;
                            if next.items.is_empty() { break; }
                            items.extend(next.items);
                            page += 1;
                        }
                        Ok::<_, String>(items)
                    };
                    let (products, wallet) = tokio::join!(fetch_all, api.wallet());
                    let products = products?;
                    if let Ok(w) = wallet { lock_state().balance = w.wallet.demo_credit_balance; }
                    lock_state().products = products;
                    let _ = weak.upgrade_in_event_loop(move |app| { apply_balance(&app); apply_products(&app); });
                }
                "wallet" => {
                    let (wallet, requests) = tokio::join!(api.wallet(), api.credit_requests("?page=1&page_size=50"));
                    if let Ok(w) = wallet { lock_state().balance = w.wallet.demo_credit_balance; }
                    let requests = requests.map_err(|e| e.message)?;
                    let rows: Vec<RowData> = requests.items.iter().map(|r| {
                        row(&r.id, &format!("{} credits", format_number(r.amount)), &r.reason,
                            &format_date(&r.created_at), &status_label(&r.status), "",
                            r.review_note.as_deref().unwrap_or(""))
                    }).collect();
                    let _ = weak.upgrade_in_event_loop(move |app| { apply_balance(&app); app.set_rows(model(rows)); });
                }
                "transactions" => {
                    load_transactions(&weak, &api).await?;
                }
                "subscription" => {
                    let (plans, current, wallet) = tokio::join!(
                        api.subscription_plans(), api.subscription(), api.wallet());
                    if let Ok(w) = wallet { lock_state().balance = w.wallet.demo_credit_balance; }
                    let plans = plans.map_err(|e| e.message)?;
                    let current = current.ok();
                    let mut rows: Vec<RowData> = Vec::new();
                    if let Some(cur) = current.as_ref().and_then(|c| c.current.as_ref()) {
                        rows.push(row(&cur.id, &cur.plan_name, "Current subscription",
                            &format!("Expires {}", format_date(&cur.expires_at)),
                            &status_label(&cur.status), "", ""));
                    }
                    for p in plans.items.iter().filter(|p| p.active) {
                        let mut r = row(&p.id, &p.name,
                            &format!("{} days · {}", p.duration_days, p.description), "",
                            if p.popular { "Popular" } else { "" },
                            &format!("{} cr", p.price_credits), &p.features);
                        r.flag = true;
                        rows.push(r);
                    }
                    let _ = weak.upgrade_in_event_loop(move |app| { apply_balance(&app); app.set_rows(model(rows)); });
                }
                "notifications" => {
                    let items = api.notifications("?page=1&page_size=50").await.map_err(|e| e.message)?;
                    let rows: Vec<RowData> = items.items.iter().map(|n| {
                        let mut r = row(&n.id, &n.title, &n.body, &format_date(&n.created_at),
                            if n.read { "" } else { "New" }, "", "");
                        r.flag = !n.read;
                        r
                    }).collect();
                    let _ = weak.upgrade_in_event_loop(move |app| app.set_rows(model(rows)));
                }
                "messages" => {
                    let st = api.messages().await.map_err(|e| e.message)?;
                    let _ = api.read_messages().await;
                    let rows: Vec<RowData> = st.messages.iter().map(|m| {
                        let mut r = row(&m.id,
                            if m.sender == "admin" { "TETHERLAB team" } else { "You" },
                            &m.body, &format_date(&m.created_at), "", "", "");
                        r.flag = m.sender != "admin";
                        r
                    }).collect();
                    let _ = weak.upgrade_in_event_loop(move |app| app.set_rows(model(rows)));
                }
                _ => {}
            }
            Ok(())
        }.await;
        let _ = weak.upgrade_in_event_loop(move |app| {
            app.set_busy(false);
            if let Err(e) = result { show_error(&app, &e); }
        });
    });
}

async fn load_transactions(weak: &slint::Weak<AppWindow>, api: &Arc<ApiClient>) -> Result<(), String> {
    // Deposit history and USDT history: same-to-same list, only data differs.
    let (sims, ledger) = tokio::join!(
        api.simulations("?page=1&page_size=50"),
        api.ledger("?page=1&page_size=50"));
    let sims = sims.map_err(|e| e.message)?;
    let ledger = ledger.map_err(|e| e.message)?;
    let usdt_rows: Vec<RowData> = sims.items.iter().map(|s| {
        row(&s.id, &s.product_name,
            &format!("{} USDT · {} · {} days", format_number(s.simulated_usdt_amount),
                s.network.to_uppercase(), s.duration_days),
            &format_date(&s.created_at), &status_label(&s.status),
            &format!("-{} cr", format_number(s.demo_credits_spent)), &s.reference)
    }).collect();
    let deposit_rows: Vec<RowData> = ledger.items.iter().map(|l| {
        row(&l.id, &l.reason,
            &format!("Balance after: {} credits", format_number(l.balance_after)),
            &format_date(&l.created_at), &status_label(&l.entry_type),
            &format!("{}{} cr", if l.amount >= 0.0 { "+" } else { "" }, format_number(l.amount)),
            l.reference_id.as_deref().unwrap_or(""))
    }).collect();
    lock_state().tx_rows = usdt_rows.clone();
    // Stash both tabs in state-adjacent statics via tx_rows + a second vec
    // encoded in pending slot is messy; store deposit rows in products-free
    // channel: reuse durations map is wrong. Use a global.
    *TX_DEPOSIT.lock().unwrap_or_else(|e| e.into_inner()) = deposit_rows;
    let weak2 = weak.clone();
    let _ = weak.upgrade_in_event_loop(move |app| {
        let rows = if app.get_tx_tab() == "deposit" {
            TX_DEPOSIT.lock().unwrap_or_else(|e| e.into_inner()).clone()
        } else { usdt_rows };
        apply_tx_filter(&app, rows);
        let _ = weak2;
    });
    Ok(())
}
static TX_DEPOSIT: Mutex<Vec<RowData>> = Mutex::new(Vec::new());

fn apply_tx_filter(app: &AppWindow, rows: Vec<RowData>) {
    let q = app.get_search().to_lowercase();
    let rows: Vec<RowData> = rows.into_iter().filter(|r| {
        q.is_empty() || r.title.to_lowercase().contains(&q)
            || r.subtitle.to_lowercase().contains(&q)
            || r.badge.to_lowercase().contains(&q)
    }).collect();
    app.set_rows(model(rows));
}


/// In-app auto-update: launch check is quiet on failure/no-update;
/// manual check reports up-to-date and errors. Dialog shows only when
/// a newer verified release exists.
fn check_updates(app: &AppWindow, manual: bool) {
    {
        let st = state();
        let mut g = st.lock().unwrap_or_else(|e| e.into_inner());
        if g.update_busy { return; }
        g.update_busy = true;
    }
    if manual {
        app.set_update_state("checking".into());
        app.set_update_message("".into());
    }
    let weak = app.as_weak();
    spawn(async move {
        let result = update::check_latest().await;
        let _ = weak.upgrade_in_event_loop(move |app| {
            lock_state().update_busy = false;
            match result {
                Ok(Some(found)) => {
                    app.set_update_version(found.info.version.clone().into());
                    app.set_update_notes(found.notes.clone().into());
                    app.set_update_state("available".into());
                    app.set_update_message("".into());
                    app.set_update_progress(0);
                    lock_state().pending_update = Some(found);
                    app.set_update_open(true);
                }
                Ok(None) => {
                    if manual {
                        app.set_update_state("uptodate".into());
                        set_notice(&app, &format!(
                            "You're up to date · v{}", update::CURRENT_VERSION));
                    } else if app.get_update_state() == "checking" {
                        app.set_update_state("idle".into());
                    }
                }
                Err(e) => {
                    if manual {
                        app.set_update_state("error".into());
                        app.set_update_message(e.clone().into());
                        set_error(&app, &e);
                    }
                    // Auto check fails quietly (offline etc.).
                }
            }
        });
    });
}

fn download_update(app: &AppWindow) {
    let (found, data_dir) = {
        let st = state();
        let mut g = st.lock().unwrap_or_else(|e| e.into_inner());
        if g.update_busy { return; }
        match g.pending_update.clone() {
            Some(f) => { g.update_busy = true; (f, g.data_dir.clone()) }
            None => return,
        }
    };
    app.set_update_state("downloading".into());
    app.set_update_progress(0);
    app.set_update_message("".into());
    let weak = app.as_weak();
    let weak_progress = app.as_weak();
    spawn(async move {
        let result = update::download_and_verify(&found, &data_dir, move |done, total| {
            let pct = if total > 0 { ((done * 100) / total).min(100) as i32 } else { 0 };
            let _ = weak_progress.upgrade_in_event_loop(move |app| {
                app.set_update_progress(pct);
            });
        }).await;
        let _ = weak.upgrade_in_event_loop(move |app| {
            lock_state().update_busy = false;
            match result {
                Ok(path) => {
                    lock_state().downloaded_apk = Some(path);
                    app.set_update_progress(100);
                    app.set_update_state("ready".into());
                    app.set_update_message("Download verified ✓".into());
                    install_update(&app);
                }
                Err(e) => {
                    // Fail closed: no installable file was produced.
                    app.set_update_state("error".into());
                    app.set_update_message(e.into());
                }
            }
        });
    });
}

/// Hand the verified APK to the Android package installer (content URI
/// + grant). Android requires the user to tap Install; if the
/// install-unknown-apps permission is missing, Java opens Settings and
/// the dialog stays in ready state with guidance.
fn install_update(app: &AppWindow) {
    let path = lock_state().downloaded_apk.clone();
    let Some(path) = path else {
        app.set_update_state("error".into());
        app.set_update_message("Update file missing — tap Update now again.".into());
        return;
    };
    match platform_install_apk(&path) {
        0 => {
            app.set_update_message(
                "Installer opened — tap Install to finish updating.".into());
        }
        1 => {
            app.set_update_state("ready".into());
            app.set_update_message(
                "Allow \"install unknown apps\" for TETHERLAB in Settings, then tap Install update.".into());
        }
        _ => {
            app.set_update_state("ready".into());
            app.set_update_message(
                "Could not open the installer. Tap Install update to retry.".into());
        }
    }
}

#[cfg(not(target_os = "android"))]
fn platform_install_apk(_path: &std::path::Path) -> i32 { 2 }

#[cfg(target_os = "android")]
fn platform_install_apk(path: &std::path::Path) -> i32 {
    // JNI call MainActivity.installApk(String) -> int. Activity global
    // ref + JavaVM are captured in android_main; the app class is loaded
    // through the activity's class loader (FindClass on a native thread
    // would use the system loader and miss app classes).
    let Some((vm_ptr, activity_ref)) = ANDROID_JNI.get().copied() else { return 2 };
    let vm = match unsafe { jni::JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) } {
        Ok(vm) => vm,
        Err(_) => return 2,
    };
    let mut env = match vm.attach_current_thread() {
        Ok(env) => env,
        Err(_) => return 2,
    };
    let activity = unsafe { jni::objects::JObject::from_raw(activity_ref as jni::sys::jobject) };
    let result = (|| -> Result<i32, jni::errors::Error> {
        let class_obj = env.call_method(&activity, "getClass", "()Ljava/lang/Class;", &[])?
            .l()?;
        let loader = env.call_method(
            &class_obj, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
        let class_name = env.new_string("com.roventis.tetherlab.MainActivity")?;
        let main_class = env.call_method(
            &loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;",
            &[jni::objects::JValue::Object(&class_name)])?.l()?;
        let jpath = env.new_string(path.to_string_lossy().as_ref())?;
        let code = env.call_static_method(
            jni::objects::JClass::from(main_class),
            "installApk", "(Ljava/lang/String;)I",
            &[jni::objects::JValue::Object(&jpath)])?.i()?;
        Ok(code)
    })();
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
        return 2;
    }
    result.unwrap_or(2)
}

#[cfg(target_os = "android")]
static ANDROID_JNI: OnceLock<(usize, usize)> = OnceLock::new();

/// Safe-area insets (dp) measured by MainActivity from real
/// WindowInsets (status bar / cutout / gesture bar / keyboard).
/// Android 15/16 enforces edge-to-edge at targetSdk 35, so the UI
/// pads itself; fitsSystemWindows alone was ignored (v0.1.35/36
/// header still under the clock on the owner phone).
#[cfg(not(target_os = "android"))]
fn platform_safe_insets() -> (i32, i32) { (0, 0) }

#[cfg(target_os = "android")]
fn platform_safe_insets() -> (i32, i32) {
    let Some((vm_ptr, activity_ref)) = ANDROID_JNI.get().copied() else { return (28, 24) };
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) }) else {
        return (28, 24);
    };
    let Ok(mut env) = vm.attach_current_thread() else { return (28, 24) };
    let activity = unsafe { jni::objects::JObject::from_raw(activity_ref as jni::sys::jobject) };
    let result = (|| -> Result<(i32, i32), jni::errors::Error> {
        let class_obj = env.call_method(&activity, "getClass", "()Ljava/lang/Class;", &[])?.l()?;
        let loader = env.call_method(
            &class_obj, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
        let class_name = env.new_string("com.roventis.tetherlab.MainActivity")?;
        let main_class = env.call_method(
            &loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;",
            &[jni::objects::JValue::Object(&class_name)])?.l()?;
        let class = jni::objects::JClass::from(main_class);
        let top = env.call_static_method(&class, "getSafeTopDp", "()I", &[])?.i()?;
        let bottom = env.call_static_method(&class, "getSafeBottomDp", "()I", &[])?.i()?;
        Ok((top, bottom))
    })();
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
        return (28, 24);
    }
    // Clamp to sane ranges; a bogus inset must never eat the screen.
    let (top, bottom) = result.unwrap_or((28, 24));
    (top.clamp(0, 80), bottom.clamp(0, 400))
}

fn apply_safe_insets(app: &AppWindow) {
    let (top, bottom) = platform_safe_insets();
    if app.get_safe_top() != top as f32 || app.get_safe_bottom() != bottom as f32 {
        app.set_safe_top(top as f32);
        app.set_safe_bottom(bottom as f32);
    }
}

#[cfg(not(target_os = "android"))]
fn platform_open_url(_url: &str) -> bool { false }
#[cfg(not(target_os = "android"))]
fn platform_take_auth_callback() -> Option<String> { None }

/// JNI: MainActivity.openUrl(String) -> boolean (system browser).
#[cfg(target_os = "android")]
fn platform_open_url(url: &str) -> bool {
    let Some((vm_ptr, activity_ref)) = ANDROID_JNI.get().copied() else { return false };
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) }) else {
        return false;
    };
    let Ok(mut env) = vm.attach_current_thread() else { return false };
    let activity = unsafe { jni::objects::JObject::from_raw(activity_ref as jni::sys::jobject) };
    let result = (|| -> Result<bool, jni::errors::Error> {
        let class_obj = env.call_method(&activity, "getClass", "()Ljava/lang/Class;", &[])?.l()?;
        let loader = env.call_method(
            &class_obj, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
        let class_name = env.new_string("com.roventis.tetherlab.MainActivity")?;
        let main_class = env.call_method(
            &loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;",
            &[jni::objects::JValue::Object(&class_name)])?.l()?;
        let jurl = env.new_string(url)?;
        let ok = env.call_static_method(
            jni::objects::JClass::from(main_class),
            "openUrl", "(Ljava/lang/String;)Z",
            &[jni::objects::JValue::Object(&jurl)])?.z()?;
        Ok(ok)
    })();
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
        return false;
    }
    result.unwrap_or(false)
}

/// JNI: MainActivity.getAndClearAuthCallback() -> String or null
/// (tetherlab://auth-callback?code=... deep link from the browser).
#[cfg(target_os = "android")]
fn platform_take_auth_callback() -> Option<String> {
    let Some((vm_ptr, activity_ref)) = ANDROID_JNI.get().copied() else { return None };
    let Ok(vm) = (unsafe { jni::JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) }) else {
        return None;
    };
    let Ok(mut env) = vm.attach_current_thread() else { return None };
    let activity = unsafe { jni::objects::JObject::from_raw(activity_ref as jni::sys::jobject) };
    let result = (|| -> Result<Option<String>, jni::errors::Error> {
        let class_obj = env.call_method(&activity, "getClass", "()Ljava/lang/Class;", &[])?.l()?;
        let loader = env.call_method(
            &class_obj, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
        let class_name = env.new_string("com.roventis.tetherlab.MainActivity")?;
        let main_class = env.call_method(
            &loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;",
            &[jni::objects::JValue::Object(&class_name)])?.l()?;
        let value = env.call_static_method(
            jni::objects::JClass::from(main_class),
            "getAndClearAuthCallback", "()Ljava/lang/String;", &[])?.l()?;
        if value.is_null() {
            return Ok(None);
        }
        let text: String = env.get_string(&jni::objects::JString::from(value))?.into();
        Ok(Some(text))
    })();
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
        return None;
    }
    result.unwrap_or(None)
}

#[cfg(not(target_os = "android"))]
fn platform_take_back_presses() -> i32 { 0 }
#[cfg(not(target_os = "android"))]
fn platform_finish_app() {}

#[cfg(target_os = "android")]
fn jni_static_no_arg(method: &str, sig: &str) -> Option<i32> {
    let (vm_ptr, activity_ref) = ANDROID_JNI.get().copied()?;
    let vm = unsafe { jni::JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) }.ok()?;
    let mut env = vm.attach_current_thread().ok()?;
    let activity = unsafe { jni::objects::JObject::from_raw(activity_ref as jni::sys::jobject) };
    let result = (|| -> Result<i32, jni::errors::Error> {
        let class_obj = env.call_method(&activity, "getClass", "()Ljava/lang/Class;", &[])?.l()?;
        let loader = env.call_method(
            &class_obj, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?.l()?;
        let class_name = env.new_string("com.roventis.tetherlab.MainActivity")?;
        let main_class = env.call_method(
            &loader, "loadClass", "(Ljava/lang/String;)Ljava/lang/Class;",
            &[jni::objects::JValue::Object(&class_name)])?.l()?;
        let class = jni::objects::JClass::from(main_class);
        if sig == "()I" {
            env.call_static_method(&class, method, sig, &[])?.i()
        } else {
            env.call_static_method(&class, method, sig, &[])?;
            Ok(0)
        }
    })();
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
        return None;
    }
    result.ok()
}

#[cfg(target_os = "android")]
fn platform_take_back_presses() -> i32 {
    jni_static_no_arg("takeBackPresses", "()I").unwrap_or(0)
}
#[cfg(target_os = "android")]
fn platform_finish_app() {
    let _ = jni_static_no_arg("finishApp", "()V");
}

/// One Android back press: dialog first, then previous page, then
/// double-back-to-exit at Overview; login/splash exits immediately.
fn handle_back_press(app: &AppWindow) {
    if app.get_confirm_open() {
        app.set_confirm_open(false);
        lock_state().pending_buy = None;
        return;
    }
    if app.get_update_open() {
        app.set_update_open(false);
        return;
    }
    if app.get_screen() != "app" {
        platform_finish_app();
        return;
    }
    let previous = lock_state().nav.back();
    match previous {
        Some(route) => {
            lock_state().last_root_back = None;
            app.set_route(route.into());
            app.set_notice("".into());
            app.set_rows(model(vec![]));
            load_route(app);
        }
        None => {
            let now = std::time::Instant::now();
            let mut st = lock_state();
            let armed = st.last_root_back
                .map(|t| now.duration_since(t).as_secs() < 2)
                .unwrap_or(false);
            if armed {
                drop(st);
                platform_finish_app();
            } else {
                st.last_root_back = Some(now);
                drop(st);
                set_notice(app, "Press back again to exit");
            }
        }
    }
}

/// Insets arrive after first layout and change with keyboard/rotation,
/// so poll cheaply and only touch the UI when they actually change.
fn watch_safe_insets(app: &AppWindow) {
    apply_safe_insets(app);
    let weak = app.as_weak();
    spawn(async move {
        let mut tick: u32 = 0;
        loop {
            // 100ms tick so back feels instant; the JNI inset read +
            // Google callback poll stay on the old 400ms cadence.
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            tick = tick.wrapping_add(1);
            let slow = tick % 4 == 0;
            let alive = weak.upgrade_in_event_loop(move |app| {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    for _ in 0..platform_take_back_presses().clamp(0, 4) {
                        handle_back_press(&app);
                    }
                    if slow {
                        apply_safe_insets(&app);
                        poll_google_callback(&app);
                    }
                }));
            });
            if alive.is_err() { break; }
        }
    });
}

fn boot(app: &AppWindow) {
    app.set_screen("splash".into());
    // Auto-update check delayed until login is on screen, non-blocking,
    // quiet on failure; never part of the critical startup path.
    {
        let weak = app.as_weak();
        spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            let _ = weak.upgrade_in_event_loop(move |app| {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    check_updates(&app, false);
                }));
            });
        });
    }
    app.set_error("".into());
    let api = lock_state().api.clone();
    let weak = app.as_weak();
    spawn(async move {
        // Same boot as desktop v0.1.27: retry transient transport
        // failures (1/2/4s) so one host hiccup cannot strand login.
        let mut config_result = api.public_config().await;
        for delay in [1u64, 2, 4] {
            if config_result.is_ok() { break; }
            tokio::time::sleep(std::time::Duration::from_secs(delay)).await;
            config_result = api.public_config().await;
        }
        match config_result {
            Ok(config) => {
                let wallet = config.settings.payment_wallet_address.clone();
                let network = config.settings.payment_wallet_network.clone();
                lock_state().config = Some(config);
                let stored = if remember_pref() == RememberPref::Off {
                    let store = lock_state().store.clone();
                    clear_session_entries(&*store);
                    None
                } else {
                    let store = lock_state().store.clone();
                    load_refresh_token(&*store).ok().flatten()
                };
                let mut user = None;
                if let Some(token) = stored {
                    api.set_refresh_token(Some(token));
                    if let Ok(refreshed) = api.refresh_session().await {
                        user = match refreshed {
                            Some(u) => Some(u),
                            None => api.me().await.ok().map(|e| e.user),
                        };
                    }
                }
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_connected(true);
                    if !wallet.is_empty() {
                        app.set_payment_wallet(format!("{wallet} ({network})").into());
                    }
                    match user {
                        Some(u) => finish_sign_in(&app, u),
                        None => app.set_screen("login".into()),
                    }
                });
            }
            Err(e) => {
                let message = e.message.replace(". Check your internet connection, then reload.", ".");
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_connected(false);
                    app.set_error(message.into());
                });
            }
        }
    });
}

fn apply_remember_choice(remember: bool, email: &str) {
    pref_write("remember.txt", &format_remember_pref(remember, email));
    if !remember {
        let store = lock_state().store.clone();
        clear_session_entries(&*store);
    }
}

fn auth_submit(app: &AppWindow, register: bool) {
    let (name, email, password, remember) = if register {
        (app.get_reg_name().to_string(), app.get_reg_email().to_string(),
         app.get_reg_password().to_string(), app.get_remember())
    } else {
        (String::new(), app.get_login_email().to_string(),
         app.get_login_password().to_string(), app.get_remember())
    };
    if !tetherlab_desktop_native::validation::valid_email(&email) {
        set_error(app, "Enter a valid email address.");
        return;
    }
    if password.is_empty() || (register && name.trim().is_empty()) {
        set_error(app, "Fill in every field.");
        return;
    }
    app.set_busy(true);
    app.set_error("".into());
    // Persister honours Remember me: off = refresh token memory-only.
    {
        let api = lock_state().api.clone();
        let store = lock_state().store.clone();
        api.set_refresh_persister(move |token| {
            if remember {
                persist_refresh_token(&*store, token).is_ok()
            } else {
                clear_session_entries(&*store);
                true
            }
        });
    }
    let api = lock_state().api.clone();
    let api_adopt = api.clone();
    let weak = app.as_weak();
    spawn(async move {
        let result = if register {
            api.register(&name, &email, &password).await
        } else {
            api.login(&email, &password).await
        };
        let _ = weak.upgrade_in_event_loop(move |app| {
            app.set_busy(false);
            match result {
                Ok(auth) => {
                    // ROOT-CAUSE FIX (v0.1.35): login/register only return
                    // tokens; they must be adopted or every authenticated
                    // call goes out with no Authorization header and the
                    // server replies "missing bearer token" (desktop does
                    // this in app.rs; Android never did).
                    api_adopt.adopt_auth(&auth);
                    apply_remember_choice(remember, &email);
                    app.set_login_password("".into());
                    app.set_reg_password("".into());
                    finish_sign_in(&app, auth.user);
                }
                Err(e) => show_error(&app, &e.message),
            }
        });
    });
}

/// Pending Google PKCE attempt: (verifier, started). Memory only.
static GOOGLE_PENDING: Mutex<Option<(String, std::time::Instant)>> = Mutex::new(None);

fn google_login(app: &AppWindow) {
    {
        let mut pending = GOOGLE_PENDING.lock().unwrap_or_else(|e| e.into_inner());
        if pending.is_some() {
            return;
        }
        let pkce = new_pkce();
        let url = google_authorize_url("tetherlab://auth-callback", &pkce.challenge);
        *pending = Some((pkce.verifier, std::time::Instant::now()));
        drop(pending);
        app.set_busy(true);
        app.set_error("".into());
        app.set_notice("Complete Google sign-in in your browser…".into());
        if !platform_open_url(&url) {
            *GOOGLE_PENDING.lock().unwrap_or_else(|e| e.into_inner()) = None;
            app.set_notice("".into());
            set_error(app, "Could not open the browser for Google sign-in. Try again.");
        }
    }
}

/// Called from the 400ms watch loop: consume the deep-link callback
/// when the browser returns, exchange the code, sign in. Times out
/// after 5 minutes so the login page never strands in busy state.
fn poll_google_callback(app: &AppWindow) {
    let callback = platform_take_auth_callback();
    let pending = {
        let mut guard = GOOGLE_PENDING.lock().unwrap_or_else(|e| e.into_inner());
        match (&callback, guard.as_ref()) {
            (Some(_), Some(_)) => guard.take(),
            (None, Some((_, started))) if started.elapsed().as_secs() > 300 => {
                *guard = None;
                drop(guard);
                app.set_notice("".into());
                set_error(app, "Google sign-in timed out. Tap Continue with Google to try again.");
                return;
            }
            _ => None,
        }
    };
    if callback.is_some() && pending.is_none() {
        // Deep link arrived but no attempt is pending (app restarted
        // in the browser, or the 5-minute window expired): say so
        // instead of silently dropping the return.
        app.set_notice("".into());
        set_error(
            app,
            "Google sign-in expired before it finished. Tap Continue with Google to try again. [callback_without_pending]",
        );
        return;
    }
    let (Some(callback), Some((verifier, _))) = (callback, pending) else { return };
    // SECURITY: callback may carry tokens — never log it.
    let callback = match parse_auth_callback(&callback) {
        Ok(code) => code,
        Err(message) => {
            app.set_notice("".into());
            set_error(app, &message);
            return;
        }
    };
    app.set_busy(true);
    app.set_notice("Signing you in with Google…".into());
    // Google-only login: session persists (Remember me always on) so
    // reopening the app restores the account without another tap.
    {
        let api = lock_state().api.clone();
        let store = lock_state().store.clone();
        api.set_refresh_persister(move |token| {
            persist_refresh_token(&*store, token).is_ok()
        });
    }
    let api = lock_state().api.clone();
    let api_adopt = api.clone();
    let weak = app.as_weak();
    spawn(async move {
        let result = api.google_exchange(&callback, &verifier).await;
        let _ = weak.upgrade_in_event_loop(move |app| {
            app.set_busy(false);
            app.set_notice("".into());
            match result {
                Ok(auth) => {
                    api_adopt.adopt_auth(&auth);
                    let email = auth.user.email.clone();
                    apply_remember_choice(true, &email);
                    finish_sign_in(&app, auth.user);
                }
                Err(e) => show_error(&app, &e.message),
            }
        });
    });
}

fn handle_action(app: &AppWindow, action: &str, value: &str) {
    match action {
        "reload" => boot(app),
        "retry" => load_route(app),
        "check-updates" => check_updates(app, true),
        "update-open" => app.set_update_open(true),
        "update-later" => app.set_update_open(false),
        "update-now" => download_update(app),
        "update-install" => install_update(app),
        "google-login" => google_login(app),
        "login" => auth_submit(app, false),
        "register" => auth_submit(app, true),
        "navigate" => {
            lock_state().nav.navigate(value);
            lock_state().last_root_back = None;
            app.set_route(value.into());
            app.set_notice("".into());
            app.set_rows(model(vec![]));
            load_route(app);
        }
        // No toggle-theme on Android: dark theme only.
        "tx-tab" => {
            app.set_tx_tab(value.into());
            let rows = if value == "deposit" {
                TX_DEPOSIT.lock().unwrap_or_else(|e| e.into_inner()).clone()
            } else {
                lock_state().tx_rows.clone()
            };
            if rows.is_empty() { load_route(app); } else { apply_tx_filter(app, rows); }
        }
        "search" => {
            let rows = if app.get_tx_tab() == "deposit" {
                TX_DEPOSIT.lock().unwrap_or_else(|e| e.into_inner()).clone()
            } else {
                lock_state().tx_rows.clone()
            };
            apply_tx_filter(app, rows);
        }
        "confirm-cancel" => {
            app.set_confirm_open(false);
            lock_state().pending_buy = None;
        }
        "confirm-buy" => {
            let pending = lock_state().pending_buy.take();
            app.set_confirm_open(false);
            if let Some((product_id, duration)) = pending {
                app.set_busy(true);
                let api = lock_state().api.clone();
                let weak = app.as_weak();
                spawn(async move {
                    let key = new_idempotency_key();
                    let result = api.run_simulation(&product_id, &key, duration).await;
                    let _ = weak.upgrade_in_event_loop(move |app| {
                        app.set_busy(false);
                        match result {
                            Ok(env) => {
                                lock_state().balance = env.wallet.demo_credit_balance;
                                apply_balance(&app);
                                set_notice(&app, "Order placed — Pending until the admin completes it.");
                                lock_state().nav.navigate("transactions");
                                app.set_route("transactions".into());
                                app.set_tx_tab("usdt".into());
                                load_route(&app);
                            }
                            Err(e) => show_error(&app, &e.message),
                        }
                    });
                });
            }
        }
        "buy-plan" => {
            app.set_busy(true);
            let api = lock_state().api.clone();
            let plan_id = value.to_owned();
            let weak = app.as_weak();
            spawn(async move {
                let key = new_idempotency_key();
                let result = api.purchase_subscription(&plan_id, &key).await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_busy(false);
                    match result {
                        Ok(env) => {
                            lock_state().balance = env.balance;
                            apply_balance(&app);
                            set_notice(&app, "Subscription active.");
                            load_route(&app);
                        }
                        Err(e) => show_error(&app, &e.message),
                    }
                });
            });
        }
        "request-credits" => {
            let amount = match tetherlab_desktop_native::validation::parse_credit_amount(
                &app.get_credit_amount()) {
                Ok(a) => a,
                Err(e) => { set_error(app, &e); return; }
            };
            let tx = app.get_credit_tx().to_string();
            if tx.trim().is_empty() {
                set_error(app, "Enter the transaction hash of your payment.");
                return;
            }
            app.set_busy(true);
            let api = lock_state().api.clone();
            let weak = app.as_weak();
            spawn(async move {
                let key = new_idempotency_key();
                // Screenshot upload has no picker in the Android app yet;
                // empty screenshot is sent and the server decides. The UI
                // tells the user this plainly (desktop/support fallback).
                let result = api.request_credits(amount, "Credit purchase (Android)",
                    tx.trim(), "", "", &key).await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_busy(false);
                    match result {
                        Ok(_) => {
                            set_notice(&app, "Request sent — Pending admin approval.");
                            load_route(&app);
                        }
                        Err(e) => show_error(&app, &e.message),
                    }
                });
            });
        }
        "send-message" => {
            let body = app.get_message_input().to_string();
            if body.trim().is_empty() { return; }
            app.set_busy(true);
            let api = lock_state().api.clone();
            let weak = app.as_weak();
            spawn(async move {
                let result = api.send_message(body.trim()).await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_busy(false);
                    match result {
                        Ok(_) => { app.set_message_input("".into()); load_route(&app); }
                        Err(e) => show_error(&app, &e.message),
                    }
                });
            });
        }
        "read-all" => {
            let api = lock_state().api.clone();
            let weak = app.as_weak();
            spawn(async move {
                let _ = api.mark_all_notifications_read().await;
                let _ = weak.upgrade_in_event_loop(|app| load_route(&app));
            });
        }
        "read-notification" => {
            let api = lock_state().api.clone();
            let id = value.to_owned();
            let weak = app.as_weak();
            spawn(async move {
                let _ = api.mark_notification_read(&id).await;
                let _ = weak.upgrade_in_event_loop(|app| load_route(&app));
            });
        }
        "save-name" => {
            let name = app.get_settings_name().to_string();
            if name.trim().is_empty() { set_error(app, "Name cannot be empty."); return; }
            app.set_busy(true);
            let api = lock_state().api.clone();
            let weak = app.as_weak();
            spawn(async move {
                let result = api.update_me(name.trim()).await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_busy(false);
                    match result {
                        Ok(env) => { apply_user(&app, &env.user); set_notice(&app, "Name saved."); }
                        Err(e) => show_error(&app, &e.message),
                    }
                });
            });
        }
        "change-password" => {
            let current = app.get_current_password().to_string();
            let new = app.get_new_password().to_string();
            if current.is_empty() || new.len() < 8 {
                set_error(app, "New password must be at least 8 characters.");
                return;
            }
            app.set_busy(true);
            let api = lock_state().api.clone();
            let weak = app.as_weak();
            spawn(async move {
                let result = api.change_password(&current, &new).await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_busy(false);
                    match result {
                        Ok(_) => {
                            app.set_current_password("".into());
                            app.set_new_password("".into());
                            set_notice(&app, "Password changed.");
                        }
                        Err(e) => show_error(&app, &e.message),
                    }
                });
            });
        }
        "logout" => {
            let api = lock_state().api.clone();
            let weak = app.as_weak();
            spawn(async move {
                let _ = api.logout().await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    let store = lock_state().store.clone();
                    clear_session_entries(&*store);
                    lock_state().user = None;
                    lock_state().nav.reset("overview");
                    app.set_avatar_loaded(false);
                    // Remembered email stays prefilled (desktop behaviour).
                    app.set_screen("login".into());
                    app.set_route("overview".into());
                    set_notice(&app, "Signed out.");
                });
            });
        }
        _ => {}
    }
}

pub fn configure(app: &AppWindow, data_dir: PathBuf) {
    let _ = std::fs::create_dir_all(&data_dir);
    let api = Arc::new(ApiClient::new(API_BASE));
    let store = Arc::new(FileStore { dir: data_dir.clone() });
    {
        let store2 = store.clone();
        api.set_refresh_persister(move |token| persist_refresh_token(&*store2, token).is_ok());
    }
    let _ = STATE.set(Mutex::new(State {
        nav: NavHistory::new("overview"), last_root_back: None,
        api, store, data_dir, config: None, user: None, balance: 0.0,
        products: Vec::new(), selected_duration: 90, selected_network: String::new(), pending_buy: None,
        tx_rows: Vec::new(), pending_update: None, downloaded_apk: None,
        update_busy: false,
    }));
    // Android dark theme only — ignore any old theme.txt preference.
    Theme::get(app).set_user_dark(true);
    let pref = remember_pref();
    app.set_remember(pref.checked());
    if !pref.email().is_empty() {
        app.set_login_email(pref.email().into());
    }
    let weak = app.as_weak();
    app.on_action(move |action, value| {
        if let Some(app) = weak.upgrade() {
            handle_action(&app, &action, &value);
        }
    });
    let weak = app.as_weak();
    app.on_duration_all(move |days| {
        if days == 90 || days == 180 {
            lock_state().selected_duration = days as i64;
            if let Some(app) = weak.upgrade() { apply_products(&app); }
        }
    });
    let weak = app.as_weak();
    app.on_network_all(move |network| {
        lock_state().selected_network = network.to_uppercase();
        if let Some(app) = weak.upgrade() { apply_products(&app); }
    });
    let weak = app.as_weak();
    app.on_buy(move |id| {
        if let Some(app) = weak.upgrade() {
            let (product, duration, balance) = {
                let st = state();
                let g = st.lock().unwrap_or_else(|e| e.into_inner());
                (g.products.iter().find(|p| p.id == id.as_str()).cloned(),
                 g.selected_duration, g.balance)
            };
            if let Some(p) = product {
                let price = p.price_for(duration);
                if balance < price {
                    handle_action(&app, "navigate", "wallet");
                    return;
                }
                lock_state().pending_buy = Some((p.id.clone(), duration));
                app.set_confirm_title(format!("Buy {}", p.name).into());
                app.set_confirm_body(format!(
                    "LOCAL · fictional · {}\nAmount: {} USDT\nDuration: {} days\nPrice: {} credits\nYour balance: {} credits\nBalance after: {} credits",
                    p.network.to_uppercase(), format_number(p.simulated_usdt_amount),
                    duration, format_number(price), format_number(balance),
                    format_number(balance - price)).into());
                app.set_confirm_open(true);
            }
        }
    });
}

pub fn run(data_dir: PathBuf) -> Result<(), slint::PlatformError> {
    let app = AppWindow::new()?;
    configure(&app, data_dir);
    watch_safe_insets(&app);
    boot(&app);
    app.run()
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    let data_dir = app.internal_data_path()
        .unwrap_or_else(|| PathBuf::from("/data/data/com.roventis.tetherlab/files"));
    // Crash log: a panic must leave evidence instead of a silent close.
    {
        let dir = data_dir.clone();
        std::panic::set_hook(Box::new(move |info| {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(
                dir.join("last-panic.txt"),
                format!("{info}\n"),
            );
            eprintln!("TETHERLAB panic: {info}");
        }));
    }
    // Slint init FIRST (v0.1.33 captured JNI refs before init; that new
    // startup code is removed from the critical path). Clone keeps the
    // AndroidApp available for the lazy installer capture afterwards.
    let app_clone = app.clone();
    if let Err(e) = slint::android::init(app) {
        eprintln!("TETHERLAB slint android init failed: {e:?}");
        return;
    }
    // Capture JavaVM + activity global ref for the update installer JNI
    // call. Fail-soft: any failure only disables in-app install hand-off,
    // never blocks opening the app.
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let vm_ptr = app_clone.vm_as_ptr() as usize;
        let activity_ptr = app_clone.activity_as_ptr() as usize;
        if vm_ptr == 0 || activity_ptr == 0 {
            return;
        }
        if let Ok(vm) = unsafe { jni::JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) } {
            if let Ok(mut env) = vm.attach_current_thread() {
                let activity = unsafe {
                    jni::objects::JObject::from_raw(activity_ptr as jni::sys::jobject)
                };
                if let Ok(global) = env.new_global_ref(&activity) {
                    let raw = global.as_obj().as_raw() as usize;
                    std::mem::forget(global);
                    let _ = ANDROID_JNI.set((vm_ptr, raw));
                }
                if env.exception_check().unwrap_or(false) {
                    let _ = env.exception_clear();
                }
            }
        }
    }));
    // Run fail-soft: a Rust panic shows in last-panic.txt instead of an
    // unexplained auto-close loop (panic=unwind in this crate profile).
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run(data_dir)
    }));
    if let Err(e) = result {
        eprintln!("TETHERLAB run panicked: {e:?}");
    }
}

#[cfg(test)]
mod product_balance_tests {
    use super::product_balance_state;
    #[test]
    fn affordable_shows_nothing_extra() {
        assert_eq!(product_balance_state(500.0, 60.0), (true, String::new()));
        assert_eq!(product_balance_state(60.0, 60.0), (true, String::new()));
    }
    #[test]
    fn insufficient_shows_shortfall_never_negative() {
        assert_eq!(product_balance_state(500.0, 700.0),
            (false, "Need 200 more".to_owned()));
    }
}

#[cfg(test)]
mod network_filter_tests {
    use super::{networks_from, product_count_label};
    use super::Product;
    fn prod(network: &str) -> Product {
        Product { id: network.into(), name: "FLASH USDT".into(),
            network: network.into(), simulated_usdt_amount: 1000.0,
            demo_credit_cost: 40.0, price_90_credits: 40.0,
            price_180_credits: 70.0, description: String::new(),
            icon: "usdt".into(), active: true, sort_order: 0,
            created_at: String::new(), updated_at: String::new() }
    }
    #[test]
    fn networks_dynamic_canonical_order_deduped() {
        let items = vec![prod("erc20"), prod("TRC20"), prod("trc20"),
            prod("BEP20"), prod("solana")];
        assert_eq!(networks_from(&items, ""),
            vec!["TRC20", "BEP20", "ERC20", "SOLANA"]);
        // Selected-but-empty network stays listed for its empty state.
        assert_eq!(networks_from(&items[..1], "BEP20"),
            vec!["BEP20", "ERC20"]);
    }
    #[test]
    fn count_label_singular_plural() {
        assert_eq!(product_count_label(1), "1 package");
        assert_eq!(product_count_label(6), "6 packages");
        assert_eq!(product_count_label(0), "0 packages");
    }
}

#[cfg(test)]
mod nav_history_tests {
    use super::NavHistory;
    #[test]
    fn back_walks_previous_pages_then_root() {
        let mut nav = NavHistory::new("overview");
        assert_eq!(nav.back(), None); // root: caller double-back exit
        nav.navigate("usdt");
        nav.navigate("wallet");
        nav.navigate("wallet"); // re-tap: no duplicate entry
        assert_eq!(nav.depth(), 3);
        assert_eq!(nav.back().as_deref(), Some("usdt"));
        assert_eq!(nav.back().as_deref(), Some("overview"));
        assert_eq!(nav.back(), None);
    }
    #[test]
    fn reset_and_cap() {
        let mut nav = NavHistory::new("overview");
        for i in 0..60 { nav.navigate(&format!("page{i}")); }
        assert!(nav.depth() <= 32);
        assert_eq!(nav.current(), "page59");
        nav.reset("overview");
        assert_eq!(nav.depth(), 1);
        assert_eq!(nav.back(), None);
    }
}

#[cfg(test)]
mod auth_error_tests {
    use super::{friendly_error, is_auth_error};
    #[test]
    fn raw_bearer_error_never_shown() {
        assert!(is_auth_error("missing bearer token"));
        assert_eq!(friendly_error("missing bearer token"),
            "Your session expired. Please sign in again.");
        assert!(!is_auth_error("Network error"));
        assert_eq!(friendly_error("Network error"), "Network error");
        // Old live API without /auth/google: raw 404 never shown.
        assert!(friendly_error("route not found").contains("Server update pending"));
        assert!(!is_auth_error("route not found"));
    }
}
