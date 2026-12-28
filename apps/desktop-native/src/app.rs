//! Native client controller: state, routing, auth, API orchestration,
//! SSE/polling, notifications/toasts. Server remains authoritative.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use slint::{ComponentHandle, ModelRc, VecModel};
use tetherlab_desktop_native::avatar::fetch_avatar_cached;
use tetherlab_desktop_native::api::{
    google_authorize_url, new_idempotency_key, new_pkce, parse_auth_callback, query_string,
    ApiClient,
};
use tetherlab_desktop_native::format::*;
use tetherlab_desktop_native::interaction::{self, dev_strings, DEV_TOOLS_ENABLED};
use tetherlab_desktop_native::models::*;
use tetherlab_desktop_native::session::{
    clear_session_entries, format_remember_pref, load_refresh_token, parse_remember_pref,
    persist_refresh_token, KeyringStore, RememberPref,
};
use tetherlab_desktop_native::update::{self, ReleaseInfo};
use tetherlab_desktop_native::validation::*;

use crate::{AppWindow, RowData, Theme};

/// Remember-me session persistence gate, read by the refresh persister.
/// Default ON (fresh install/upgrade keeps prior restore behaviour).
static REMEMBER_SESSION: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(true);

pub const ROUTES: [(&str, &str, &str); 9] = [
    ("overview", "Overview", "Ctrl+1"),
    ("simulator", "USDT", "Ctrl+2"),
    ("wallet", "Wallet", ""),
    ("subscription", "Subscription", ""),
    ("transactions", "Transactions", "Ctrl+3"),
    ("deposits", "Deposit History", ""),
    ("notifications", "Notifications", ""),
    ("settings", "Settings", "Ctrl+,"),
    ("support", "Help and Support", ""),
];

pub struct State {
    pub api: ApiClient,
    pub store: KeyringStore,
    pub config: Option<PublicConfig>,
    pub user: Option<User>,
    pub route: String,
    pub generation: u64,
    pub range: String,
    pub sim_search: String,
    pub sim_network: String,
    pub sim_sort: String,
    pub sim_page: i64,
    pub products: Vec<Product>,
    pub wallet_balance: f64,
    /// Per-network F USDT holdings from the last wallet fetch
    /// (empty on older servers without the field).
    pub holdings: Vec<NetworkHolding>,
    /// Send-dialog attempt state: one idempotency key per exact
    /// (receiver, amount, source, network) fingerprint, reused on
    /// retry, reset when the details change or after success.
    pub send_key: Option<String>,
    pub send_fingerprint: String,
    pub send_verified_email: String,
    pub send_receiver_name: String,
    pub selected_product: Option<Product>,
    pub selected_duration: i64,
    pub sim_key: Option<String>,
    pub networks: Vec<NetworkConfig>,
    pub ledger_filter: String,
    pub ledger_page: i64,
    pub payment_network: String,
    pub invoice_page: i64,
    pub tx_search: String,
    pub tx_network: String,
    pub tx_status: String,
    pub tx_from: String,
    pub tx_to: String,
    pub tx_sort: String,
    pub tx_dir: String,
    pub tx_page: i64,
    pub deposit_page: i64,
    pub deposit_rows_all: Vec<RowData>,
    pub notif_search: String,
    pub notif_page: i64,
    pub docs_search: String,
    pub doc_open: i32,
    pub palette_query: String,
    pub palette_selected: i32,
    pub palette_selected_id: Option<String>,
    pub simulations: HashMap<String, SimulationRun>,
    pub drawer_reference: String,
    pub toasts: Vec<(u64, RowData)>,
    pub toast_seq: u64,
    pub update_info: Option<ReleaseInfo>,
    pub update_busy: bool,
    pub tasks: Vec<tokio::task::AbortHandle>,
    pub loaded_routes: std::collections::HashSet<String>,
    pub last_event_refresh: Option<std::time::Instant>,
    pub credit_screenshot: Option<std::path::PathBuf>,
    pub seen_announcement_id: Option<String>,
    pub settings_banner: String,
    pub google_flow: GoogleLoginFlow,
    pub google_cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl State {
    fn new() -> Self {
        // Default: live website server, so the portable exe works out of
        // the box. TETHERLAB_API_URL overrides for local development.
        let base = std::env::var("TETHERLAB_API_URL")
            .unwrap_or_else(|_| "https://tetherlab.gt.tc/api".to_owned());
        // Fail closed: plaintext HTTP only to loopback; remote API must be HTTPS.
        let base = if base.starts_with("https://")
            || base.starts_with("http://127.0.0.1")
            || base.starts_with("http://localhost")
        {
            base
        } else {
            "https://tetherlab.gt.tc/api".to_owned()
        };
        Self {
            api: ApiClient::new(base),
            store: KeyringStore,
            config: None,
            user: None,
            route: "overview".into(),
            generation: 0,
            range: "daily".into(),
            sim_search: String::new(),
            sim_network: String::new(),
            sim_sort: "catalogue".into(),
            sim_page: 1,
            products: Vec::new(),
            wallet_balance: 0.0,
            holdings: Vec::new(),
            send_key: None,
            send_fingerprint: String::new(),
            send_verified_email: String::new(),
            send_receiver_name: String::new(),
            selected_product: None,
            selected_duration: 90,
            sim_key: None,
            networks: Vec::new(),
            ledger_filter: String::new(),
            ledger_page: 1,
            payment_network: "trc20".into(),
            invoice_page: 1,
            tx_search: String::new(),
            tx_network: String::new(),
            tx_status: String::new(),
            tx_from: String::new(),
            tx_to: String::new(),
            tx_sort: "created".into(),
            tx_dir: "desc".into(),
            tx_page: 1,
            deposit_page: 1,
            deposit_rows_all: Vec::new(),
            notif_search: String::new(),
            notif_page: 1,
            docs_search: String::new(),
            doc_open: 0,
            palette_query: String::new(),
            palette_selected: -1,
            palette_selected_id: None,
            simulations: HashMap::new(),
            drawer_reference: String::new(),
            toasts: Vec::new(),
            toast_seq: 0,
            update_info: None,
            update_busy: false,
            tasks: Vec::new(),
            loaded_routes: std::collections::HashSet::new(),
            last_event_refresh: None,
            credit_screenshot: None,
            seen_announcement_id: None,
            settings_banner: String::new(),
            google_flow: GoogleLoginFlow::default(),
            google_cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }
    fn flags(&self) -> FeatureFlags {
        self.config
            .as_ref()
            .map(|c| c.settings.feature_flags.clone())
            .unwrap_or_default()
    }
    fn firebase(&self) -> Option<FirebaseConfig> {
        self.config.as_ref().and_then(|c| {
            if c.auth_mode == "firebase" {
                c.firebase.clone()
            } else {
                None
            }
        })
    }
}

static STATE: OnceLock<Arc<Mutex<State>>> = OnceLock::new();
static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();

pub fn state() -> Arc<Mutex<State>> {
    STATE
        .get_or_init(|| Arc::new(Mutex::new(State::new())))
        .clone()
}
fn runtime() -> &'static tokio::runtime::Runtime {
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime")
    })
}
fn base64_encode(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        out.push(T[(b[0] >> 2) as usize] as char);
        out.push(T[(((b[0] & 3) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            T[(((b[1] & 15) << 2) | (b[2] >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            T[(b[2] & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}
fn spawn<F>(future: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    runtime().spawn(future);
}

#[allow(clippy::too_many_arguments)]
fn row(
    id: &str,
    title: &str,
    subtitle: &str,
    meta: &str,
    badge: &str,
    value: &str,
    detail: &str,
    action_label: &str,
    flag: bool,
    fraction: f32,
) -> RowData {
    RowData {
        id: id.into(),
        title: title.into(),
        subtitle: subtitle.into(),
        meta: meta.into(),
        badge: badge.into(),
        value: value.into(),
        detail: detail.into(),
        action_label: action_label.into(),
        flag,
        fraction,
        price_90: "".into(),
        price_180: "".into(),
        duration: 90,
        balance_label: "".into(),
        affordable: false,
    }
}
/// Mini-card balance state (v0.1.44, prices in USDT since v0.1.45): affordable shows nothing extra;
/// insufficient shows only the exact shortfall ("Need 200 more").
fn product_balance_state(balance: f64, price: f64) -> (bool, String) {
    if balance >= price {
        (true, String::new())
    } else {
        (false, format!("Need {} more", format_number(price - balance)))
    }
}

/// Networks present in the catalogue (dynamic), canonical order
/// first then A-Z; selected-but-empty stays listed for empty state.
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

fn product_row(p: &Product, balance: f64, enabled: bool, maintenance: bool, duration: i64) -> RowData {
    let price = p.price_for(duration);
    let (affordable, balance_label) = product_balance_state(balance, price);
    let mut r = row(
        &p.id, &p.name, &p.description, icon_glyph(&p.icon),
        &p.network.to_uppercase(), &format_number(p.simulated_usdt_amount),
        &format_number(price),
        &if maintenance { "Maintenance".to_owned() }
         else if !enabled { "Disabled".to_owned() }
         else if !affordable { "Add USDT".to_owned() }
         else { "Buy".to_owned() },
        // Insufficient stays enabled: it routes to Wallet (Add USDT),
        // guarded again in the product action. Maintenance/disabled off.
        enabled && !maintenance, 0.0,
    );
    r.price_90 = format_number(p.price_90()).into();
    r.price_180 = format_number(p.price_180()).into();
    r.duration = duration as i32;
    r.balance_label = balance_label.into();
    r.affordable = affordable;
    r
}

/// Canonical network order for holdings (TRC20, BEP20, ERC20, then A-Z),
/// positive holdings only — a zero holding renders as the empty state.
fn sorted_holdings(holdings: &[NetworkHolding]) -> Vec<NetworkHolding> {
    let rank = |n: &str| match n.to_uppercase().as_str() {
        "TRC20" => 0,
        "BEP20" => 1,
        "ERC20" => 2,
        _ => 3,
    };
    let mut out: Vec<NetworkHolding> = holdings
        .iter()
        .filter(|h| h.amount > 0.0 && !h.network.trim().is_empty())
        .cloned()
        .collect();
    out.sort_by(|a, b| {
        rank(&a.network)
            .cmp(&rank(&b.network))
            .then_with(|| a.network.to_uppercase().cmp(&b.network.to_uppercase()))
    });
    out
}

fn holding_rows(holdings: &[NetworkHolding]) -> Vec<RowData> {
    sorted_holdings(holdings)
        .iter()
        .map(|h| {
            let network = h.network.to_uppercase();
            row(
                &network,
                &network,
                network_label(&h.network.to_lowercase()),
                &pluralize(h.orders, "order"),
                &network,
                &format_number(h.amount),
                &pluralize(h.orders, "order"),
                "",
                true,
                0.0,
            )
        })
        .collect()
}

fn transfer_source_label(source: &str, network: Option<&str>) -> String {
    if source.eq_ignore_ascii_case("holding") {
        match network.filter(|n| !n.trim().is_empty()) {
            Some(n) => format!("{} holding", n.to_uppercase()),
            None => "F USDT holding".to_owned(),
        }
    } else {
        "Buying balance".to_owned()
    }
}

fn transfer_rows(items: &[Transfer]) -> Vec<RowData> {
    items
        .iter()
        .map(|tr| {
            let received = tr.is_received();
            let email = if !tr.counterparty_email.is_empty() {
                tr.counterparty_email.clone()
            } else {
                tr.receiver_email.clone()
            };
            row(
                if tr.reference.is_empty() { &tr.id } else { &tr.reference },
                tr.counterparty_display_name(),
                &email,
                &transfer_source_label(&tr.source, tr.network.as_deref()),
                &status_label(&tr.status),
                &format!("{}{}", if received { "+" } else { "-" }, usdt(tr.amount)),
                &format_date(&tr.created_at),
                if received { "received" } else { "sent" },
                received,
                0.0,
            )
        })
        .collect()
}

/// Apply a fresh wallet everywhere it shows: buying balance (Overview
/// hero, USDT page, Wallet hero) + per-network holdings mini boxes.
fn apply_wallet(app: &AppWindow, wallet: &Wallet) {
    {
        let st = state();
        let mut guard = st.lock().unwrap();
        guard.wallet_balance = wallet.demo_credit_balance;
        guard.holdings = wallet.network_holdings.clone();
    }
    app.set_wallet_balance(format_number(wallet.demo_credit_balance).into());
    app.set_stat_balance(format_number(wallet.demo_credit_balance).into());
    app.set_sim_balance(usdt(wallet.demo_credit_balance).into());
    app.set_sub_balance(usdt(wallet.demo_credit_balance).into());
    app.set_holding_rows(model(holding_rows(&wallet.network_holdings)));
    app.set_holding_total(usdt(wallet.holdings_total()).into());
}

fn send_available(app: &AppWindow) -> f64 {
    let st = state();
    let guard = st.lock().unwrap();
    if app.get_send_source().as_str() == "holding" {
        let network = app.get_send_network().to_string();
        guard
            .holdings
            .iter()
            .filter(|h| h.network.eq_ignore_ascii_case(&network))
            .map(|h| h.amount)
            .sum()
    } else {
        guard.wallet_balance
    }
}

fn refresh_send_available(app: &AppWindow) {
    let available = send_available(app);
    let source = if app.get_send_source().as_str() == "holding" {
        let network = app.get_send_network().to_string();
        if network.is_empty() {
            "F USDT holding".to_owned()
        } else {
            format!("{} F USDT holding", network.to_uppercase())
        }
    } else {
        "Buying balance".to_owned()
    };
    app.set_send_available(format!("Available: {} · {}", usdt(available), source).into());
    let holdings = state().lock().unwrap().holdings.clone();
    app.set_holding_rows(model(holding_rows(&holdings)));
}

fn parse_send_amount(text: &str) -> Result<f64, String> {
    let cleaned: String = text
        .trim()
        .chars()
        .filter(|c| *c != ',' && !c.is_whitespace())
        .collect();
    let amount: f64 = cleaned
        .parse()
        .map_err(|_| "Enter an amount in USDT, for example 250.".to_owned())?;
    if !amount.is_finite() || amount < 1.0 {
        return Err("Enter at least 1 USDT.".into());
    }
    if (amount * 100.0 - (amount * 100.0).round()).abs() > 1e-6 {
        return Err("Use at most 2 decimal places.".into());
    }
    Ok(amount)
}

fn open_send(app: &AppWindow) {
    let (holdings, balance) = {
        let st = state();
        let guard = st.lock().unwrap();
        (guard.holdings.clone(), guard.wallet_balance)
    };
    let positive = sorted_holdings(&holdings);
    {
        let st = state();
        let mut guard = st.lock().unwrap();
        // Keep send_key/fingerprint: reopening and reviewing the
        // identical send reuses the same idempotency key, so a lost
        // response can never double-send. review_send resets the key
        // when any detail changes; success clears both.
        guard.send_verified_email.clear();
        guard.send_receiver_name.clear();
    }
    app.set_send_step(0);
    app.set_send_email("".into());
    app.set_send_amount("".into());
    app.set_send_receiver_name("".into());
    app.set_send_lookup_error("".into());
    app.set_send_error("".into());
    app.set_send_success_body("".into());
    app.set_send_busy(false);
    app.set_send_lookup_busy(false);
    // Default source: F USDT holdings when the user has any, else the
    // buying balance. Balance is only a tie-breaker label here; the
    // fresh wallet fetch below corrects stale state.
    let _ = balance;
    if let Some(first) = positive.first() {
        app.set_send_source("holding".into());
        app.set_send_network(first.network.to_uppercase().into());
    } else {
        app.set_send_source("balance".into());
        app.set_send_network("".into());
    }
    refresh_send_available(app);
    app.set_send_open(true);
    // Fresh wallet so holdings/available are current even when Send is
    // opened from Overview before Wallet was ever visited.
    let api = state().lock().unwrap().api.clone();
    let weak = app.as_weak();
    spawn(async move {
        if let Ok(envelope) = api.wallet().await {
            let _ = weak.upgrade_in_event_loop(move |app| {
                apply_wallet(&app, &envelope.wallet);
                if app.get_send_open() && app.get_send_step() == 0 {
                    // Only re-default while the form is untouched.
                    if app.get_send_amount().trim().is_empty() {
                        let positive = sorted_holdings(&envelope.wallet.network_holdings);
                        if app.get_send_source().as_str() == "holding"
                            && send_available(&app) <= 0.0
                        {
                            match positive.first() {
                                Some(first) => {
                                    app.set_send_network(first.network.to_uppercase().into())
                                }
                                None => app.set_send_source("balance".into()),
                            }
                        } else if app.get_send_source().as_str() == "balance"
                            && !positive.is_empty()
                            && app.get_send_email().trim().is_empty()
                        {
                            app.set_send_source("holding".into());
                            app.set_send_network(
                                positive[0].network.to_uppercase().into(),
                            );
                        }
                    }
                    refresh_send_available(&app);
                }
            });
        }
    });
}

fn lookup_send_receiver(app: &AppWindow) {
    let email = app.get_send_email().trim().to_owned();
    if !valid_email(&email) {
        app.set_send_lookup_error("Enter a valid email address.".into());
        app.set_send_receiver_name("".into());
        return;
    }
    app.set_send_lookup_busy(true);
    app.set_send_lookup_error("".into());
    let api = state().lock().unwrap().api.clone();
    let weak = app.as_weak();
    spawn(async move {
        let result = api.lookup_receiver(&email).await;
        let _ = weak.upgrade_in_event_loop(move |app| {
            app.set_send_lookup_busy(false);
            // Ignore a stale lookup if the email changed meanwhile.
            if !app.get_send_email().trim().eq_ignore_ascii_case(&email) {
                return;
            }
            match result {
                Ok(found) if found.found => {
                    let name = if found.display_name.trim().is_empty() {
                        email.clone()
                    } else {
                        found.display_name.clone()
                    };
                    {
                        let st = state();
                        let mut guard = st.lock().unwrap();
                        guard.send_verified_email = email.to_lowercase();
                        guard.send_receiver_name = name.clone();
                    }
                    app.set_send_receiver_name(name.into());
                    app.set_send_lookup_error("".into());
                }
                Ok(_) => {
                    state().lock().unwrap().send_verified_email.clear();
                    app.set_send_receiver_name("".into());
                    app.set_send_lookup_error(
                        transfer_error_message("receiver_not_found", "").into(),
                    );
                }
                Err(error) => {
                    state().lock().unwrap().send_verified_email.clear();
                    app.set_send_receiver_name("".into());
                    app.set_send_lookup_error(
                        transfer_error_message(&error.code, &error.message).into(),
                    );
                }
            }
        });
    });
}

fn review_send(app: &AppWindow) {
    let email = app.get_send_email().trim().to_owned();
    let (verified, receiver_name) = {
        let st = state();
        let guard = st.lock().unwrap();
        (guard.send_verified_email.clone(), guard.send_receiver_name.clone())
    };
    let fail = |app: &AppWindow, message: &str| app.set_send_error(message.into());
    if !valid_email(&email) {
        return fail(app, "Enter the receiver's email address.");
    }
    if verified != email.to_lowercase() || receiver_name.is_empty() {
        return fail(app, "Tap Check to confirm who will receive this first.");
    }
    let amount = match parse_send_amount(&app.get_send_amount()) {
        Ok(amount) => amount,
        Err(message) => return fail(app, &message),
    };
    let source = app.get_send_source().to_string();
    let network = app.get_send_network().to_string();
    if source == "balance" && amount.fract() != 0.0 {
        return fail(app, "Buying-balance sends must be a whole number of USDT.");
    }
    if source == "holding" && network.is_empty() {
        return fail(app, "Pick a network holding to send from.");
    }
    let available = send_available(app);
    if amount > available + 1e-9 {
        return fail(
            app,
            &format!(
                "Only {} available in {}. Lower the amount.",
                usdt(available),
                transfer_source_label(&source, Some(&network)).to_lowercase()
            ),
        );
    }
    // One idempotency key per exact attempt; changing any detail
    // after a failed try starts a new attempt with a fresh key.
    let fingerprint = format!("{}|{amount}|{source}|{network}", email.to_lowercase());
    {
        let st = state();
        let mut guard = st.lock().unwrap();
        if guard.send_fingerprint != fingerprint {
            guard.send_fingerprint = fingerprint;
            guard.send_key = None;
        }
    }
    app.set_send_error("".into());
    app.set_send_confirm_body(
        format!(
            "To: {} ({})\nAmount: {}\nFrom: {}\n{} after: {}\n\nF USDT stays inside TETHERLAB — this does not send anything to an external wallet or blockchain.",
            receiver_name,
            email,
            usdt(amount),
            transfer_source_label(&source, Some(&network)),
            if source == "holding" {
                format!("{} holding", network.to_uppercase())
            } else {
                "Buying balance".to_owned()
            },
            usdt(available - amount),
        )
        .into(),
    );
    app.set_send_step(1);
}

fn submit_send(app: &AppWindow) {
    if app.get_send_busy() {
        return;
    }
    let email = app.get_send_email().trim().to_owned();
    let amount = match parse_send_amount(&app.get_send_amount()) {
        Ok(amount) => amount,
        Err(message) => {
            app.set_send_error(message.into());
            app.set_send_step(0);
            return;
        }
    };
    let source = app.get_send_source().to_string();
    let network = app.get_send_network().to_string();
    let receiver_name = state().lock().unwrap().send_receiver_name.clone();
    let key = {
        let st = state();
        let mut guard = st.lock().unwrap();
        guard
            .send_key
            .get_or_insert_with(new_idempotency_key)
            .clone()
    };
    app.set_send_busy(true);
    app.set_send_error("".into());
    let api = state().lock().unwrap().api.clone();
    let weak = app.as_weak();
    spawn(async move {
        let result = api
            .send_transfer(
                &email,
                amount,
                &source,
                if source == "holding" {
                    Some(network.as_str())
                } else {
                    None
                },
                &key,
            )
            .await;
        let _ = weak.upgrade_in_event_loop(move |app| {
            app.set_send_busy(false);
            match result {
                Ok(response) => {
                    {
                        let st = state();
                        let mut guard = st.lock().unwrap();
                        guard.send_key = None;
                        guard.send_fingerprint.clear();
                        guard.send_verified_email.clear();
                    }
                    if let Some(wallet) = &response.wallet {
                        apply_wallet(&app, wallet);
                    }
                    let name = if receiver_name.is_empty() {
                        response.transfer.counterparty_display_name().to_owned()
                    } else {
                        receiver_name.clone()
                    };
                    app.set_send_success_body(
                        format!(
                            "Sent {} to {}.\nFrom: {}{}\n\nF · in-app only — nothing left TETHERLAB.",
                            usdt(amount),
                            name,
                            transfer_source_label(&source, Some(&network)),
                            if response.transfer.reference.is_empty() {
                                String::new()
                            } else {
                                format!("\nReference: {}", response.transfer.reference)
                            },
                        )
                        .into(),
                    );
                    app.set_send_step(2);
                    toast(
                        &app,
                        "success",
                        "USDT sent",
                        &format!("{} sent to {}.", usdt(amount), name),
                    );
                    // Refresh wallet/overview/history behind the dialog.
                    refresh(&app);
                }
                Err(error) => {
                    // Keep the same idempotency key: tapping Confirm
                    // Send again retries the identical attempt.
                    app.set_send_error(
                        transfer_error_message(&error.code, &error.message).into(),
                    );
                }
            }
        });
    });
}

/// Dev-only screenshot fixture: populated Overview / Wallet / Send /
/// USDT catalogue (incl. sample holdings + transfers) without sign-in.
/// Sample data only; compiled out of release builds without dev-tools.
#[cfg(any(debug_assertions, feature = "dev-tools"))]
#[allow(dead_code)]
pub fn evidence_fixture(app: &AppWindow) {
    // Sample data only (no live sign-in). Route via
    // TETHERLAB_EVIDENCE_ROUTE=overview|wallet|simulator|send|send-confirm
    // (default simulator, the historical catalogue evidence).
    let mk = |id: &str, name: &str, network: &str, amount: f64, p90: f64, p180: f64| Product {
        id: id.to_owned(), name: name.to_owned(), network: network.to_owned(),
        simulated_usdt_amount: amount, demo_credit_cost: p90,
        price_90_credits: p90, price_180_credits: p180,
        description: "F USDT package · fictional in-app value".to_owned(),
        icon: "usdt".to_owned(), active: true, sort_order: 0,
        created_at: String::new(), updated_at: String::new(),
    };
    let products = vec![
        mk("ev1", "FLASH USDT", "TRC20", 3000.0, 60.0, 100.0),
        mk("ev2", "FLASH USDT", "BEP20", 100000.0, 440.0, 700.0),
        mk("ev3", "FLASH USDT PRO", "ERC20", 10000.0, 150.0, 260.0),
        mk("ev4", "FLASH USDT", "TRC20", 5000.0, 90.0, 150.0),
        mk("ev5", "FLASH USDT MAX", "BEP20", 50000.0, 260.0, 440.0),
        mk("ev6", "FLASH USDT", "ERC20", 1000.0, 40.0, 70.0),
    ];
    let wallet = Wallet {
        user_id: "evidence".into(),
        demo_credit_balance: 500.0,
        network_holdings: vec![
            NetworkHolding { network: "TRC20".into(), amount: 3000.0, orders: 1 },
            NetworkHolding { network: "BEP20".into(), amount: 5000.0, orders: 2 },
            NetworkHolding { network: "ERC20".into(), amount: 1000.0, orders: 1 },
        ],
        updated_at: String::new(),
    };
    {
        let st = state();
        let mut guard = st.lock().unwrap();
        guard.products = products.clone();
        guard.send_verified_email = "aman@example.com".into();
        guard.send_receiver_name = "Aman Kumar".into();
    }
    apply_wallet(app, &wallet);
    app.set_selected_duration(90);
    app.set_networks(ModelRc::new(VecModel::from(
        networks_from(&products, "").into_iter()
            .map(slint::SharedString::from).collect::<Vec<_>>())));
    app.set_product_count(product_count_label(products.len()).into());
    app.set_product_rows(model(products.iter()
        .map(|p| product_row(p, 500.0, true, false, 90)).collect()));
    app.set_stat_runs("4".into());
    app.set_stat_volume("9,000".into());
    app.set_welcome_title("Welcome back, Evidence".into());
    app.set_user_name("Evidence User".into());
    app.set_user_email("evidence@example.com".into());
    app.set_user_tier("Free".into());
    app.set_initials("EU".into());
    app.set_wallet_pending("1".into());
    app.set_wallet_ledger_total("6".into());
    app.set_credit_wallet_address("TExamplePaymentWalletAddressForEvidenceOnly".into());
    app.set_credit_wallet_network("TRC20".into());
    app.set_announcement_rows(model(vec![row(
        "ev-ann", "Send F USDT to friends",
        "You can now send F USDT from your holdings or buying balance to any TETHERLAB user by email — in-app only.",
        "", "", "", "24 Dec 2026", "", false, 0.0,
    )]));
    let transfer = |direction: &str, name: &str, email: &str, amount: f64,
                    source: &str, network: Option<&str>, reference: &str| Transfer {
        id: reference.into(), direction: direction.into(),
        counterparty_name: name.into(), counterparty_email: email.into(),
        receiver_name: String::new(), receiver_email: String::new(),
        amount, source: source.into(), network: network.map(str::to_owned),
        status: "completed".into(), created_at: "2026-12-24T09:30:00Z".into(),
        reference: reference.into(),
    };
    app.set_transfer_rows(model(transfer_rows(&[
        transfer("sent", "Aman Kumar", "aman@example.com", 250.0, "holding", Some("TRC20"), "TL-TR-1001"),
        transfer("received", "Bhuvan S", "bhuvan@example.com", 100.0, "balance", None, "TL-TR-1000"),
    ])));
    app.set_ledger_rows(model(vec![
        row("ev-l1", "Add USDT approved", "", "500 USDT", "Add USDT approved",
            "+500 USDT", "24 Dec 2026, 09:12", "", true, 0.0),
        row("ev-l2", "FLASH USDT · TRC20", "", "440 USDT", "Run spend",
            "-60 USDT", "24 Dec 2026, 09:20", "", false, 0.0),
    ]));
    app.set_request_rows(model(vec![row(
        "ev-r1", "Add 500 USDT", "Awaiting admin verification", "",
        "Pending", "500 USDT", "24 Dec 2026, 09:12", "", false, 0.0,
    )]));
    app.set_page_loading(false);
    app.set_evidence_static(true);
    app.set_booting(false);
    app.set_signed_in(true);
    app.set_connected(true);
    let route = std::env::var("TETHERLAB_EVIDENCE_ROUTE")
        .unwrap_or_else(|_| "simulator".into());
    match route.as_str() {
        "overview" => app.set_route("overview".into()),
        "wallet" => app.set_route("wallet".into()),
        "send" | "send-confirm" => {
            app.set_route("wallet".into());
            app.set_send_source("holding".into());
            app.set_send_network("TRC20".into());
            app.set_send_email("aman@example.com".into());
            app.set_send_receiver_name("Aman Kumar".into());
            app.set_send_amount("250".into());
            refresh_send_available(app);
            if route == "send-confirm" {
                review_send(app);
            }
            app.set_send_open(true);
        }
        _ => app.set_route("simulator".into()),
    }
}

fn refresh_product_rows(app: &AppWindow) {
    // ALL products render in the scrolling grid — no take/limit.
    // sim_network holds the selected network uppercase ("" = All).
    let (products, duration, balance, enabled, maintenance, network) = {
        let st = state(); let guard = st.lock().unwrap();
        (guard.products.clone(), guard.selected_duration, guard.wallet_balance,
         guard.flags().simulator_enabled,
         guard.config.as_ref().map(|c| c.settings.maintenance_mode).unwrap_or(false),
         guard.sim_network.clone())
    };
    app.set_selected_network(network.clone().into());
    app.set_networks(ModelRc::new(VecModel::from(
        networks_from(&products, &network).into_iter()
            .map(slint::SharedString::from).collect::<Vec<_>>())));
    let visible: Vec<&Product> = products.iter()
        .filter(|p| network.is_empty() || p.network.to_uppercase() == network)
        .collect();
    app.set_product_count(product_count_label(visible.len()).into());
    app.set_product_rows(model(visible.iter()
        .map(|p| product_row(p, balance, enabled, maintenance, duration))
        .collect()));
}
fn model(rows: Vec<RowData>) -> ModelRc<RowData> {
    ModelRc::new(VecModel::from(rows))
}
fn summary(page: i64, page_size: i64, total: i64) -> (String, i32) {
    if total == 0 {
        return (String::new(), 1);
    }
    let pages = ((total + page_size - 1) / page_size).max(1);
    let from = (page - 1) * page_size + 1;
    let to = (page * page_size).min(total);
    (format!("{from}–{to} of {total}"), pages as i32)
}

/// Deposit-history rows use the exact RowData shape of USDT-history rows
/// (v0.1.23 same-to-same HistoryPage). `action_label` carries the raw
/// status key used only for the shared status filter.
fn deposit_status_key(raw: &str) -> &'static str {
    match raw {
        "completed" | "paid" | "confirmed" | "credited" => "completed",
        "failed" | "expired" | "cancelled" | "canceled" | "rejected" => "failed",
        "refunded" => "refunded",
        "pending" | "awaiting_payment" => "pending",
        _ => "other",
    }
}

fn deposit_row_matches(row: &RowData, search: &str, network: &str, status: &str) -> bool {
    if !network.is_empty() && !row.badge.eq_ignore_ascii_case(network) {
        return false;
    }
    if !status.is_empty() && row.action_label.as_str() != status {
        return false;
    }
    let needle = search.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    [
        row.title.as_str(),
        row.subtitle.as_str(),
        row.value.as_str(),
        row.badge.as_str(),
        row.meta.as_str(),
    ]
    .iter()
    .any(|field| field.to_lowercase().contains(&needle))
}

/// Apply the shared search/network/status filters + pagination to the
/// merged deposit rows, mirroring the server-side USDT-history behaviour.
fn apply_deposit_rows(app: &AppWindow) {
    let (rows, page, pages, text) = {
        let st = state();
        let mut guard = st.lock().unwrap();
        let filtered: Vec<RowData> = guard
            .deposit_rows_all
            .iter()
            .filter(|row| {
                deposit_row_matches(row, &guard.tx_search, &guard.tx_network, &guard.tx_status)
            })
            .cloned()
            .collect();
        let total = filtered.len() as i64;
        let page_size = 15i64;
        let pages = ((total + page_size - 1) / page_size).max(1);
        guard.deposit_page = guard.deposit_page.clamp(1, pages);
        let page = guard.deposit_page;
        let start = ((page - 1) * page_size) as usize;
        let rows: Vec<RowData> = filtered
            .into_iter()
            .skip(start)
            .take(page_size as usize)
            .collect();
        let (text, pages) = summary(page, page_size, total);
        (rows, page as i32, pages, text)
    };
    app.set_deposit_page(page);
    app.set_deposit_pages(pages);
    app.set_deposit_summary(text.into());
    app.set_deposit_rows(model(rows));
}

pub fn toast(app: &AppWindow, kind: &str, title: &str, body: &str) {
    let id = {
        let st = state();
        let mut guard = st.lock().unwrap();
        guard.toast_seq += 1;
        let id = guard.toast_seq;
        guard.toasts.push((
            id,
            row(
                &id.to_string(),
                title,
                body,
                "",
                kind,
                "",
                "",
                "",
                false,
                0.0,
            ),
        ));
        while guard.toasts.len() > 5 {
            guard.toasts.remove(0);
        }
        app.set_toast_rows(model(guard.toasts.iter().map(|(_, r)| r.clone()).collect()));
        id
    };
    let weak = app.as_weak();
    spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(5200)).await;
        let _ = weak.upgrade_in_event_loop(move |app| {
            let st = state();
            let mut guard = st.lock().unwrap();
            guard.toasts.retain(|(toast_id, _)| *toast_id != id);
            app.set_toast_rows(model(guard.toasts.iter().map(|(_, r)| r.clone()).collect()));
        });
    });
}

fn apply_config(app: &AppWindow) {
    let st = state();
    let mut guard = st.lock().unwrap();
    if let Some(config) = guard.config.clone() {
        app.set_app_name(config.settings.app_name.clone().into());
        app.set_version(config.settings.version.clone().into());
        guard.settings_banner = config.settings.announcement_banner.clone();
        if guard.seen_announcement_id.is_none() {
            app.set_banner(config.settings.announcement_banner.clone().into());
        }
        app.set_maintenance(
            if config.settings.maintenance_mode {
                config.settings.maintenance_message.clone()
            } else {
                String::new()
            }
            .into(),
        );
        let firebase = config.auth_mode == "firebase" && config.firebase.is_some();
        app.set_firebase_mode(firebase);
        app.set_auth_mode_label(
            if firebase {
                "Firebase Auth"
            } else {
                dev_strings::LOCAL_AUTH_LABEL
            }
            .into(),
        );
        app.set_simulator_enabled(config.settings.feature_flags.simulator_enabled);
        app.set_payments_enabled(config.settings.feature_flags.crypto_payments_enabled);
        app.set_credit_requests_enabled(config.settings.feature_flags.credit_requests_enabled);
        app.set_credit_wallet_address(config.settings.payment_wallet_address.clone().into());
        app.set_credit_wallet_network(config.settings.payment_wallet_network.clone().into());
        app.set_test_double(config.payment_provider_is_test_double);
    }
}

/// Download+cache the Google profile photo async (v0.1.41); initials
/// stay until it lands, and forever if none / fetch fails.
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
    let Some(cache_dir) = pref_path("avatar-cache") else { return };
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

fn apply_user(app: &AppWindow) {
    let avatar_url = {
        let st = state();
        let guard = st.lock().unwrap();
        guard.user.as_ref().and_then(|u| u.avatar_url.clone())
    };
    load_avatar(app, avatar_url.as_deref());
    let st = state();
    let guard = st.lock().unwrap();
    match &guard.user {
        Some(user) => {
            app.set_signed_in(true);
            app.set_user_name(user.full_name.clone().into());
            app.set_user_email(user.email.clone().into());
            app.set_user_status(status_label(&user.status).into());
            app.set_user_tier(
                if user.subscription_tier == "pro" {
                    "Pro"
                } else {
                    "Free"
                }
                .into(),
            );
            app.set_initials(avatar_initials(&user.full_name).into());
            app.set_settings_name(user.full_name.clone().into());
            app.set_settings_badges(
                format!(
                    "{} · {} · {} · {}",
                    status_label(&user.status),
                    if user.email_verified {
                        "Email verified"
                    } else {
                        "Email not verified"
                    },
                    if user.auth_provider == "firebase" {
                        "Firebase Auth"
                    } else {
                        dev_strings::LOCAL_AUTH_LABEL
                    },
                    if user.subscription_tier == "pro" {
                        "Pro plan"
                    } else {
                        "Free plan"
                    }
                )
                .into(),
            );
            app.set_settings_expiry(
                user.subscription_expires_at
                    .as_ref()
                    .map(|date| format!("Pro access until {}", format_date(date)))
                    .unwrap_or_default()
                    .into(),
            );
        }
        None => {
            app.set_signed_in(false);
            app.set_unread(0);
        }
    }
}

const DOCS: [(&str, &str, &str); 7] = [
    ("What TETHERLAB is (and is not)",
     "TETHERLAB is an F tool for learning how USDT-style transfers work on TRC20 (TRON), ERC20 (Ethereum) and BEP20 (BNB Smart Chain). It is not affiliated with Tether, does not issue or redeem USDT, and never custodies funds.",
     "All USDT shown in TETHERLAB is fictional F value with no cash value. It cannot be withdrawn to an external wallet or exchanged for real assets; sending only moves F value between TETHERLAB accounts."),
    ("Local Mode",
     "Buying a package happens entirely on the TETHERLAB server. The price is debited from your buying balance and the package amount is added to your F USDT holding on that network, with an F step log explaining the fee and confirmation model.",
     "A reference (TL-…) is an internal ID. It is not a blockchain transaction hash, and no block confirmation exists for it. Any product claiming otherwise is misleading you."),
    ("Testnet mode",
     "Testnets are public test blockchains with valueless test assets. TETHERLAB shows verified configuration for TRON Shasta, Ethereum Sepolia and BSC testnet, with links to official explorers and faucets.",
     "There is no official Tether USDT contract on Sepolia or BSC testnet — tokens labelled USDT there are third-party mocks. TRON provides a test token on Shasta; it is not Tether-issued. Transaction broadcast is unavailable in this build, and TETHERLAB will never ask for your seed phrase or private key."),
    ("USDT balance, holdings and sending",
     "Your buying balance (shown in USDT) buys F USDT packages. Bought packages appear under My F USDT, grouped by network. Add USDT from Wallet: pay, submit the transaction ID and screenshot, and the balance is added after admin approval. Every movement is recorded in the server-side ledger.",
     "Send moves F USDT to another TETHERLAB user by email, from a network holding or from your buying balance. It never leaves TETHERLAB: nothing is broadcast, withdrawn, or sent to an external wallet, and F USDT has no cash value."),
    ("Crypto subscription payments",
     "Cryptocurrency is the only external payment method, and it buys software access only. An invoice is created per plan and network, expires after 30 minutes, and access is granted only after independent verification — a signed provider webhook matched against the invoice amount, currency and reference.",
     "Manual admin review can reject or mark an invoice refunded; it can never grant access. When the labelled test-double provider is configured, no payment processor is connected, invoices are clearly labelled as test-double records, and no real receiving address exists."),
    ("Safety rules",
     "Never enter a seed phrase or private key into any app, support chat or website claiming to 'verify' your wallet. Legitimate software never needs them.",
     "Check the network before any real transfer: sending ERC20 USDT to a TRC20 address (or the reverse) on mainnet can permanently lose funds. Practising that distinction is exactly what this is for."),
    ("Keyboard shortcuts",
     "Ctrl+K opens and closes page search (arrow keys choose, Enter opens). Ctrl+1 Overview, Ctrl+2 USDT, Ctrl+3 Transactions, Ctrl+, Settings. Esc closes dialogs and panels. Shortcuts do not fire while you are typing in a text field.",
     ""),
];

fn apply_docs(app: &AppWindow) {
    let st = state();
    let guard = st.lock().unwrap();
    let query = guard.docs_search.to_lowercase();
    let rows: Vec<RowData> = DOCS
        .iter()
        .filter(|(title, a, b)| {
            query.is_empty()
                || title.to_lowercase().contains(&query)
                || a.to_lowercase().contains(&query)
                || b.to_lowercase().contains(&query)
        })
        .map(|(title, a, b)| row(title, title, a, "", "", "", b, "", false, 0.0))
        .collect();
    app.set_doc_rows(model(rows));
    app.set_doc_open(guard.doc_open);
}

fn palette_filtered_ids(query: &str) -> Vec<&'static str> {
    let labels: Vec<&str> = ROUTES.iter().map(|(_, label, _)| *label).collect();
    interaction::palette_filter(&labels, query)
        .into_iter()
        .map(|index| ROUTES[index].0)
        .collect()
}

fn apply_palette(app: &AppWindow) {
    let unread = app.get_unread();
    let unread_label = format!("{unread} unread");
    let (rows, selected, status) = {
        let st = state();
        let mut guard = st.lock().unwrap();
        let filtered = palette_filtered_ids(&guard.palette_query);
        let selected = interaction::palette_selection_after_filter(
            guard.palette_selected_id.as_deref(),
            guard.palette_selected,
            &filtered,
        );
        guard.palette_selected = selected;
        guard.palette_selected_id = if selected >= 0 {
            Some(filtered[selected as usize].to_owned())
        } else {
            None
        };
        let rows: Vec<RowData> = filtered
            .iter()
            .map(|id| {
                let (_, label, shortcut) = ROUTES.iter().find(|(route, _, _)| route == id).unwrap();
                row(
                    id,
                    label,
                    "",
                    shortcut,
                    if *id == "notifications" && unread > 0 {
                        &unread_label
                    } else {
                        ""
                    },
                    "",
                    "",
                    "",
                    false,
                    0.0,
                )
            })
            .collect();
        let status = if filtered.is_empty() {
            "No matching page.".to_owned()
        } else if filtered.len() == 1 {
            "1 page".to_owned()
        } else {
            format!("{} pages", filtered.len())
        };
        (rows, selected, status)
    };
    app.set_palette_rows(model(rows));
    app.set_palette_selected(selected);
    app.set_palette_status(status.into());
}

fn palette_set_selected(app: &AppWindow, selected: i32) {
    let filtered = palette_filtered_ids(&state().lock().unwrap().palette_query);
    let selected = if filtered.is_empty() {
        -1
    } else {
        selected.clamp(0, filtered.len() as i32 - 1)
    };
    {
        let st = state();
        let mut guard = st.lock().unwrap();
        guard.palette_selected = selected;
        guard.palette_selected_id = if selected >= 0 {
            Some(filtered[selected as usize].to_owned())
        } else {
            None
        };
    }
    app.set_palette_selected(selected);
}

fn palette_close(app: &AppWindow) {
    app.set_palette_open(false);
    app.set_palette_query("".into());
    let st = state();
    let mut guard = st.lock().unwrap();
    guard.palette_query.clear();
    guard.palette_selected = -1;
    guard.palette_selected_id = None;
}

fn next_generation(app: &AppWindow) -> u64 {
    let st = state();
    let mut guard = st.lock().unwrap();
    guard.generation += 1;
    // Stale-while-revalidate: skeleton only on first visit to a route;
    // revisits keep current rows visible and refresh in background.
    let route = guard.route.clone();
    let first_visit = guard.loaded_routes.insert(route);
    app.set_page_loading(first_visit);
    app.set_page_error("".into());
    guard.generation
}
fn current(generation: u64) -> bool {
    state().lock().unwrap().generation == generation
}

fn refresh_unread(app: &AppWindow) {
    let api = state().lock().unwrap().api.clone();
    let weak = app.as_weak();
    spawn(async move {
        let unread = api
            .notifications("?page_size=50")
            .await
            .map(|page| page.items.iter().filter(|n| !n.read).count() as i32)
            .unwrap_or(0);
        let _ = weak.upgrade_in_event_loop(move |app| app.set_unread(unread));
    });
}

fn icon_glyph(icon: &str) -> &'static str {
    match icon {
        "layers" => "▦",
        "hexagon" => "⬡",
        "boxes" => "▣",
        "diamond" | "gem" => "◆",
        _ => "⚡",
    }
}

fn apply_messages(app: &AppWindow, st: MessagesState) {
    app.set_msg_unread(st.unread as i32);
    app.set_msg_rows(model(
        st.messages
            .iter()
            .map(|m| {
                row(
                    &m.id,
                    &m.body,
                    "",
                    "",
                    if m.sender == "admin" {
                        "Support"
                    } else {
                        "You"
                    },
                    "",
                    &format_date(&m.created_at),
                    "",
                    m.sender != "admin",
                    0.0,
                )
            })
            .collect(),
    ));
}
fn load_messages(app: &AppWindow, mark_read: bool) {
    let api = state().lock().unwrap().api.clone();
    let weak = app.as_weak();
    spawn(async move {
        if mark_read {
            let _ = api.read_messages().await;
        }
        if let Ok(st) = api.messages().await {
            let _ = weak.upgrade_in_event_loop(move |app| apply_messages(&app, st));
        }
    });
}
pub fn load_route(app: &AppWindow) {
    let route = state().lock().unwrap().route.clone();
    app.set_route(route.clone().into());
    if route == "docs" {
        app.set_page_loading(false);
        app.set_page_error("".into());
        apply_docs(app);
        return;
    }
    if route == "settings" {
        app.set_page_loading(false);
        app.set_page_error("".into());
        return;
    }
    let generation = next_generation(app);
    let api = state().lock().unwrap().api.clone();
    let weak = app.as_weak();
    spawn(async move {
        match route.as_str() {
            "overview" => {
                let range = state().lock().unwrap().range.clone();
                let (dashboard, announcements, wallet) = tokio::join!(
                    api.dashboard(&range),
                    api.announcements(),
                    api.wallet()
                );
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !current(generation) {
                        return;
                    }
                    app.set_page_loading(false);
                    match dashboard {
                        Ok(data) => {
                            let first = state()
                                .lock()
                                .unwrap()
                                .user
                                .as_ref()
                                .map(|u| {
                                    u.full_name
                                        .split_whitespace()
                                        .next()
                                        .unwrap_or("")
                                        .to_owned()
                                })
                                .unwrap_or_default();
                            app.set_welcome_title(format!("Welcome back, {first}").into());
                            app.set_stat_balance(format_number(data.demo_credit_balance).into());
                            app.set_stat_runs(data.total_simulation_runs.to_string().into());
                            app.set_stat_volume(
                                format_number(data.total_simulated_usdt_volume).into(),
                            );
                            app.set_stat_account(
                                if data.subscription_tier == "pro" {
                                    "Pro"
                                } else {
                                    "Free"
                                }
                                .into(),
                            );
                            let mut status = status_label(&data.account_status);
                            if let Some(first_char) = status.get_mut(0..1) {
                                first_char.make_ascii_uppercase();
                            }
                            app.set_stat_account_detail(format!("{status} account").into());
                            let max_runs = data
                                .activity
                                .iter()
                                .map(|p| p.runs)
                                .max()
                                .unwrap_or(0)
                                .max(1);
                            app.set_activity_rows(model(
                                data.activity
                                    .iter()
                                    .map(|p| {
                                        let label = format_date_only(&p.date);
                                        row(
                                            &p.date,
                                            &label.chars().take(6).collect::<String>(),
                                            "",
                                            "",
                                            "",
                                            &p.runs.to_string(),
                                            &format_number(p.simulated_volume),
                                            "",
                                            false,
                                            p.runs as f32 / max_runs as f32,
                                        )
                                    })
                                    .collect(),
                            ));
                            let total: f64 = data
                                .network_breakdown
                                .iter()
                                .map(|n| n.simulated_volume)
                                .sum();
                            app.set_breakdown_rows(model(
                                data.network_breakdown
                                    .iter()
                                    .map(|n| {
                                        row(
                                            &n.network,
                                            "",
                                            &format!(
                                                "{} · {}",
                                                pluralize(n.runs, "run"),
                                                simulated(n.simulated_volume)
                                            ),
                                            "",
                                            &n.network.to_uppercase(),
                                            "",
                                            "",
                                            "",
                                            false,
                                            if total > 0.0 {
                                                (n.simulated_volume / total) as f32
                                            } else {
                                                0.0
                                            },
                                        )
                                    })
                                    .collect(),
                            ));
                            {
                                let st = state();
                                let mut guard = st.lock().unwrap();
                                for run in &data.recent_simulations {
                                    guard.simulations.insert(run.id.clone(), run.clone());
                                }
                            }
                            app.set_recent_rows(model(
                                data.recent_simulations
                                    .iter()
                                    .map(|run| {
                                        row(
                                            &run.id,
                                            &run.reference,
                                            "",
                                            &status_label(&run.status),
                                            &run.network.to_uppercase(),
                                            &simulated(run.simulated_usdt_amount),
                                            &format_date(&run.created_at),
                                            "",
                                            false,
                                            0.0,
                                        )
                                    })
                                    .collect(),
                            ));
                        }
                        Err(error) => app.set_page_error(error.message.into()),
                    }
                    let rows = announcements
                        .map(|items| {
                            items
                                .items
                                .into_iter()
                                .take(4)
                                .map(|a| {
                                    row(
                                        &a.id,
                                        &a.title,
                                        &a.body,
                                        "",
                                        "",
                                        "",
                                        &format_date(&a.created_at),
                                        "",
                                        false,
                                        0.0,
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    app.set_announcement_rows(model(rows));
                    // Holdings strip + Send default; older servers
                    // simply return a wallet without holdings.
                    if let Ok(envelope) = wallet {
                        apply_wallet(&app, &envelope.wallet);
                    }
                });
            }
            "simulator" => {
                // Fetch every page (API caps page_size at 100): the
                // grid shows ALL products scrolling, no cap. Network
                // filtering is client-side over the full catalogue.
                let fetch_all = async {
                    let first = api.products("?page=1&page_size=100").await;
                    match first {
                        Ok(first) => {
                            let total = first.total;
                            let mut items = first.items;
                            let mut page = 2i64;
                            while (items.len() as i64) < total {
                                match api.products(
                                    &format!("?page={page}&page_size=100")).await {
                                    Ok(next) => {
                                        if next.items.is_empty() { break; }
                                        items.extend(next.items);
                                        page += 1;
                                    }
                                    Err(e) => return Err(e),
                                }
                            }
                            Ok(items)
                        }
                        Err(e) => Err(e),
                    }
                };
                let (products, wallet, sims) = tokio::join!(
                    fetch_all,
                    api.wallet(),
                    api.simulations("?page_size=4")
                );
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !current(generation) {
                        return;
                    }
                    app.set_page_loading(false);
                    if let Ok(envelope) = &wallet {
                        apply_wallet(&app, &envelope.wallet);
                    }
                    {
                        let st = state();
                        let mut guard = st.lock().unwrap();
                        if wallet.is_err() {
                            guard.wallet_balance = 0.0;
                        }
                        if let Ok(items) = &products {
                            guard.products = items.clone();
                        }
                    }
                    app.set_sim_balance(
                        usdt(state().lock().unwrap().wallet_balance).into(),
                    );
                    if let Ok(page_data) = sims {
                        app.set_recent_rows(model(
                            page_data
                                .items
                                .iter()
                                .map(|run| {
                                    row(
                                        &run.id,
                                        &run.reference,
                                        "",
                                        &status_label(&run.status),
                                        &run.network.to_uppercase(),
                                        &simulated(run.simulated_usdt_amount),
                                        &format_date(&run.created_at),
                                        "",
                                        false,
                                        0.0,
                                    )
                                })
                                .collect(),
                        ));
                    }
                    match products {
                        Ok(_) => refresh_product_rows(&app),
                        Err(error) => app.set_page_error(error.message.into()),
                    }
                });
            }
            "subscription" => {
                let (plans, sub) = tokio::join!(api.subscription_plans(), api.subscription());
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !current(generation) {
                        return;
                    }
                    app.set_page_loading(false);
                    match sub {
                        Ok(st) => {
                            app.set_sub_balance(usdt(st.balance).into());
                            match &st.current {
                                Some(c) => {
                                    app.set_sub_current(c.plan_name.clone().into());
                                    app.set_sub_expiry(
                                        format!("Active until {}", format_date(&c.expires_at))
                                            .into(),
                                    );
                                }
                                None => {
                                    app.set_sub_current("Free".into());
                                    app.set_sub_expiry("No active subscription".into());
                                }
                            }
                            app.set_sub_history_rows(model(
                                st.history
                                    .iter()
                                    .map(|h| {
                                        row(
                                            &h.id,
                                            &h.plan_name,
                                            &format!("{} · {}", h.source, usdt(h.credits_paid as f64)),
                                            "",
                                            &h.status.to_uppercase(),
                                            &format_date(&h.started_at),
                                            &format!("until {}", format_date(&h.expires_at)),
                                            "",
                                            h.status == "active",
                                            0.0,
                                        )
                                    })
                                    .collect(),
                            ));
                        }
                        Err(e) => app.set_page_error(e.message.into()),
                    }
                    match plans {
                        Ok(items) => app.set_sub_plan_rows(model(
                            items
                                .items
                                .iter()
                                .map(|pl| {
                                    let price = if pl.price_credits > 0 {
                                        pl.price_credits
                                    } else {
                                        pl.price_amount.parse::<f64>().unwrap_or(0.0) as i64
                                    };
                                    let feats = if pl.features.trim().is_empty() {
                                        pl.description.clone()
                                    } else {
                                        pl.features.replace('\n', " · ")
                                    };
                                    row(
                                        &pl.id,
                                        &pl.name,
                                        &feats,
                                        &format!(
                                            "{} days{}",
                                            pl.duration_days,
                                            if pl.credits_included > 0 {
                                                format!(
                                                    " · +{} included",
                                                    usdt(pl.credits_included as f64)
                                                )
                                            } else {
                                                String::new()
                                            }
                                        ),
                                        if pl.popular { "POPULAR" } else { "" },
                                        &usdt(price as f64),
                                        &format!("≈ {} USDT", pl.price_amount),
                                        "Buy with USDT",
                                        true,
                                        0.0,
                                    )
                                })
                                .collect(),
                        )),
                        Err(e) => app.set_page_error(e.message.into()),
                    }
                });
            }
            "networks" => {
                let (networks, records) = tokio::join!(api.networks(), api.testnet_records());
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !current(generation) {
                        return;
                    }
                    app.set_page_loading(false);
                    match networks {
                        Ok(items) => {
                            state().lock().unwrap().networks = items.items.clone();
                            app.set_network_rows(model(
                                items
                                    .items
                                    .iter()
                                    .map(|n| {
                                        row(
                                            &n.id,
                                            &n.testnet_name,
                                            &format!("Standard: {}", n.standard),
                                            &format!(
                                                "Chain ID: {} · Broadcast: Unavailable",
                                                n.chain_id
                                                    .map(|id| id.to_string())
                                                    .unwrap_or_else(|| "—".into())
                                            ),
                                            &n.id.to_uppercase(),
                                            n.official_test_token_contract
                                                .as_deref()
                                                .unwrap_or("No official USDT testnet contract"),
                                            &n.official_test_token_note,
                                            if n.faucet_url.is_some() { "faucet" } else { "" },
                                            n.enabled,
                                            0.0,
                                        )
                                    })
                                    .collect(),
                            ));
                        }
                        Err(error) => app.set_page_error(error.message.into()),
                    }
                    let rows = records
                        .map(|items| {
                            items
                                .items
                                .into_iter()
                                .map(|r| {
                                    row(
                                        &r.id,
                                        &status_label(&r.status),
                                        "",
                                        "",
                                        &r.network.to_uppercase(),
                                        r.tx_hash.as_deref().unwrap_or("—"),
                                        &format_date(&r.created_at),
                                        "",
                                        false,
                                        0.0,
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    app.set_testnet_rows(model(rows));
                });
            }
            "wallet" => {
                let (filter, page) = {
                    let st = state();
                    let guard = st.lock().unwrap();
                    (guard.ledger_filter.clone(), guard.ledger_page)
                };
                let query = query_string(&[
                    ("page", Some(page.to_string())),
                    ("page_size", Some("15".into())),
                    ("status", Some(filter)),
                ]);
                // Transfers failure (older server without the route)
                // is an empty list, never a page error.
                let (wallet, ledger, requests, transfers) = tokio::join!(
                    api.wallet(),
                    api.ledger(&query),
                    api.credit_requests("?page_size=10"),
                    api.transfers()
                );
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !current(generation) {
                        return;
                    }
                    app.set_page_loading(false);
                    match &wallet {
                        Ok(envelope) => apply_wallet(&app, &envelope.wallet),
                        Err(_) => app.set_wallet_balance("—".into()),
                    }
                    app.set_transfer_rows(model(transfer_rows(
                        &transfers.map(|page| page.items).unwrap_or_default(),
                    )));
                    match ledger {
                        Ok(page_data) => {
                            app.set_wallet_ledger_total(page_data.total.to_string().into());
                            let (text, pages) =
                                summary(page_data.page, page_data.page_size, page_data.total);
                            app.set_ledger_page(page_data.page as i32);
                            app.set_ledger_pages(pages);
                            app.set_ledger_summary(text.into());
                            app.set_ledger_rows(model(
                                page_data
                                    .items
                                    .iter()
                                    .map(|entry| {
                                        row(
                                            &entry.id,
                                            &entry.reason,
                                            "",
                                            &usdt(entry.balance_after),
                                            &ledger_entry_label(&entry.entry_type),
                                            &format!(
                                                "{}{}",
                                                if entry.amount >= 0.0 { "+" } else { "" },
                                                usdt(entry.amount)
                                            ),
                                            &format_date(&entry.created_at),
                                            "",
                                            entry.amount >= 0.0,
                                            0.0,
                                        )
                                    })
                                    .collect(),
                            ));
                        }
                        Err(error) => app.set_page_error(error.message.into()),
                    }
                    let (rows, pending) = requests
                        .map(|page_data| {
                            let pending = page_data
                                .items
                                .iter()
                                .filter(|r| r.status == "pending")
                                .count();
                            (
                                page_data
                                    .items
                                    .into_iter()
                                    .map(|r| {
                                        row(
                                            &r.id,
                                            &format!("Add {}", usdt(r.amount)),
                                            r.review_note
                                                .as_deref()
                                                .filter(|n| !n.is_empty())
                                                .unwrap_or("Awaiting admin verification"),
                                            "",
                                            &status_label(&r.status),
                                            &usdt(r.amount),
                                            &format_date(&r.created_at),
                                            "",
                                            false,
                                            0.0,
                                        )
                                    })
                                    .collect::<Vec<_>>(),
                                pending,
                            )
                        })
                        .unwrap_or_default();
                    app.set_wallet_pending(pending.to_string().into());
                    app.set_request_rows(model(rows));
                });
            }
            "payments" => {
                let page = state().lock().unwrap().invoice_page;
                let invoices_query = format!("?page={page}&page_size=10");
                let (plans, invoices) = tokio::join!(api.plans(), api.invoices(&invoices_query));
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !current(generation) {
                        return;
                    }
                    app.set_page_loading(false);
                    let rows = plans
                        .map(|items| {
                            items
                                .items
                                .into_iter()
                                .filter(|plan| plan.active)
                                .map(|plan| {
                                    row(
                                        &plan.id,
                                        &plan.name,
                                        &plan.description,
                                        "",
                                        &format!("{} days", plan.duration_days),
                                        &format!("{} {}", plan.price_amount, plan.price_currency),
                                        "",
                                        "",
                                        plan.active,
                                        0.0,
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    app.set_plan_rows(model(rows));
                    match invoices {
                        Ok(page_data) => {
                            let (text, pages) =
                                summary(page_data.page, page_data.page_size, page_data.total);
                            app.set_invoice_page(page_data.page as i32);
                            app.set_invoice_pages(pages);
                            app.set_invoice_summary(text.into());
                            app.set_invoice_rows(model(
                                page_data
                                    .items
                                    .iter()
                                    .map(|invoice| {
                                        row(
                                            &invoice.id,
                                            &invoice.reference,
                                            &format!(
                                                "{} · {}",
                                                invoice.plan_name,
                                                invoice.network.to_uppercase()
                                            ),
                                            &format!(
                                                "Verification: {} · Expires {}",
                                                verification_label(&invoice.verification),
                                                format_date(&invoice.expires_at)
                                            ),
                                            &status_label(&invoice.status),
                                            &format!("{} {}", invoice.amount, invoice.currency),
                                            &format_date(&invoice.created_at),
                                            if DEV_TOOLS_ENABLED
                                                && invoice.provider_is_test_double
                                                && invoice.status == "awaiting_payment"
                                            {
                                                dev_strings::SIMULATE_WEBHOOK_LABEL
                                            } else {
                                                ""
                                            },
                                            invoice.provider_is_test_double,
                                            0.0,
                                        )
                                    })
                                    .collect(),
                            ));
                        }
                        Err(error) => app.set_page_error(error.message.into()),
                    }
                });
            }
            "transactions" => {
                let query = {
                    let st = state();
                    let guard = st.lock().unwrap();
                    query_string(&[
                        ("search", Some(guard.tx_search.clone())),
                        ("network", Some(guard.tx_network.clone())),
                        ("status", Some(guard.tx_status.clone())),
                        ("from", Some(guard.tx_from.clone())),
                        ("to", Some(guard.tx_to.clone())),
                        ("sort", Some(guard.tx_sort.clone())),
                        ("dir", Some(guard.tx_dir.clone())),
                        ("page", Some(guard.tx_page.to_string())),
                        ("page_size", Some("15".into())),
                    ])
                };
                let result = api.simulations(&query).await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !current(generation) {
                        return;
                    }
                    app.set_page_loading(false);
                    match result {
                        Ok(page_data) => {
                            {
                                let st = state();
                                let mut guard = st.lock().unwrap();
                                for run in &page_data.items {
                                    guard.simulations.insert(run.id.clone(), run.clone());
                                }
                            }
                            let (text, pages) =
                                summary(page_data.page, page_data.page_size, page_data.total);
                            app.set_tx_page(page_data.page as i32);
                            app.set_tx_pages(pages);
                            app.set_tx_summary(text.into());
                            app.set_tx_rows(model(
                                page_data
                                    .items
                                    .iter()
                                    .map(|run| {
                                        row(
                                            &run.id,
                                            &run.reference,
                                            &run.product_name,
                                            &status_label(&run.status),
                                            &run.network.to_uppercase(),
                                            &format!(
                                                "{} · {} days · {}",
                                                simulated(run.simulated_usdt_amount),
                                                run.duration_days,
                                                usdt(run.demo_credits_spent)
                                            ),
                                            &format_date(&run.created_at),
                                            "",
                                            false,
                                            0.0,
                                        )
                                    })
                                    .collect(),
                            ));
                        }
                        Err(error) => app.set_page_error(error.message.into()),
                    }
                });
            }
            "deposits" => {
                let (ledger, invoices) =
                    tokio::join!(api.ledger("?page_size=50"), api.invoices("?page_size=50"));
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !current(generation) {
                        return;
                    }
                    app.set_page_loading(false);
                    // One merged list, same row shape as USDT history:
                    // title / subtitle / status / network-or-type badge /
                    // value / date. Sorted newest first across both kinds.
                    let mut merged: Vec<(String, RowData)> = Vec::new();
                    if let Ok(page_data) = ledger {
                        for entry in page_data.items.into_iter().filter(|e| e.amount > 0.0) {
                            merged.push((
                                entry.created_at.clone(),
                                row(
                                    &entry.id,
                                    &entry.reason,
                                    "USDT added",
                                    "Completed",
                                    &ledger_entry_label(&entry.entry_type),
                                    &format!("+{}", usdt(entry.amount)),
                                    &format_date(&entry.created_at),
                                    deposit_status_key("completed"),
                                    true,
                                    0.0,
                                ),
                            ));
                        }
                    }
                    if let Ok(page_data) = invoices {
                        for invoice in page_data.items {
                            merged.push((
                                invoice.created_at.clone(),
                                row(
                                    &invoice.id,
                                    &invoice.reference,
                                    &invoice.plan_name,
                                    &status_label(&invoice.status),
                                    &invoice.network.to_uppercase(),
                                    &format!("{} {}", invoice.amount, invoice.currency),
                                    &format_date(&invoice.created_at),
                                    deposit_status_key(&invoice.status),
                                    invoice.provider_is_test_double,
                                    0.0,
                                ),
                            ));
                        }
                    }
                    merged.sort_by(|a, b| b.0.cmp(&a.0));
                    {
                        let st = state();
                        let mut guard = st.lock().unwrap();
                        guard.deposit_rows_all = merged.into_iter().map(|(_, row)| row).collect();
                    }
                    apply_deposit_rows(&app);
                });
            }
            "notifications" => {
                let (search, page) = {
                    let st = state();
                    let guard = st.lock().unwrap();
                    (guard.notif_search.clone(), guard.notif_page)
                };
                let query = query_string(&[
                    ("search", Some(search)),
                    ("page", Some(page.to_string())),
                    ("page_size", Some("15".into())),
                ]);
                let result = api.notifications(&query).await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !current(generation) {
                        return;
                    }
                    app.set_page_loading(false);
                    match result {
                        Ok(page_data) => {
                            app.set_notif_unread_page(
                                page_data.items.iter().filter(|n| !n.read).count() as i32,
                            );
                            let (text, pages) =
                                summary(page_data.page, page_data.page_size, page_data.total);
                            app.set_notif_page(page_data.page as i32);
                            app.set_notif_pages(pages);
                            app.set_notif_summary(text.into());
                            app.set_notif_rows(model(
                                page_data
                                    .items
                                    .iter()
                                    .map(|n| {
                                        row(
                                            &n.id,
                                            &n.title,
                                            &n.body,
                                            "",
                                            &n.kind,
                                            "",
                                            &format_date(&n.created_at),
                                            "",
                                            !n.read,
                                            0.0,
                                        )
                                    })
                                    .collect(),
                            ));
                        }
                        Err(error) => app.set_page_error(error.message.into()),
                    }
                });
            }
            "support" => {
                let announcements = api.announcements().await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !current(generation) {
                        return;
                    }
                    app.set_page_loading(false);
                    let rows = announcements
                        .map(|items| {
                            items
                                .items
                                .into_iter()
                                .map(|a| {
                                    row(
                                        &a.id,
                                        &a.title,
                                        &a.body,
                                        "",
                                        "",
                                        "",
                                        &format_date(&a.created_at),
                                        "",
                                        false,
                                        0.0,
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    app.set_support_rows(model(rows));
                });
            }
            _ => {
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if current(generation) {
                        app.set_page_loading(false);
                    }
                });
            }
        }
    });
}

pub fn refresh(app: &AppWindow) {
    refresh_unread(app);
    load_route(app);
}

fn start_realtime(app: &AppWindow) {
    stop_realtime();
    let api = state().lock().unwrap().api.clone();
    let weak = app.as_weak();
    let sse_api = api.clone();
    let sse_weak = weak.clone();
    let sse = runtime().spawn(async move {
        loop {
            if !sse_api.has_session() {
                break;
            }
            let update_weak = sse_weak.clone();
            let result = sse_api
                .events(move || {
                    let _ = update_weak.upgrade_in_event_loop(|app| {
                        app.set_connected(true);
                        {
                            let st = state();
                            let mut guard = st.lock().unwrap();
                            if guard
                                .last_event_refresh
                                .is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(3))
                            {
                                return;
                            }
                            guard.last_event_refresh = Some(std::time::Instant::now());
                        }
                        let api = state().lock().unwrap().api.clone();
                        let weak = app.as_weak();
                        spawn(async move {
                            if let Ok(config) = api.public_config().await {
                                state().lock().unwrap().config = Some(config);
                                let _ = weak.upgrade_in_event_loop(|app| apply_config(&app));
                            }
                        });
                        refresh(&app);
                    });
                })
                .await;
            if result.is_err() {
                let _ = sse_weak.upgrade_in_event_loop(|app| app.set_connected(false));
            }
            // events() already refreshed once on a 401 before returning;
            // if that refresh was definitively rejected the session is
            // cleared and the expired callback returns the UI to sign-in,
            // so stop reconnecting instead of looping without a token.
            if !sse_api.has_session() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        }
    });
    let msg_api0 = api.clone();
    let msg_weak0 = weak.clone();
    let health = runtime().spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            let ok = api.health().await.is_ok();
            let _ = weak.upgrade_in_event_loop(move |app| app.set_connected(ok));
        }
    });
    let st = state();
    let mut guard = st.lock().unwrap();
    let msg_api = msg_api0.clone();
    let msg_weak = msg_weak0.clone();
    let msg_poll = runtime().spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(15)).await;
            if !msg_api.has_session() {
                break;
            }
            if let Ok(st) = msg_api.messages().await {
                let _ = msg_weak.upgrade_in_event_loop(move |app| {
                    if app.get_msg_open() {
                        apply_messages(&app, st);
                    } else {
                        app.set_msg_unread(st.unread as i32);
                    }
                });
            }
        }
    });
    // Live announcements (v0.1.22): poll every 60s; latest live
    // announcement becomes the top banner, a NEW one also toasts.
    // Server filters active + schedule window; notifications are
    // created server-side on publish.
    let ann_api = msg_api0.clone();
    let ann_weak = msg_weak0.clone();
    let ann_poll = runtime().spawn(async move {
        loop {
            if !ann_api.has_session() {
                break;
            }
            if let Ok(items) = ann_api.announcements().await {
                let _ = ann_weak.upgrade_in_event_loop(move |app| {
                    let latest = items.items.first().cloned();
                    let (is_new, fallback) = {
                        let st = state();
                        let mut guard = st.lock().unwrap();
                        let is_new = match (&guard.seen_announcement_id, &latest) {
                            (Some(prev), Some(a)) => prev != &a.id,
                            _ => false,
                        };
                        guard.seen_announcement_id = latest.as_ref().map(|a| a.id.clone());
                        (is_new, guard.settings_banner.clone())
                    };
                    match &latest {
                        Some(a) => {
                            app.set_banner(format!("{} — {}", a.title, a.body).into());
                            if is_new {
                                toast(&app, "info", &a.title, &a.body);
                            }
                        }
                        None => app.set_banner(fallback.into()),
                    }
                    let rows: Vec<RowData> = items
                        .items
                        .iter()
                        .map(|a| {
                            row(
                                &a.id,
                                &a.title,
                                &a.body,
                                "",
                                "",
                                "",
                                &format_date(&a.created_at),
                                "",
                                false,
                                0.0,
                            )
                        })
                        .collect();
                    app.set_announcement_rows(model(rows));
                });
            }
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        }
    });
    guard.tasks.push(sse.abort_handle());
    guard.tasks.push(health.abort_handle());
    guard.tasks.push(msg_poll.abort_handle());
    guard.tasks.push(ann_poll.abort_handle());
}
fn stop_realtime() {
    let st = state();
    let mut guard = st.lock().unwrap();
    for task in guard.tasks.drain(..) {
        task.abort();
    }
}

/// Adopt a fresh server session: access token in memory only, refresh
/// token in the OS keyring (via the persister registered in `configure`).
fn store_session(app: &AppWindow, auth: &AuthResponse) {
    let api = state().lock().unwrap().api.clone();
    if !api.adopt_auth(auth) && REMEMBER_SESSION.load(std::sync::atomic::Ordering::Relaxed) {
        toast(
            app,
            "warning",
            "Session will not persist",
            "Secure session storage is unavailable, so you will need to sign in again after closing TETHERLAB. No token was written to a plaintext file.",
        );
    }
}

fn finish_sign_in(app: &AppWindow, user: User) {
    state().lock().unwrap().user = Some(user);
    apply_user(app);
    app.set_auth_busy(false);
    app.set_auth_error("".into());
    app.set_auth_notice("".into());
    app.set_auth_password("".into());
    app.set_auth_confirm("".into());
    app.set_auth_reset_token("".into());
    start_realtime(app);
    refresh(app);
}

/// GitHub-release update check. Automatic on startup and manual from
/// Settings / sign-in footer. Result is always visible (checking / up to
/// date / available / failed with retry) — never silent, after the
/// 2026-12-19 flaw where a pre-login user saw no banner at all.
fn check_for_updates(app: &AppWindow, manual: bool) {
    {
        let st = state();
        let mut guard = st.lock().unwrap();
        if guard.update_busy {
            return;
        }
        guard.update_busy = true;
    }
    let _ = manual;
    app.set_update_busy(true);
    app.set_update_status("Checking for updates…".into());
    let weak = app.as_weak();
    spawn(async move {
        let result = update::check_latest().await;
        let _ = weak.upgrade_in_event_loop(move |app| {
            state().lock().unwrap().update_busy = false;
            app.set_update_busy(false);
            match result {
                Ok(Some(info)) => {
                    app.set_update_version(info.version.clone().into());
                    app.set_update_available(true);
                    app.set_update_status(
                        format!("TETHERLAB {} is available.", info.version).into(),
                    );
                    state().lock().unwrap().update_info = Some(info);
                }
                Ok(None) => {
                    app.set_update_available(false);
                    app.set_update_status(
                        format!(
                            "You are on the latest version ({}).",
                            update::CURRENT_VERSION
                        )
                        .into(),
                    );
                }
                Err(error) => {
                    app.set_update_status(
                        format!("Update check failed: {error} Tap Check for updates to retry.")
                            .into(),
                    );
                }
            }
        });
    });
}

fn install_update(app: &AppWindow) {
    let info = {
        let st = state();
        let mut guard = st.lock().unwrap();
        if guard.update_busy {
            return;
        }
        match guard.update_info.clone() {
            Some(info) => {
                guard.update_busy = true;
                info
            }
            None => return,
        }
    };
    app.set_update_busy(true);
    app.set_update_status(format!("Downloading TETHERLAB {}…", info.version).into());
    let weak = app.as_weak();
    let progress_weak = app.as_weak();
    spawn(async move {
        let staged = update::download_and_verify(&info, move |done, total| {
            let pct = done.saturating_mul(100).checked_div(total).unwrap_or(0);
            let _ = progress_weak.upgrade_in_event_loop(move |app| {
                app.set_update_status(format!("Downloading update… {pct}%").into());
            });
        })
        .await;
        let result = staged.and_then(|path| {
            let installed = update::install_staged(&path);
            if installed.is_err() {
                let _ = std::fs::remove_file(&path);
            }
            installed
        });
        let _ = weak.upgrade_in_event_loop(move |app| {
            state().lock().unwrap().update_busy = false;
            app.set_update_busy(false);
            match result {
                Ok(_) => {
                    app.set_update_ready(true);
                    app.set_update_status("Update installed. Restart TETHERLAB to finish.".into());
                    toast(&app, "success", "Update installed", "Restart to finish.");
                }
                Err(error) => {
                    app.set_update_status(error.clone().into());
                    toast(&app, "error", "Update failed", &error);
                }
            }
        });
    });
}

pub fn boot(app: &AppWindow) {
    // Dev-only screenshot fixture: keep the populated catalogue on
    // screen instead of booting into session restore.
    #[cfg(any(debug_assertions, feature = "dev-tools"))]
    if std::env::var_os("TETHERLAB_EVIDENCE_FIXTURE").is_some() {
        return;
    }
    update::cleanup_old();
    {
        let weak = app.as_weak();
        spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            let _ = weak.upgrade_in_event_loop(|app| check_for_updates(&app, false));
        });
    }
    boot_config(app);
}

/// Fetch public config (retrying transient transport failures with
/// backoff — one free-host hiccup must not strand the login page),
/// then restore the stored session. Also the login banner's Reload.
fn boot_config(app: &AppWindow) {
    app.set_booting(true);
    let api = state().lock().unwrap().api.clone();
    let weak = app.as_weak();
    spawn(async move {
        let mut config_result = api.public_config().await;
        for delay_secs in [1u64, 2, 4] {
            if config_result.is_ok() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(delay_secs)).await;
            config_result = api.public_config().await;
        }
        match config_result {
            Ok(config) => {
                state().lock().unwrap().config = Some(config);
                // Phase 6C: the keyring entry now holds the rotating
                // server refresh token. A pre-6C access token stored
                // there is presented to /auth/refresh once, rejected,
                // cleared, and the user signs in again (see session.rs).
                // The legacy Firebase refresh entry is cleared on load
                // and never rewritten.
                let stored_refresh = if load_remember_pref() == RememberPref::Off {
                    // Remember-me off: never restore (and drop any
                    // session persisted before it was switched off).
                    clear_session_entries(&KeyringStore);
                    None
                } else {
                    let st = state();
                    let guard = st.lock().unwrap();
                    load_refresh_token(&guard.store).ok().flatten()
                };
                let mut user = None;
                if let Some(refresh_token) = stored_refresh {
                    api.set_refresh_token(Some(refresh_token));
                    match api.refresh_session().await {
                        Ok(refreshed_user) => {
                            user = match refreshed_user {
                                Some(user) => Some(user),
                                None => api.me().await.ok().map(|envelope| envelope.user),
                            };
                            // If /auth/me still failed, the rotated
                            // refresh token stays stored for the next
                            // launch; sign-in remains available and
                            // adopting a new session overwrites it.
                        }
                        Err(_) => {
                            // Definitive rejection: the API client has
                            // already cleared memory + keyring and fired
                            // the session-expired callback (sign-in
                            // notice). Network/5xx failure: the stored
                            // refresh token is kept for the next launch.
                        }
                    }
                }
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_connected(true);
                    app.set_config_error("".into());
                    apply_config(&app);
                    if let Some(user) = user {
                        finish_sign_in(&app, user);
                    }
                    app.set_booting(false);
                });
            }
            Err(error) => {
                // Network message already ends with the reload hint;
                // strip it here because the banner appends the hint.
                let message = if error.message.is_empty() {
                    "Cannot reach the TETHERLAB API".to_owned()
                } else {
                    error
                        .message
                        .replace(". Check your internet connection, then reload.", ".")
                };
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_connected(false);
                    app.set_config_error(message.into());
                    app.set_booting(false);
                });
            }
        }
    });
}

/// Return the UI to sign-in and clear keyring entries. Does not touch the
/// API client's in-memory session: explicit logout still needs the refresh
/// token for the server call, and the expired/password-change paths have
/// already cleared it in the client.
fn end_local_session(app: &AppWindow, notice: Option<&str>) {
    stop_realtime();
    {
        let st = state();
        let mut guard = st.lock().unwrap();
        clear_session_entries(&guard.store);
        guard.user = None;
        guard.generation += 1;
        guard.simulations.clear();
        guard.route = "overview".into();
        guard.loaded_routes.clear();
    }
    apply_user(app);
    apply_remember_pref(app);
    app.set_route("overview".into());
    app.set_auth_view("login".into());
    app.set_auth_error("".into());
    app.set_auth_notice(notice.unwrap_or_default().into());
    app.set_auth_password("".into());
    app.set_auth_confirm("".into());
    app.set_auth_reset_token("".into());
    app.set_settings_current("".into());
    app.set_settings_new("".into());
    app.set_drawer_open(false);
    app.set_confirm_open(false);
    app.set_credit_open(false);
    app.set_send_open(false);
    app.set_palette_open(false);
    app.set_mobile_open(false);
}

/// Server logout (revoke by refresh token, or every session for
/// logout-all) plus immediate local clear. The server call runs in the
/// background; its completion cannot clear a newer sign-in (generation
/// guard in the API client).
fn server_logout(app: &AppWindow, all_sessions: bool) {
    let api = state().lock().unwrap().api.clone();
    spawn(async move {
        let _ = if all_sessions {
            api.logout_all().await
        } else {
            api.logout().await
        };
    });
    end_local_session(
        app,
        all_sessions.then_some("Signed out everywhere. Sign in again."),
    );
}

fn logout(app: &AppWindow) {
    server_logout(app, false);
}

fn logout_all(app: &AppWindow) {
    server_logout(app, true);
}

/// Fired by the API client when the server definitively rejects the
/// refresh token (expired, revoked, reuse, or pre-6C stored token).
fn session_expired(app: &AppWindow) {
    end_local_session(app, Some("Your session expired. Sign in again."));
}

enum AuthOutcome {
    SignedIn(Box<AuthResponse>),
    Notice {
        message: String,
        view: Option<&'static str>,
    },
}

/// Development-only evidence login: performs a REAL sign-in against the
/// configured API with operator-supplied credentials (env), so headless
/// screenshots show genuine account data (or genuine empty states).
/// Compiled out of release builds unless `dev-tools` is enabled.
#[cfg(any(debug_assertions, feature = "dev-tools"))]
pub fn evidence_login(app: &AppWindow, email: &str, password: &str) {
    app.set_booting(false);
    app.set_connected(true);
    app.set_signed_in(false);
    app.set_auth_view("login".into());
    app.set_auth_email(email.into());
    app.set_auth_password(password.into());
    auth_submit(app);
}

/// Windows browser-open command. MUST NOT go through cmd.exe:
/// `cmd /C start "" <url>` splits the authorize URL at the first
/// unquoted `&`, so the browser only received `?provider=google`
/// (no flow_type/redirect_to/code_challenge) and Supabase ran the
/// implicit flow to the Site URL landing page — the v0.1.38/39
/// "Google login takes me to the website" bug. rundll32 receives
/// the URL as one argument, `&` intact, no shell involved.
fn windows_browser_command(url: &str) -> (&'static str, Vec<String>) {
    (
        "rundll32",
        vec!["url.dll,FileProtocolHandler".to_string(), url.to_string()],
    )
}

fn open_system_browser(url: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        let (program, args) = windows_browser_command(url);
        std::process::Command::new(program).args(args).spawn().is_ok()
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(url).spawn().is_ok()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .is_ok()
    }
}


/// Manual copy-link fallback wait: user may need to paste the link in
/// another browser and sign in there, so allow 10 minutes.
pub const GOOGLE_LOGIN_TIMEOUT_SECS: u64 = 600;
const GOOGLE_CANCELLED: &str = "__google_cancelled__";

/// Pure state for one Google sign-in attempt (unit-tested). Holds the
/// single-use PKCE authorize URL in memory only — never logged, never
/// persisted; cleared on finish/cancel.
#[derive(Default)]
pub struct GoogleLoginFlow {
    authorize_url: Option<String>,
    pub popup_open: bool,
    pub copied: bool,
    pub waiting: bool,
}

impl GoogleLoginFlow {
    /// Start an attempt. Browser-open failure (or manual choice, which
    /// passes `browser_opened=false`) opens the copy-link popup while
    /// the loopback listener keeps waiting.
    pub fn start(&mut self, url: String, browser_opened: bool) {
        self.authorize_url = Some(url);
        self.popup_open = !browser_opened;
        self.copied = false;
        self.waiting = true;
    }
    pub fn show_popup(&mut self) {
        if self.waiting {
            self.popup_open = true;
        }
    }
    pub fn hide_popup(&mut self) {
        self.popup_open = false;
    }
    /// Copy via injected clipboard fn (arboard in prod). Sets the
    /// copied flag only on success.
    pub fn copy_link(&mut self, mut set_clipboard: impl FnMut(&str) -> bool) -> bool {
        let ok = self
            .authorize_url
            .as_deref()
            .map(&mut set_clipboard)
            .unwrap_or(false);
        if ok {
            self.copied = true;
        }
        ok
    }
    pub fn finish(&mut self) {
        self.authorize_url = None;
        self.popup_open = false;
        self.copied = false;
        self.waiting = false;
    }
}

/// Google-only sign-in (desktop): PKCE authorize in the system browser,
/// Supabase redirects to http://localhost:8765/auth-callback, a
/// temporary loopback listener (5-minute timeout) receives the code,
/// then the shared client exchanges it for a TETHERLAB session.
/// No embedded browser/WebView; password is never involved or stored.
fn google_login(app: &AppWindow, manual: bool) {
    if app.get_auth_busy() {
        if manual {
            // Already waiting (browser may have opened the wrong
            // browser): just surface the copy-link popup.
            state().lock().unwrap().google_flow.show_popup();
            app.set_auth_copy_popup(true);
        }
        return;
    }
    app.set_auth_error("".into());
    app.set_auth_notice("".into());
    let listener = match std::net::TcpListener::bind("127.0.0.1:8765")
        .and_then(|listener| listener.set_nonblocking(true).map(|()| listener))
    {
        Ok(listener) => listener,
        Err(_) => {
            app.set_auth_error(
                "Google sign-in needs local port 8765, but another app is using it. Close that app and try again."
                    .into(),
            );
            return;
        }
    };
    let pkce = new_pkce();
    let url = google_authorize_url("http://localhost:8765/auth-callback", &pkce.challenge);
    // Manual: skip browser open entirely. Auto: try rundll32; failure
    // falls back to the copy-link popup instead of dead-ending.
    let browser_opened = !manual && open_system_browser(&url);
    let cancel = {
        let st = state();
        let mut guard = st.lock().unwrap();
        guard
            .google_cancel
            .store(false, std::sync::atomic::Ordering::SeqCst);
        guard.google_flow.start(url, browser_opened);
        guard.google_cancel.clone()
    };
    app.set_auth_busy(true);
    app.set_auth_link_copied(false);
    app.set_auth_copy_popup(!browser_opened);
    app.set_auth_notice(
        if browser_opened {
            "Complete Google sign-in in your browser…"
        } else {
            "Copy the login link, paste it in any browser, and sign in with Google."
        }
        .into(),
    );
    let api = state().lock().unwrap().api.clone();
    let weak = app.as_weak();
    spawn(async move {
        let result: Result<AuthResponse, String> = async {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let listener = tokio::net::TcpListener::from_std(listener)
                .map_err(|_| "Google sign-in could not start. Try again.".to_string())?;
            let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(GOOGLE_LOGIN_TIMEOUT_SECS);
            let callback = loop {
                // Poll accept in slices so Cancel stops the listener
                // cleanly (port freed) instead of waiting out 10 min.
                let accepted = loop {
                    if cancel.load(std::sync::atomic::Ordering::SeqCst) {
                        return Err(GOOGLE_CANCELLED.to_string());
                    }
                    if tokio::time::Instant::now() >= deadline {
                        return Err(
                            "Google sign-in timed out. Tap Continue with Google to try again."
                                .to_string(),
                        );
                    }
                    match tokio::time::timeout(
                        std::time::Duration::from_millis(500),
                        listener.accept(),
                    )
                    .await
                    {
                        Ok(result) => break result,
                        Err(_) => continue,
                    }
                };
                let (mut socket, _) = accepted
                    .map_err(|_| "Google sign-in could not be completed. Try again.".to_string())?;
                let mut buf = vec![0u8; 8192];
                let read = tokio::time::timeout(
                    std::time::Duration::from_secs(10),
                    socket.read(&mut buf),
                )
                .await
                .ok()
                .and_then(|r| r.ok())
                .unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..read]).into_owned();
                let target = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("")
                    .to_string();
                // Implicit-flow fallback: fragment tokens never reach
                // the server, so a bare /auth-callback serves a tiny
                // page that forwards location.hash back by POST.
                // SECURITY: never log target/body — they can carry tokens.
                if target == "/auth-callback" && request.starts_with("GET ") {
                    let page = "<!doctype html><html><head><meta charset=\"utf-8\"><title>TETHERLAB</title></head><body style=\"font-family:system-ui;background:#090d16;color:#f8fafc;display:grid;place-items:center;height:100vh;margin:0\"><main style=\"text-align:center\"><h1>Completing sign-in…</h1><p>You can close this tab and return to the TETHERLAB app.</p></main><script>if(location.hash.length>1){fetch('/auth-callback',{method:'POST',body:location.hash.slice(1)});history.replaceState(null,'','/auth-callback');}</script></body></html>";
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        page.len(),
                        page
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                    let _ = socket.shutdown().await;
                    continue;
                }
                if !target.starts_with("/auth-callback") {
                    let _ = socket
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    continue;
                }
                let parsed = if request.starts_with("POST ") {
                    let body = request.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
                    parse_auth_callback(body)
                } else {
                    parse_auth_callback(&target)
                };
                let (title, body) = if parsed.is_ok() {
                    (
                        "Signed in to TETHERLAB",
                        "You can close this tab and return to the TETHERLAB app.",
                    )
                } else {
                    (
                        "Google sign-in did not complete",
                        "Return to the TETHERLAB app and try again.",
                    )
                };
                let page = format!(
                    "<!doctype html><html><head><meta charset=\"utf-8\"><title>{title}</title></head>\
                     <body style=\"font-family:system-ui;background:#090d16;color:#f8fafc;display:grid;place-items:center;height:100vh;margin:0\">\
                     <main style=\"text-align:center\"><h1>{title}</h1><p>{body}</p></main></body></html>"
                );
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    page.len(),
                    page
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
                break parsed?;
            };
            api.google_exchange(&callback, &pkce.verifier)
                .await
                .map_err(|e| e.message)
        }
        .await;
        let _ = weak.upgrade_in_event_loop(move |app| {
            state().lock().unwrap().google_flow.finish();
            app.set_auth_busy(false);
            app.set_auth_copy_popup(false);
            app.set_auth_link_copied(false);
            app.set_auth_notice("".into());
            match result {
                Ok(auth) => {
                    let user = auth.user.clone();
                    // Google-only login: session persists so reopening
                    // the software restores the account.
                    app.set_auth_remember(true);
                    apply_remember_choice(&app, &user.email);
                    store_session(&app, &auth);
                    finish_sign_in(&app, user);
                    toast(&app, "success", "Signed in", "Welcome to TETHERLAB.");
                }
                Err(message) if message == GOOGLE_CANCELLED => {
                    app.set_auth_notice("Google sign-in cancelled.".into())
                }
                Err(message) => app.set_auth_error(message.into()),
            }
        });
    });
}

fn auth_submit(app: &AppWindow) {
    let view = app.get_auth_view().to_string();
    let name = app.get_auth_name().to_string();
    let email = app.get_auth_email().to_string();
    let password = app.get_auth_password().to_string();
    let confirm = app.get_auth_confirm().to_string();
    let reset_token = app.get_auth_reset_token().to_string();
    let terms = app.get_auth_terms();
    app.set_auth_error("".into());
    app.set_auth_notice("".into());
    app.set_auth_email_error("".into());
    app.set_auth_password_error("".into());
    app.set_auth_name_error("".into());
    app.set_auth_confirm_error("".into());
    if view == "reset" {
        // Reset-token completion (local auth only; Firebase reset stays
        // in the Firebase email flow and this view is not offered there).
        if reset_token.trim().is_empty() {
            app.set_auth_error("Enter the reset token from your email.".into());
            return;
        }
        let issues = password_issues(&password);
        if !issues.is_empty() {
            app.set_auth_password_error(format!("Password needs {}.", issues.join(", ")).into());
            return;
        }
        if password != confirm {
            app.set_auth_confirm_error("Passwords do not match.".into());
            return;
        }
    } else if let Err(message) = validate_auth(&view, &name, &email, &password, &confirm, terms) {
        // Inline field errors (ui-ux-pro-max: error near field).
        if message.contains("email") {
            app.set_auth_email_error(message.into());
        } else if message.contains("full name") {
            app.set_auth_name_error(message.into());
        } else if message.contains("do not match") {
            app.set_auth_confirm_error(message.into());
        } else if message.starts_with("Password needs") {
            app.set_auth_password_error(message.into());
        } else {
            app.set_auth_error(message.into());
        }
        return;
    }
    app.set_auth_busy(true);
    let api = state().lock().unwrap().api.clone();
    let firebase = state().lock().unwrap().firebase();
    let weak = app.as_weak();
    spawn(async move {
        let email_trimmed = email.trim().to_owned();
        let result: Result<AuthOutcome, String> = async {
            if view == "forgot" {
                if let Some(firebase) = &firebase {
                    // Generic notice either way: do not reveal whether
                    // the account exists. Only a transport failure is
                    // surfaced as an error.
                    match api
                        .firebase_auth(
                            &firebase.api_key,
                            "sendOobCode",
                            serde_json::json!({
                                "requestType": "PASSWORD_RESET", "email": email_trimmed
                            }),
                        )
                        .await
                    {
                        Ok(_) => {}
                        Err(error) if error.status == 0 => return Err(error.message),
                        Err(_) => {}
                    }
                    return Ok(AuthOutcome::Notice {
                        message: "If an account exists for this email, Firebase will send password-reset instructions.".into(),
                        view: None,
                    });
                }
                // Server response is generic (no account enumeration);
                // move to reset-token entry either way.
                let envelope = api
                    .forgot_password(&email_trimmed)
                    .await
                    .map_err(|e| e.message)?;
                return Ok(AuthOutcome::Notice {
                    message: envelope.message,
                    view: Some("reset"),
                });
            }
            if view == "reset" {
                let envelope = api
                    .reset_password(reset_token.trim(), &password)
                    .await
                    .map_err(|e| e.message)?;
                return Ok(AuthOutcome::Notice {
                    message: if envelope.message.is_empty() {
                        "Password reset. Sign in with your new password.".into()
                    } else {
                        envelope.message
                    },
                    view: Some("login"),
                });
            }
            if let Some(firebase) = &firebase {
                let endpoint = if view == "register" {
                    "signUp"
                } else {
                    "signInWithPassword"
                };
                let value = api
                    .firebase_auth(
                        &firebase.api_key,
                        endpoint,
                        serde_json::json!({
                            "email": email_trimmed, "password": password,
                            "returnSecureToken": true
                        }),
                    )
                    .await
                    .map_err(|e| e.message)?;
                let id_token = value
                    .get("idToken")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "Firebase authentication failed".to_owned())?
                    .to_owned();
                // The Firebase refreshToken in this response is
                // deliberately dropped, never stored: the ID token is
                // exchanged once for a server session, and only the
                // server refresh token is persisted.
                if view == "register" {
                    let _ = api
                        .firebase_auth(
                            &firebase.api_key,
                            "sendOobCode",
                            serde_json::json!({
                                "requestType": "VERIFY_EMAIL", "idToken": id_token
                            }),
                        )
                        .await;
                }
                let auth = api.session_sync(&id_token).await.map_err(|e| e.message)?;
                return Ok(AuthOutcome::SignedIn(Box::new(auth)));
            }
            let auth = if view == "register" {
                api.register(name.trim(), &email_trimmed, &password).await
            } else {
                api.login(&email_trimmed, &password).await
            }
            .map_err(|e| e.message)?;
            Ok(AuthOutcome::SignedIn(Box::new(auth)))
        }
        .await;
        let firebase_mode = firebase.is_some();
        let _ = weak.upgrade_in_event_loop(move |app| {
            app.set_auth_busy(false);
            match result {
                Ok(AuthOutcome::SignedIn(auth)) => {
                    let user = auth.user.clone();
                    apply_remember_choice(&app, &user.email);
                    store_session(&app, &auth);
                    finish_sign_in(&app, user);
                    if view == "register" {
                        toast(
                            &app,
                            "success",
                            "Account created",
                            if firebase_mode {
                                "Check your inbox to verify your email."
                            } else {
                                "Your account starts empty — Add USDT from the Wallet page."
                            },
                        );
                    } else {
                        toast(&app, "success", "Signed in", "Welcome back to TETHERLAB.");
                    }
                }
                Ok(AuthOutcome::Notice { message, view }) => {
                    app.set_auth_notice(message.into());
                    app.set_auth_password("".into());
                    app.set_auth_confirm("".into());
                    if let Some(view) = view {
                        if view == "login" {
                            app.set_auth_reset_token("".into());
                        }
                        app.set_auth_view(view.into());
                    }
                }
                Err(message) => {
                    app.set_auth_error(message.into());
                }
            }
        });
    });
}

fn open_simulation(app: &AppWindow, id: &str) {
    let run = state().lock().unwrap().simulations.get(id).cloned();
    if let Some(run) = run {
        state().lock().unwrap().drawer_reference = run.reference.clone();
        app.set_drawer_title("Detail".into());
        app.set_drawer_subtitle(run.reference.clone().into());
        app.set_drawer_badge(
            format!(
                "{} · {}",
                run.network.to_uppercase(),
                status_label(&run.status)
            )
            .into(),
        );
        app.set_drawer_details(format!(
            "Package: {}\nAmount: {}\nDuration: {} days\nPrice: {}\nReference (not a tx hash): {}\nCreated: {}",
            run.product_name,
            simulated(run.simulated_usdt_amount),
            run.duration_days,
            usdt(run.demo_credits_spent),
            run.reference,
            format_date(&run.created_at)
        ).into());
        app.set_drawer_steps(model(
            run.steps
                .iter()
                .map(|step| {
                    row(
                        "",
                        &step.label,
                        &step.detail,
                        "",
                        "",
                        "",
                        "",
                        "",
                        false,
                        0.0,
                    )
                })
                .collect(),
        ));
        app.set_drawer_open(true);
    }
}

fn navigate(app: &AppWindow, route: &str) {
    if state().lock().unwrap().user.is_none() {
        return;
    }
    // "networks" stays reachable internally (testnet config button)
    // but is not a panel/palette option (v0.1.20).
    let route = if route == "networks" || ROUTES.iter().any(|(id, _, _)| *id == route) {
        route
    } else {
        "notfound"
    };
    state().lock().unwrap().route = route.to_owned();
    load_route(app);
}

fn handle_action(app: &AppWindow, action: &str, value: &str) {
    match action {
        "theme-toggle" => {
            let theme = app.global::<Theme>();
            let dark = !theme.get_dark();
            theme.set_forced_scheme(-1);
            theme.set_user_dark(dark);
            save_theme_dark(dark);
        }
        "navigate" => navigate(app, value),
        "retry" => load_route(app),
        "logout" => logout(app),
        "logout-all" => logout_all(app),
        "auth-google" => google_login(app, false),
        "auth-google-manual" => google_login(app, true),
        "auth-copy-link" => {
            // arboard already in tree (wallet copy). URL never logged.
            let ok = state().lock().unwrap().google_flow.copy_link(|url| {
                arboard::Clipboard::new()
                    .and_then(|mut c| c.set_text(url.to_string()))
                    .is_ok()
            });
            if ok {
                app.set_auth_link_copied(true);
            } else {
                app.set_auth_error(
                    "Could not copy the link. Try Copy again.".into(),
                );
            }
        }
        "auth-copy-close" => {
            state().lock().unwrap().google_flow.hide_popup();
            app.set_auth_copy_popup(false);
        }
        "auth-google-cancel" => {
            let st = state();
            let guard = st.lock().unwrap();
            guard
                .google_cancel
                .store(true, std::sync::atomic::Ordering::SeqCst);
            drop(guard);
            app.set_auth_copy_popup(false);
            app.set_auth_notice("Cancelling Google sign-in…".into());
        }
        "auth-submit" => auth_submit(app),
        "palette" => {
            if app.get_palette_open() {
                palette_close(app);
            } else if state().lock().unwrap().user.is_some() {
                apply_palette(app);
                app.set_palette_open(true);
            }
        }
        "palette-closed" => {
            // Slint already closed the overlay (Escape/backdrop/Ctrl+K);
            // just drop the filter state so reopening starts clean.
            let st = state();
            let mut guard = st.lock().unwrap();
            guard.palette_query.clear();
            guard.palette_selected = -1;
            guard.palette_selected_id = None;
        }
        "palette-move" => {
            let delta: i32 = value.parse().unwrap_or(0);
            let (current, len) = {
                let st = state();
                let guard = st.lock().unwrap();
                (
                    guard.palette_selected,
                    palette_filtered_ids(&guard.palette_query).len(),
                )
            };
            palette_set_selected(
                app,
                interaction::palette_move_selection(current, len, delta),
            );
        }
        "palette-home" | "palette-end" => {
            let len = palette_filtered_ids(&state().lock().unwrap().palette_query).len();
            palette_set_selected(
                app,
                interaction::palette_edge_selection(len, action == "palette-end"),
            );
        }
        "palette-hover" => {
            if let Ok(index) = value.parse::<i32>() {
                palette_set_selected(app, index);
            }
        }
        // Enter: activate the selected row; empty filter is a no-op that
        // keeps the palette open with its accessible empty state.
        "palette-activate" | "palette-first" => {
            let route = {
                let st = state();
                let guard = st.lock().unwrap();
                let filtered = palette_filtered_ids(&guard.palette_query);
                if guard.palette_selected >= 0 {
                    filtered
                        .get(guard.palette_selected as usize)
                        .map(|id| (*id).to_owned())
                } else {
                    None
                }
            };
            if let Some(route) = route {
                palette_close(app);
                navigate(app, &route);
            }
        }
        "palette-select" => {
            if ROUTES.iter().any(|(id, _, _)| *id == value) {
                palette_close(app);
                navigate(app, value);
            }
        }
        "simulation" => open_simulation(app, value),
        "copy-reference" => {
            let reference = state().lock().unwrap().drawer_reference.clone();
            match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(reference))
            {
                Ok(()) => toast(
                    app,
                    "success",
                    "Reference copied",
                    "Internal reference copied to the clipboard.",
                ),
                Err(error) => toast(app, "error", "Clipboard unavailable", &error.to_string()),
            }
        }
        "external" => {
            // Preserve Tauri restriction: no opener permission was approved.
            toast(app, "warning", "External links are blocked",
                "External links are blocked in this build until an opener permission is separately approved.");
            std::thread::spawn(|| {
                rfd::MessageDialog::new()
                    .set_title("External links are blocked")
                    .set_description("External links are blocked in this build until an opener permission is separately approved.")
                    .set_level(rfd::MessageLevel::Warning)
                    .show();
            });
        }
        "sub-buy" => {
            let plan_id = value.to_owned();
            app.set_sub_busy(true);
            let api = state().lock().unwrap().api.clone();
            let weak = app.as_weak();
            spawn(async move {
                let result = api
                    .purchase_subscription(&plan_id, &new_idempotency_key())
                    .await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_sub_busy(false);
                    match result {
                        Ok(_) => {
                            toast(
                                &app,
                                "success",
                                "Subscription active",
                                "Plan purchased with your USDT balance.",
                            );
                            load_route(&app);
                        }
                        Err(e) => toast(&app, "error", "Purchase failed", &e.message),
                    }
                });
            });
        }
        "msg-toggle" => {
            let open = !app.get_msg_open();
            app.set_msg_open(open);
            if open {
                load_messages(app, true);
            }
        }
        "msg-send" => {
            let body = app.get_msg_input().trim().to_owned();
            if body.is_empty() {
                return;
            }
            app.set_msg_busy(true);
            let api = state().lock().unwrap().api.clone();
            let weak = app.as_weak();
            spawn(async move {
                let result = api.send_message(&body).await;
                let messages = if result.is_ok() {
                    api.messages().await.ok()
                } else {
                    None
                };
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_msg_busy(false);
                    match result {
                        Ok(_) => {
                            app.set_msg_input("".into());
                            if let Some(st) = messages {
                                apply_messages(&app, st);
                            }
                        }
                        Err(e) => app.set_msg_error(e.message.into()),
                    }
                });
            });
        }
        "product-duration-all" => {
            // One global duration for every package (v0.1.44 mini cards).
            let days: i64 = value.parse().unwrap_or(90);
            if days == 90 || days == 180 {
                state().lock().unwrap().selected_duration = days;
                app.set_selected_duration(days as i32);
                refresh_product_rows(app);
            }
        }
        "product-network" => {
            state().lock().unwrap().sim_network = value.to_uppercase();
            app.set_selected_network(value.to_uppercase().into());
            refresh_product_rows(app);
        }
        "product" => {
            let product = state()
                .lock()
                .unwrap()
                .products
                .iter()
                .find(|p| p.id == value)
                .cloned();
            if let Some(product) = product {
                let balance = state().lock().unwrap().wallet_balance;
                let duration = state().lock().unwrap().selected_duration;
                let price = product.price_for(duration);
                if balance < price {
                    navigate(app, "wallet");
                    if app.get_credit_requests_enabled() {
                        app.set_credit_open(true);
                    }
                    return;
                }
                {
                    let st = state();
                    let mut guard = st.lock().unwrap();
                    guard.selected_product = Some(product.clone());
                    guard.selected_duration = duration;
                    guard.sim_key = None;
                }
                app.set_confirm_title(format!("Buy {}", product.name).into());
                app.set_confirm_body(
                    format!(
                        "{} · {}\nAmount: {}\nDuration: {} days\nPrice: {}\nBuying balance: {}\nBalance after: {}\n\nPaid from your in-app buying balance only. The package is added to your {} F USDT holding. Your order stays Pending until the admin completes it. No external wallet is needed.",
                        "LOCAL · fictional",
                        product.network.to_uppercase(),
                        simulated(product.simulated_usdt_amount),
                        duration,
                        usdt(price),
                        usdt(balance),
                        usdt(balance - price),
                        product.network.to_uppercase()
                    )
                    .into(),
                );
                app.set_confirm_open(true);
            }
        }
        "confirm-run" => {
            let (product, key, duration) = {
                let st = state();
                let mut guard = st.lock().unwrap();
                let key = guard
                    .sim_key
                    .get_or_insert_with(new_idempotency_key)
                    .clone();
                (guard.selected_product.clone(), key, guard.selected_duration)
            };
            let Some(product) = product else { return };
            app.set_confirm_busy(true);
            let api = state().lock().unwrap().api.clone();
            let weak = app.as_weak();
            spawn(async move {
                let result = api.run_simulation(&product.id, &key, duration).await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_confirm_busy(false);
                    match result {
                        Ok(envelope) => {
                            {
                                let st = state();
                                let mut guard = st.lock().unwrap();
                                guard.sim_key = None;
                                guard.wallet_balance = envelope.wallet.demo_credit_balance;
                                guard.holdings = envelope.wallet.network_holdings.clone();
                                guard
                                    .simulations
                                    .insert(envelope.run.id.clone(), envelope.run.clone());
                            }
                            app.set_confirm_open(false);
                            toast(
                                &app,
                                "success",
                                "Order pending",
                                &format!(
                                    "{} · {} · {} days is Pending in your history. New balance: {}.",
                                    envelope.run.reference,
                                    simulated(envelope.run.simulated_usdt_amount),
                                    envelope.run.duration_days,
                                    usdt(envelope.wallet.demo_credit_balance)
                                ),
                            );
                            handle_action(&app, "navigate", "transactions");
                        }
                        Err(error) => toast(&app, "error", "Failed", &error.message),
                    }
                });
            });
        }
        "send-open" => open_send(app),
        "send-close" => {
            if !app.get_send_busy() {
                app.set_send_open(false);
            }
        }
        "send-source" => {
            if value == "holding" || value == "balance" {
                app.set_send_source(value.into());
                if value == "holding" && send_available(app) <= 0.0 {
                    let holdings = state().lock().unwrap().holdings.clone();
                    if let Some(first) = sorted_holdings(&holdings).first() {
                        app.set_send_network(first.network.to_uppercase().into());
                    }
                }
                app.set_send_error("".into());
                refresh_send_available(app);
            }
        }
        "send-network" => {
            app.set_send_network(value.to_uppercase().into());
            app.set_send_error("".into());
            refresh_send_available(app);
        }
        "send-email-edited" => {
            let verified = state().lock().unwrap().send_verified_email.clone();
            if app.get_send_email().trim().to_lowercase() != verified {
                app.set_send_receiver_name("".into());
            }
        }
        "send-lookup" => lookup_send_receiver(app),
        "send-review" => review_send(app),
        "send-back" => {
            if !app.get_send_busy() {
                app.set_send_error("".into());
                app.set_send_step(0);
            }
        }
        "send-submit" => submit_send(app),
        "add-usdt" => {
            if app.get_credit_requests_enabled() {
                app.set_credit_open(true);
            } else {
                navigate(app, "wallet");
                toast(
                    app,
                    "warning",
                    "Add USDT unavailable",
                    "Add USDT requests are currently disabled by the administrator.",
                );
            }
        }
        "credit-copy-wallet" => {
            let address = app.get_credit_wallet_address().to_string();
            match arboard::Clipboard::new().and_then(|mut c| c.set_text(address)) {
                Ok(()) => {
                    app.set_credit_copied(true);
                    toast(
                        app,
                        "success",
                        "Copied",
                        "Wallet address copied. Paste it in your wallet app.",
                    )
                }
                Err(_) => toast(
                    app,
                    "error",
                    "Copy failed",
                    "Select the address and copy it manually.",
                ),
            }
        }
        "credit-pick-screenshot" => {
            let weak = app.as_weak();
            std::thread::spawn(move || {
                let picked = rfd::FileDialog::new()
                    .add_filter("Payment screenshot", &["png", "jpg", "jpeg", "webp"])
                    .set_title("Choose payment screenshot")
                    .pick_file();
                if let Some(path) = picked {
                    let _ = weak.upgrade_in_event_loop(move |app| {
                        let name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        if let Ok(image) = slint::Image::load_from_path(&path) {
                            app.set_credit_screenshot_image(image);
                        }
                        app.set_credit_screenshot_name(name.into());
                        state().lock().unwrap().credit_screenshot = Some(path);
                    });
                }
            });
        }
        "credit-clear-screenshot" => {
            app.set_credit_screenshot_name("".into());
            app.set_credit_screenshot_image(slint::Image::default());
            state().lock().unwrap().credit_screenshot = None;
        }
        "credit-submit" => {
            let amount_text = app.get_credit_amount().to_string();
            let reason = app.get_credit_reason().to_string();
            let tx_hash = app.get_credit_tx_hash().to_string().trim().to_owned();
            if app.get_credit_wallet_address().trim().is_empty() {
                toast(
                    app,
                    "error",
                    "Payment wallet not set",
                    "Payment wallet not set yet. Please contact support.",
                );
                return;
            }
            if tx_hash.len() < 32 || !tx_hash.chars().all(|c| c.is_ascii_alphanumeric()) {
                toast(
                    app,
                    "error",
                    "Transaction ID required",
                    "Paste the full transaction ID (hash) from your wallet.",
                );
                return;
            }
            let shot_path = state().lock().unwrap().credit_screenshot.clone();
            let Some(shot_path) = shot_path else {
                toast(
                    app,
                    "error",
                    "Screenshot required",
                    "Upload your payment screenshot to submit.",
                );
                return;
            };
            let shot_bytes = match std::fs::read(&shot_path) {
                Ok(b) if !b.is_empty() && b.len() <= 5 * 1024 * 1024 => b,
                _ => {
                    toast(
                        app,
                        "error",
                        "Screenshot too large",
                        "Use a PNG, JPG or WebP image under 5 MB.",
                    );
                    return;
                }
            };
            let shot_mime = match shot_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "png" => "image/png",
                "webp" => "image/webp",
                _ => "image/jpeg",
            }
            .to_owned();
            let shot_b64 = base64_encode(&shot_bytes);
            match parse_credit_amount(&amount_text) {
                Err(message) => toast(app, "error", "Invalid amount", &message),
                Ok(amount) => {
                    app.set_credit_busy(true);
                    let api = state().lock().unwrap().api.clone();
                    let weak = app.as_weak();
                    spawn(async move {
                        let result = api
                            .request_credits(
                                amount,
                                reason.trim(),
                                &tx_hash,
                                &shot_b64,
                                &shot_mime,
                                &new_idempotency_key(),
                            )
                            .await;
                        let _ = weak.upgrade_in_event_loop(move |app| {
                            app.set_credit_busy(false);
                            match result {
                                Ok(_) => {
                                    app.set_credit_open(false);
                                    app.set_credit_reason("".into()); app.set_credit_tx_hash("".into()); app.set_credit_screenshot_name("".into()); state().lock().unwrap().credit_screenshot = None;
                                    toast(
                                        &app,
                                        "success",
                                        "Request submitted",
                                        "Pending approval. USDT is added to your buying balance after admin verifies your payment.",
                                    );
                                    refresh(&app);
                                }
                                Err(error) => {
                                    toast(&app, "error", "Request failed", &error.message)
                                }
                            }
                        });
                    });
                }
            }
        }
        "plan" => {
            app.set_busy_id(value.into());
            let api = state().lock().unwrap().api.clone();
            let network = state().lock().unwrap().payment_network.clone();
            let plan_id = value.to_owned();
            let weak = app.as_weak();
            spawn(async move {
                let result = api
                    .create_invoice(&plan_id, &network, &new_idempotency_key())
                    .await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_busy_id("".into());
                    match result {
                        Ok(envelope) => {
                            let invoice = envelope.invoice;
                            toast(&app, "success", "Invoice created",
                                &if invoice.provider_is_test_double {
                                    format!("Reference {}. Local test-double provider: no real payment address exists.", invoice.reference)
                                } else {
                                    format!("Reference {}. Pay {} {} before expiry.", invoice.reference, invoice.amount, invoice.currency)
                                });
                            refresh(&app);
                        }
                        Err(error) => toast(&app, "error", "Invoice failed", &error.message),
                    }
                });
            });
        }
        "invoice-webhook" => {
            // Compile-time gated: a release build without `dev-tools` has
            // neither this control nor the API method, so it cannot approve
            // a test payment. Backend verification is unchanged.
            #[cfg(any(debug_assertions, feature = "dev-tools"))]
            {
                app.set_busy_id(value.into());
                let api = state().lock().unwrap().api.clone();
                let invoice_id = value.to_owned();
                let weak = app.as_weak();
                spawn(async move {
                    let result = api.simulate_verified_test_webhook(&invoice_id).await;
                    // The webhook may have upgraded the plan: refetch the
                    // current user so "Current plan" does not stay stale.
                    let me = if result.is_ok() {
                        api.me().await.ok()
                    } else {
                        None
                    };
                    let _ = weak.upgrade_in_event_loop(move |app| {
                        app.set_busy_id("".into());
                        match result {
                            Ok(_) => {
                                if let Some(envelope) = me {
                                    state().lock().unwrap().user = Some(envelope.user);
                                    apply_user(&app);
                                }
                                toast(&app, "success", "Test payment verified",
                                    "Signed test webhook processed through the real verification path. This was not a real payment.");
                                refresh(&app);
                            }
                            Err(error) => toast(&app, "error", "Test webhook failed", &error.message),
                        }
                    });
                });
            }
            #[cfg(not(any(debug_assertions, feature = "dev-tools")))]
            {
                let _ = value;
                toast(
                    app,
                    "warning",
                    "Unavailable in this build",
                    "Test payment is a development-only control and is not included in this build.",
                );
            }
        }
        "tx-sort" => {
            {
                let st = state();
                let mut guard = st.lock().unwrap();
                if guard.tx_sort == value {
                    guard.tx_dir = if guard.tx_dir == "desc" {
                        "asc".into()
                    } else {
                        "desc".into()
                    };
                } else {
                    guard.tx_sort = value.to_owned();
                    guard.tx_dir = "desc".into();
                }
                let label = match guard.tx_sort.as_str() {
                    "amount" => "Amount",
                    "cost" => "Price",
                    _ => "Date",
                };
                app.set_tx_sort_label(
                    format!("{label} {}", if guard.tx_dir == "desc" { "↓" } else { "↑" }).into(),
                );
            }
            load_route(app);
        }
        "page" => {
            if let Some((kind, delta)) = value.split_once(':') {
                let delta: i64 = delta.parse().unwrap_or(0);
                {
                    let st = state();
                    let mut guard = st.lock().unwrap();
                    match kind {
                        "sim" => guard.sim_page = (guard.sim_page + delta).max(1),
                        "ledger" => guard.ledger_page = (guard.ledger_page + delta).max(1),
                        "invoice" => guard.invoice_page = (guard.invoice_page + delta).max(1),
                        "tx" => guard.tx_page = (guard.tx_page + delta).max(1),
                        "deposit" => guard.deposit_page = (guard.deposit_page + delta).max(1),
                        "notif" => guard.notif_page = (guard.notif_page + delta).max(1),
                        _ => {}
                    }
                }
                if kind == "deposit" {
                    apply_deposit_rows(app);
                } else {
                    load_route(app);
                }
            }
        }
        "notif-read" => {
            let api = state().lock().unwrap().api.clone();
            let id = value.to_owned();
            let weak = app.as_weak();
            spawn(async move {
                let result = api.mark_notification_read(&id).await;
                let _ = weak.upgrade_in_event_loop(move |app| match result {
                    Ok(_) => refresh(&app),
                    Err(error) => toast(&app, "error", "Could not mark read", &error.message),
                });
            });
        }
        "notif-all" => {
            let api = state().lock().unwrap().api.clone();
            let weak = app.as_weak();
            spawn(async move {
                let result = api.mark_all_notifications_read().await;
                let _ = weak.upgrade_in_event_loop(move |app| match result {
                    Ok(_) => {
                        toast(&app, "success", "All notifications marked read", "");
                        refresh(&app);
                    }
                    Err(error) => toast(&app, "error", "Could not mark all read", &error.message),
                });
            });
        }
        "doc" => {
            let index: i32 = value.parse().unwrap_or(-1);
            let st = state();
            let mut guard = st.lock().unwrap();
            guard.doc_open = if guard.doc_open == index { -1 } else { index };
            app.set_doc_open(guard.doc_open);
        }
        "settings-save" => {
            let name = app.get_settings_name().to_string();
            app.set_settings_busy(true);
            let api = state().lock().unwrap().api.clone();
            let weak = app.as_weak();
            spawn(async move {
                let result = api.update_me(name.trim()).await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_settings_busy(false);
                    match result {
                        Ok(envelope) => {
                            state().lock().unwrap().user = Some(envelope.user);
                            apply_user(&app);
                            toast(&app, "success", "Profile updated", "");
                        }
                        Err(error) => toast(&app, "error", "Update failed", &error.message),
                    }
                });
            });
        }
        "settings-password" => {
            let current = app.get_settings_current().to_string();
            let new = app.get_settings_new().to_string();
            let issues = password_issues(&new);
            if !issues.is_empty() {
                toast(
                    app,
                    "error",
                    "Weak password",
                    &format!("Password needs {}.", issues.join(", ")),
                );
                return;
            }
            app.set_settings_busy(true);
            let api = state().lock().unwrap().api.clone();
            let weak = app.as_weak();
            spawn(async move {
                let result = api.change_password(&current, &new).await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_settings_busy(false);
                    match result {
                        Ok(_) => {
                            // Server revokes all sessions on password
                            // change; the API client has already cleared
                            // the local session. Return to sign-in.
                            app.set_settings_current("".into());
                            app.set_settings_new("".into());
                            toast(&app, "success", "Password changed - sign in again", "");
                            end_local_session(
                                &app,
                                Some("Password changed - sign in again with your new password."),
                            );
                        }
                        Err(error) => {
                            toast(&app, "error", "Password change failed", &error.message)
                        }
                    }
                });
            });
        }
        "boot-retry" => boot_config(app),
        "update-check" => check_for_updates(app, true),
        "update-install" => install_update(app),
        "update-restart" => {
            match std::env::current_exe()
                .map_err(|e| e.to_string())
                .and_then(|exe| update::relaunch(&exe))
            {
                Ok(()) => {
                    let _ = slint::quit_event_loop();
                }
                Err(error) => toast(app, "error", "Restart failed", &error),
            }
        }
        "support-compose" => {
            let subject = app.get_support_subject().to_string();
            let message = app.get_support_message().to_string();
            if subject.trim().is_empty() {
                app.set_support_error("Enter a subject before composing your email.".into());
            } else if message.trim().is_empty() {
                app.set_support_error("Enter a message before composing your email.".into());
            } else if let Err(error) = validate_support(&subject, &message) {
                app.set_support_error(error.into());
            } else {
                app.set_support_error("".into());
                // Preserve existing blocked-opener behaviour/copy.
                toast(app, "warning", "Mail client unavailable",
                    "External links are blocked in this build until an opener permission is separately approved.");
            }
        }
        _ => {}
    }
}

fn handle_input(app: &AppWindow, name: &str, value: &str) {
    {
        let st = state();
        let mut guard = st.lock().unwrap();
        match name {
            "sim-search" => {
                guard.sim_search = value.to_owned();
                guard.sim_page = 1;
            }
            "tx-search" => {
                guard.tx_search = value.to_owned();
                guard.tx_page = 1;
                guard.deposit_page = 1;
            }
            "tx-from" => {
                guard.tx_from = value.to_owned();
                guard.tx_page = 1;
            }
            "tx-to" => {
                guard.tx_to = value.to_owned();
                guard.tx_page = 1;
            }
            "notif-search" => {
                guard.notif_search = value.to_owned();
                guard.notif_page = 1;
            }
            "docs-search" => guard.docs_search = value.to_owned(),
            "palette" => guard.palette_query = value.to_owned(),
            _ => return,
        }
    }
    match name {
        "docs-search" => apply_docs(app),
        "palette" => apply_palette(app),
        "tx-search" if state().lock().unwrap().route == "deposits" => apply_deposit_rows(app),
        _ => load_route(app),
    }
}

fn handle_select(app: &AppWindow, name: &str, index: i32) {
    {
        let st = state();
        let mut guard = st.lock().unwrap();
        match name {
            "range" => guard.range = ["daily", "weekly", "monthly"][index as usize].into(),
            "sim-network" => {
                guard.sim_network = ["", "trc20", "erc20", "bep20"][index as usize].into();
                guard.sim_page = 1;
            }
            "sim-sort" => {
                guard.sim_sort = ["catalogue", "amount", "cost", "name"][index as usize].into()
            }
            "ledger-filter" => {
                guard.ledger_filter = [
                    "",
                    "simulation_spend",
                    "admin_grant",
                    "admin_deduct",
                    "credit_request_approved",
                ][index as usize]
                    .into();
                guard.ledger_page = 1;
            }
            "payment-network" => {
                guard.payment_network = ["trc20", "erc20", "bep20"][index as usize].into();
                return;
            }
            "tx-network" => {
                guard.tx_network = ["", "trc20", "erc20", "bep20"][index as usize].into();
                guard.tx_page = 1;
                guard.deposit_page = 1;
            }
            "tx-status" => {
                guard.tx_status = ["", "pending", "completed", "failed", "refunded"][index as usize].into();
                guard.tx_page = 1;
                guard.deposit_page = 1;
            }
            _ => return,
        }
    }
    if matches!(name, "tx-network" | "tx-status") && state().lock().unwrap().route == "deposits" {
        apply_deposit_rows(app);
    } else {
        load_route(app);
    }
}

/// Local theme preference (dark/white), persisted on this device only —
/// never sent to the server. Default white (light).
fn pref_path(file: &str) -> Option<std::path::PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from);
    #[cfg(not(target_os = "windows"))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config")));
    base.map(|b| b.join("TETHERLAB").join(file))
}

fn theme_pref_path() -> Option<std::path::PathBuf> {
    pref_path("theme.txt")
}

fn load_theme_dark() -> bool {
    theme_pref_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|value| value.trim() == "dark")
        .unwrap_or(false)
}

fn save_theme_dark(dark: bool) {
    if let Some(path) = theme_pref_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, if dark { "dark" } else { "white" });
    }
}

/// Remember-me pref file: email only, never a password (see session.rs).
fn load_remember_pref() -> RememberPref {
    let contents = pref_path("remember.txt")
        .and_then(|path| std::fs::read_to_string(path).ok());
    parse_remember_pref(contents.as_deref())
}

fn save_remember_pref(remember: bool, email: &str) {
    if let Some(path) = pref_path("remember.txt") {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, format_remember_pref(remember, email));
    }
}

/// Reflect the saved pref on the login form: checkbox + prefilled email.
fn apply_remember_pref(app: &AppWindow) {
    let pref = load_remember_pref();
    REMEMBER_SESSION.store(pref.persist_session(), std::sync::atomic::Ordering::Relaxed);
    app.set_auth_remember(pref.checked());
    app.set_auth_email(pref.email().into());
}

/// On successful sign-in/register: persist or clear email + session
/// persistence per the checkbox, BEFORE the session is adopted.
fn apply_remember_choice(app: &AppWindow, email: &str) {
    let remember = app.get_auth_remember();
    REMEMBER_SESSION.store(remember, std::sync::atomic::Ordering::Relaxed);
    save_remember_pref(remember, email);
    if !remember {
        clear_session_entries(&KeyringStore);
    }
}

pub fn configure(app: &AppWindow) {
    app.global::<Theme>().set_user_dark(load_theme_dark());
    apply_remember_pref(app);
    // Phase 6C session wiring, registered before boot: refresh-token
    // rotations persist to the OS keyring (access token stays in memory),
    // and a definitive refresh rejection returns the UI to sign-in.
    {
        let api = state().lock().unwrap().api.clone();
        api.set_refresh_persister(|refresh_token| {
            if !REMEMBER_SESSION.load(std::sync::atomic::Ordering::Relaxed) {
                // Remember-me off: session lives in memory only and is
                // never written to the keyring (intentional, not an error).
                clear_session_entries(&KeyringStore);
                return true;
            }
            match persist_refresh_token(&KeyringStore, refresh_token) {
                Ok(()) => true,
                Err(_) => {
                    // Never leave a rotated-out token in the keyring:
                    // presenting it again would trip reuse detection.
                    clear_session_entries(&KeyringStore);
                    false
                }
            }
        });
        let weak = app.as_weak();
        api.set_on_session_expired(move || {
            let _ = weak.upgrade_in_event_loop(|app| session_expired(&app));
        });
    }
    app.set_dev_tools(DEV_TOOLS_ENABLED);
    app.set_app_version(update::CURRENT_VERSION.into());
    app.set_auth_mode_label(dev_strings::LOCAL_AUTH_LABEL.into());
    app.set_config_error_hint(dev_strings::CONFIG_ERROR_HINT.into());
    app.set_support_note(dev_strings::SUPPORT_LOCAL_NOTE.into());
    app.set_version_fallback(dev_strings::VERSION_FALLBACK.into());
    let weak = app.as_weak();
    app.on_action(move |action, value| {
        if let Some(app) = weak.upgrade() {
            handle_action(&app, &action, &value);
        }
    });
    let weak = app.as_weak();
    app.on_input_changed(move |name, value| {
        if let Some(app) = weak.upgrade() {
            handle_input(&app, &name, &value);
        }
    });
    let weak = app.as_weak();
    app.on_select_changed(move |name, index| {
        if let Some(app) = weak.upgrade() {
            handle_select(&app, &name, index);
        }
    });
    let weak = app.as_weak();
    app.on_minimize_window(move || {
        if let Some(app) = weak.upgrade() {
            app.window().set_minimized(true);
        }
    });
    let weak = app.as_weak();
    app.on_close_window(move || {
        if let Some(app) = weak.upgrade() {
            let _ = app.window().hide();
        }
    });
    // Dev-only screenshot fixture (never in release without dev-tools):
    // TETHERLAB_EVIDENCE_FIXTURE=1 shows the populated USDT catalogue.
    #[cfg(any(debug_assertions, feature = "dev-tools"))]
    if std::env::var_os("TETHERLAB_EVIDENCE_FIXTURE").is_some() {
        evidence_fixture(app);
    }
}

#[cfg(test)]
mod deposit_history_tests {
    use super::*;

    fn sample() -> Vec<RowData> {
        vec![
            row(
                "1",
                "Welcome USDT",
                "USDT added",
                "Completed",
                "Admin grant",
                "+100 USDT",
                "21 Dec 2026",
                deposit_status_key("completed"),
                true,
                0.0,
            ),
            row(
                "2",
                "TL-INV-1",
                "Pro plan",
                "Paid",
                "TRC20",
                "10 USDT",
                "21 Dec 2026",
                deposit_status_key("paid"),
                false,
                0.0,
            ),
            row(
                "3",
                "TL-INV-2",
                "Pro plan",
                "Expired",
                "BEP20",
                "10 USDT",
                "20 Dec 2026",
                deposit_status_key("expired"),
                false,
                0.0,
            ),
        ]
    }

    #[test]
    fn shared_filters_match_usdt_history_semantics() {
        let rows = sample();
        assert_eq!(
            rows.iter()
                .filter(|r| deposit_row_matches(r, "", "", ""))
                .count(),
            3
        );
        assert_eq!(
            rows.iter()
                .filter(|r| deposit_row_matches(r, "", "trc20", ""))
                .count(),
            1
        );
        assert_eq!(
            rows.iter()
                .filter(|r| deposit_row_matches(r, "", "", "completed"))
                .count(),
            2
        );
        assert_eq!(
            rows.iter()
                .filter(|r| deposit_row_matches(r, "", "", "failed"))
                .count(),
            1
        );
        assert_eq!(
            rows.iter()
                .filter(|r| deposit_row_matches(r, "tl-inv", "", ""))
                .count(),
            2
        );
        assert_eq!(
            rows.iter()
                .filter(|r| deposit_row_matches(r, "welcome", "", ""))
                .count(),
            1
        );
    }

    #[test]
    fn product_balance_never_negative() {
        assert_eq!(product_balance_state(500.0, 60.0), (true, String::new()));
        assert_eq!(product_balance_state(500.0, 700.0),
            (false, "Need 200 more".to_owned()));
    }

    #[test]
    fn networks_dynamic_and_count_label() {
        let mk = |network: &str| Product {
            id: network.into(), name: "FLASH USDT".into(),
            network: network.into(), simulated_usdt_amount: 1000.0,
            demo_credit_cost: 40.0, price_90_credits: 40.0,
            price_180_credits: 70.0, description: String::new(),
            icon: "usdt".into(), active: true, sort_order: 0,
            created_at: String::new(), updated_at: String::new(),
        };
        let items = vec![mk("erc20"), mk("TRC20"), mk("trc20"), mk("BEP20")];
        assert_eq!(networks_from(&items, ""), vec!["TRC20", "BEP20", "ERC20"]);
        assert_eq!(networks_from(&items[..1], "BEP20"), vec!["BEP20", "ERC20"]);
        assert_eq!(product_count_label(1), "1 package");
        assert_eq!(product_count_label(6), "6 packages");
    }

    #[test]
    fn send_amount_and_holdings_helpers() {
        assert_eq!(parse_send_amount("250").unwrap(), 250.0);
        assert_eq!(parse_send_amount(" 1,250.5 ").unwrap(), 1250.5);
        assert!(parse_send_amount("0").is_err());
        assert!(parse_send_amount("0.5").is_err());
        assert!(parse_send_amount("1.234").is_err());
        assert_eq!(parse_send_amount("1.25").unwrap(), 1.25);
        assert!(parse_send_amount("-5").is_err());
        assert!(parse_send_amount("abc").is_err());
        let holdings = vec![
            NetworkHolding { network: "erc20".into(), amount: 10.0, orders: 1 },
            NetworkHolding { network: "TRC20".into(), amount: 0.0, orders: 3 },
            NetworkHolding { network: "bep20".into(), amount: 5.0, orders: 2 },
        ];
        let sorted = sorted_holdings(&holdings);
        assert_eq!(sorted.len(), 2, "zero holdings hidden");
        assert_eq!(sorted[0].network, "bep20");
        assert_eq!(holding_rows(&holdings)[0].value, "5");
        assert_eq!(transfer_source_label("holding", Some("trc20")), "TRC20 holding");
        assert_eq!(transfer_source_label("balance", None), "Buying balance");
    }

    #[test]
    fn transfer_rows_sign_and_counterparty() {
        let mk = |direction: &str, amount: f64| Transfer {
            id: "1".into(), direction: direction.into(),
            counterparty_name: "Aman".into(),
            counterparty_email: "aman@example.com".into(),
            receiver_name: String::new(), receiver_email: String::new(),
            amount, source: "holding".into(), network: Some("TRC20".into()),
            status: "completed".into(), created_at: "2026-12-24T00:00:00Z".into(),
            reference: "TL-TR-1".into(),
        };
        let rows = transfer_rows(&[mk("sent", 250.0), mk("received", 100.0)]);
        assert_eq!(rows[0].value, "-250 USDT");
        assert_eq!(rows[0].title, "Aman");
        assert_eq!(rows[0].meta, "TRC20 holding");
        assert_eq!(rows[1].value, "+100 USDT");
        assert!(rows[1].flag);
    }


    #[test]
    fn add_usdt_popup_x_only_close() {
        let ui = include_str!("../ui/app.slint");
        // Backdrop click swallowed, Escape ignored, no Cancel button.
        assert!(ui.contains("backdrop click does NOT close; X only"));
        assert!(ui.contains("Add USDT: X button only closes; Escape ignored"));
        assert!(!ui.contains("modal-credit-cancel"));
        // X is the close control; submit full-width + validation gated.
        assert!(ui.contains("credit-close := IconButton"));
        assert!(ui.contains("root.credit-screenshot-name != \"\" && !root.credit-busy; height: 50px"));
        for chip in ["50", "100", "500", "1000"] {
            assert!(ui.contains(&format!("\"{chip}\"")));
        }
    }

    #[test]
    fn google_flow_browser_failure_opens_copy_popup() {
        let mut flow = GoogleLoginFlow::default();
        flow.start("https://example.test/authorize?a=1&b=2".into(), false);
        assert!(flow.waiting && flow.popup_open && !flow.copied);
        let mut flow2 = GoogleLoginFlow::default();
        flow2.start("https://example.test/authorize".into(), true);
        assert!(flow2.waiting && !flow2.popup_open);
        flow2.show_popup();
        assert!(flow2.popup_open, "manual option while waiting");
    }

    #[test]
    fn google_flow_copy_sets_copied_and_cancel_clears() {
        let mut flow = GoogleLoginFlow::default();
        flow.start("https://example.test/authorize?x=1&y=2".into(), false);
        let mut seen = String::new();
        assert!(flow.copy_link(|url| {
            seen = url.to_string();
            true
        }));
        assert_eq!(seen, "https://example.test/authorize?x=1&y=2");
        assert!(flow.copied);
        flow.finish();
        assert!(!flow.waiting && !flow.popup_open && !flow.copied);
        assert!(!flow.copy_link(|_| true), "no link after finish/cancel");
    }

    #[test]
    fn google_login_timeout_is_ten_minutes() {
        assert_eq!(GOOGLE_LOGIN_TIMEOUT_SECS, 600);
    }

    #[test]
    fn windows_browser_command_keeps_ampersands_intact() {
        // Regression: cmd /C start split the authorize URL at `&`,
        // dropping flow_type/redirect_to/code_challenge.
        let url = "https://example.supabase.co/auth/v1/authorize?provider=google&flow_type=pkce&redirect_to=http%3A%2F%2Flocalhost%3A8765%2Fauth-callback&code_challenge=abc&code_challenge_method=S256";
        let (program, args) = windows_browser_command(url);
        assert_eq!(program, "rundll32");
        assert_eq!(args.len(), 2);
        assert_eq!(args[1], url);
        assert!(args[1].contains("&flow_type=pkce&redirect_to="));
    }
}
