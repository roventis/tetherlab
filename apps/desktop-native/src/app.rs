//! Native client controller: state, routing, auth, API orchestration,
//! SSE/polling, notifications/toasts. Server remains authoritative.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use slint::{ComponentHandle, ModelRc, VecModel};
use tetherlab_desktop_native::api::{new_idempotency_key, query_string, ApiClient};
use tetherlab_desktop_native::format::*;
use tetherlab_desktop_native::google_auth::{
    open_system_browser, run_google_sign_in, GoogleAuthError,
};
use tetherlab_desktop_native::interaction::{self, dev_strings, DEV_TOOLS_ENABLED};
use tetherlab_desktop_native::models::*;
use tetherlab_desktop_native::session::{
    clear_session_entries, load_refresh_token, persist_refresh_token, KeyringStore,
};
use tetherlab_desktop_native::validation::*;

use crate::{AppWindow, RowData};

pub const ROUTES: [(&str, &str, &str); 11] = [
    ("overview", "Overview", "Ctrl+1"),
    ("simulator", "USDT Simulator", "Ctrl+2"),
    ("networks", "Networks", ""),
    ("wallet", "Demo Wallet", ""),
    ("payments", "Crypto Payments", ""),
    ("transactions", "Transactions", "Ctrl+3"),
    ("deposits", "Deposit History", ""),
    ("notifications", "Notifications", ""),
    ("docs", "Documentation", ""),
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
    pub selected_product: Option<Product>,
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
    pub tasks: Vec<tokio::task::AbortHandle>,
    /// Cancel flag for an in-flight Google browser sign-in, if any.
    pub google_cancel: Option<Arc<AtomicBool>>,
}

impl State {
    fn new() -> Self {
        let base = std::env::var("TETHERLAB_API_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:8787".to_owned());
        // Fail closed: plaintext HTTP only to loopback; remote API must be HTTPS.
        let base = if base.starts_with("https://")
            || base.starts_with("http://127.0.0.1")
            || base.starts_with("http://localhost")
        {
            base
        } else {
            "http://127.0.0.1:8787".to_owned()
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
            selected_product: None,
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
            tasks: Vec::new(),
            google_cancel: None,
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
    }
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
    let guard = st.lock().unwrap();
    if let Some(config) = &guard.config {
        app.set_app_name(config.settings.app_name.clone().into());
        app.set_version(config.settings.version.clone().into());
        app.set_banner(config.settings.announcement_banner.clone().into());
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
        app.set_test_double(config.payment_provider_is_test_double);
        app.set_google_login_enabled(
            config.google_login_enabled
                && config
                    .google_desktop_client_id
                    .as_deref()
                    .is_some_and(|id| !id.trim().is_empty()),
        );
    }
}

fn apply_user(app: &AppWindow) {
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
            let initials: String = user
                .full_name
                .split_whitespace()
                .take(2)
                .filter_map(|part| part.chars().next())
                .collect::<String>()
                .to_uppercase();
            app.set_initials(initials.into());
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
     "TETHERLAB is an educational simulator for learning how USDT-style transfers work on TRC20 (TRON), ERC20 (Ethereum) and BEP20 (BNB Smart Chain). It is not affiliated with Tether, does not issue or redeem USDT, and never custodies funds.",
     "Simulated USDT and demo credits are fictional values with no cash value. They cannot be withdrawn, transferred to a wallet, or exchanged for real assets."),
    ("Local simulation mode",
     "Local simulations run entirely on the TETHERLAB server. Starting a package debits fictional demo credits atomically and produces an educational step log explaining the fee and confirmation model of that network.",
     "A simulation reference (SIM-…) is an internal ID. It is not a blockchain transaction hash, and no block confirmation exists for it. Any product claiming otherwise for a simulation is misleading you."),
    ("Testnet mode",
     "Testnets are public test blockchains with valueless test assets. TETHERLAB shows verified configuration for TRON Shasta, Ethereum Sepolia and BSC testnet, with links to official explorers and faucets.",
     "There is no official Tether USDT contract on Sepolia or BSC testnet — tokens labelled USDT there are third-party mocks. TRON provides a test token on Shasta; it is not Tether-issued. Transaction broadcast is unavailable in this build, and TETHERLAB will never ask for your seed phrase or private key."),
    ("Demo credits",
     "Demo credits gate simulation packages so you can practise budgeting runs. You receive a welcome grant, can request more (admin-reviewed), and every movement is recorded in an immutable server-side ledger.",
     "Demo credits are separate from subscription payments: paying for Pro never buys credits or tokens, and credits can never be bought with real money inside the simulator."),
    ("Crypto subscription payments",
     "Cryptocurrency is the only external payment method, and it buys software access only. An invoice is created per plan and network, expires after 30 minutes, and access is granted only after independent verification — a signed provider webhook matched against the invoice amount, currency and reference.",
     "Manual admin review can reject or mark an invoice refunded; it can never grant access. When the labelled test-double provider is configured, no payment processor is connected, invoices are clearly labelled as test-double records, and no real receiving address exists."),
    ("Safety rules",
     "Never enter a seed phrase or private key into any simulator, support chat or website claiming to 'verify' your wallet. Legitimate software never needs them.",
     "Check the network before any real transfer: sending ERC20 USDT to a TRC20 address (or the reverse) on mainnet can permanently lose funds. Practising that distinction is exactly what this simulator is for."),
    ("Keyboard shortcuts",
     "Ctrl+K opens and closes page search (arrow keys choose, Enter opens). Ctrl+1 Overview, Ctrl+2 Simulator, Ctrl+3 Transactions, Ctrl+, Settings. Esc closes dialogs and panels. Shortcuts do not fire while you are typing in a text field.",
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
    app.set_page_loading(true);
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
                let dashboard = api.dashboard(&range).await;
                let announcements = api.announcements().await;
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
                            app.set_demo_data(data.contains_demonstration_data);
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
                                                "{} runs · {}",
                                                n.runs,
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
                });
            }
            "simulator" => {
                let (search, network, sort, page) = {
                    let st = state();
                    let guard = st.lock().unwrap();
                    (
                        guard.sim_search.clone(),
                        guard.sim_network.clone(),
                        guard.sim_sort.clone(),
                        guard.sim_page,
                    )
                };
                let query = query_string(&[
                    ("search", Some(search)),
                    ("network", Some(network)),
                    (
                        "sort",
                        if sort == "catalogue" {
                            None
                        } else {
                            Some(sort)
                        },
                    ),
                    ("page", Some(page.to_string())),
                    ("page_size", Some("12".into())),
                ]);
                let products = api.products(&query).await;
                let wallet = api.wallet().await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !current(generation) {
                        return;
                    }
                    app.set_page_loading(false);
                    let balance = wallet.map(|w| w.wallet.demo_credit_balance).unwrap_or(0.0);
                    let enabled = state().lock().unwrap().flags().simulator_enabled;
                    {
                        let st = state();
                        let mut guard = st.lock().unwrap();
                        guard.wallet_balance = balance;
                        if let Ok(page_data) = &products {
                            guard.products = page_data.items.clone();
                        }
                    }
                    app.set_sim_balance(credits(balance).into());
                    match products {
                        Ok(page_data) => {
                            let (text, pages) =
                                summary(page_data.page, page_data.page_size, page_data.total);
                            app.set_sim_page(page_data.page as i32);
                            app.set_sim_pages(pages);
                            app.set_sim_summary(text.into());
                            app.set_product_rows(model(
                                page_data
                                    .items
                                    .iter()
                                    .map(|p| {
                                        let affordable = balance >= p.demo_credit_cost;
                                        row(
                                            &p.id,
                                            &p.name,
                                            &p.description,
                                            icon_glyph(&p.icon),
                                            &p.network.to_uppercase(),
                                            &format_number(p.simulated_usdt_amount),
                                            &format_number(p.demo_credit_cost),
                                            if !enabled {
                                                "Simulator disabled"
                                            } else if !affordable {
                                                "Insufficient demo credits"
                                            } else {
                                                "Start simulation"
                                            },
                                            enabled && affordable,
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
            "networks" => {
                let networks = api.networks().await;
                let records = api.testnet_records().await;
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
                let wallet = api.wallet().await;
                let ledger = api.ledger(&query).await;
                let requests = api.credit_requests("?page_size=10").await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !current(generation) {
                        return;
                    }
                    app.set_page_loading(false);
                    app.set_wallet_balance(
                        wallet
                            .map(|w| format_number(w.wallet.demo_credit_balance))
                            .unwrap_or_else(|_| "—".into())
                            .into(),
                    );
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
                                            &format_number(entry.balance_after),
                                            &status_label(&entry.entry_type),
                                            &format!(
                                                "{}{}",
                                                if entry.amount >= 0.0 { "+" } else { "" },
                                                format_number(entry.amount)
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
                                            &r.reason,
                                            r.review_note.as_deref().unwrap_or("—"),
                                            "",
                                            &status_label(&r.status),
                                            &credits(r.amount),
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
                let plans = api.plans().await;
                let invoices = api.invoices(&format!("?page={page}&page_size=10")).await;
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
                                                status_label(&invoice.verification),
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
                                                "{} · {}",
                                                simulated(run.simulated_usdt_amount),
                                                credits(run.demo_credits_spent)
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
                let ledger = api.ledger("?page_size=50").await;
                let invoices = api.invoices("?page_size=50").await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    if !current(generation) {
                        return;
                    }
                    app.set_page_loading(false);
                    let grants = ledger
                        .map(|page_data| {
                            page_data
                                .items
                                .into_iter()
                                .filter(|entry| entry.amount > 0.0)
                                .map(|entry| {
                                    row(
                                        &entry.id,
                                        &entry.reason,
                                        "",
                                        "",
                                        &status_label(&entry.entry_type),
                                        &format!("+{}", credits(entry.amount)),
                                        &format_date(&entry.created_at),
                                        "",
                                        true,
                                        0.0,
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    app.set_grant_rows(model(grants));
                    let rows = invoices
                        .map(|page_data| {
                            page_data
                                .items
                                .into_iter()
                                .map(|invoice| {
                                    row(
                                        &invoice.id,
                                        &invoice.reference,
                                        "",
                                        &status_label(&invoice.status),
                                        &invoice.network.to_uppercase(),
                                        &format!("{} {}", invoice.amount, invoice.currency),
                                        invoice
                                            .paid_at
                                            .as_deref()
                                            .map(format_date)
                                            .unwrap_or_else(|| "—".into())
                                            .as_str(),
                                        "",
                                        invoice.provider_is_test_double,
                                        0.0,
                                    )
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    app.set_deposit_invoice_rows(model(rows));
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
    let health = runtime().spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            let ok = api.health().await.is_ok();
            let _ = weak.upgrade_in_event_loop(move |app| app.set_connected(ok));
        }
    });
    let st = state();
    let mut guard = st.lock().unwrap();
    guard.tasks.push(sse.abort_handle());
    guard.tasks.push(health.abort_handle());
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
    if !api.adopt_auth(auth) {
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
    app.set_google_busy(false);
    app.set_auth_error("".into());
    app.set_auth_notice("".into());
    app.set_auth_password("".into());
    app.set_auth_confirm("".into());
    app.set_auth_reset_token("".into());
    start_realtime(app);
    refresh(app);
}

pub fn boot(app: &AppWindow) {
    let api = state().lock().unwrap().api.clone();
    let weak = app.as_weak();
    spawn(async move {
        match api.public_config().await {
            Ok(config) => {
                state().lock().unwrap().config = Some(config);
                // Phase 6C: the keyring entry now holds the rotating
                // server refresh token. A pre-6C access token stored
                // there is presented to /auth/refresh once, rejected,
                // cleared, and the user signs in again (see session.rs).
                // The legacy Firebase refresh entry is cleared on load
                // and never rewritten.
                let stored_refresh = {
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
                let message = if error.message.is_empty() {
                    "Cannot reach the TETHERLAB API".to_owned()
                } else {
                    error.message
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
    }
    apply_user(app);
    app.set_google_busy(false);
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

fn auth_submit(app: &AppWindow) {
    if state().lock().unwrap().google_cancel.is_some() {
        return;
    }
    let view = app.get_auth_view().to_string();
    let name = app.get_auth_name().to_string();
    let email = app.get_auth_email().to_string();
    let password = app.get_auth_password().to_string();
    let confirm = app.get_auth_confirm().to_string();
    let reset_token = app.get_auth_reset_token().to_string();
    let terms = app.get_auth_terms();
    app.set_auth_error("".into());
    app.set_auth_notice("".into());
    if view == "reset" {
        // Reset-token completion (local auth only; Firebase reset stays
        // in the Firebase email flow and this view is not offered there).
        if reset_token.trim().is_empty() {
            app.set_auth_error("Enter the reset token from your email.".into());
            return;
        }
        let issues = password_issues(&password);
        if !issues.is_empty() {
            app.set_auth_error(format!("Password needs {}.", issues.join(", ")).into());
            return;
        }
        if password != confirm {
            app.set_auth_error("Passwords do not match.".into());
            return;
        }
    } else if let Err(message) = validate_auth(&view, &name, &email, &password, &confirm, terms) {
        app.set_auth_error(message.into());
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
                                "500 fictional demo credits were added to your demo wallet."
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

/// Phase 6E Google sign-in: system-browser installed-app flow
/// (`google_auth.rs`), then hand the authorization code, PKCE verifier,
/// redirect URI and nonce to the TETHERLAB API, which holds the Google
/// client secret, exchanges the code server-side, verifies the ID
/// token, and returns the normal native session. This app never
/// contacts Google's token endpoint and never holds a client secret.
/// Refresh token persists via the existing keyring persister
/// (`store_session`); access token stays in memory.
fn google_login(app: &AppWindow) {
    let client_id = {
        let st = state();
        let mut guard = st.lock().unwrap();
        if guard.google_cancel.is_some() {
            return;
        }
        let client_id = guard.config.as_ref().and_then(|config| {
            if config.google_login_enabled {
                config
                    .google_desktop_client_id
                    .clone()
                    .filter(|id| !id.trim().is_empty())
            } else {
                None
            }
        });
        if client_id.is_some() {
            guard.google_cancel = Some(Arc::new(AtomicBool::new(false)));
        }
        client_id
    };
    let Some(client_id) = client_id else {
        app.set_auth_error("Google sign-in is not enabled on this server.".into());
        return;
    };
    let cancel = state()
        .lock()
        .unwrap()
        .google_cancel
        .clone()
        .expect("cancel flag just set");
    app.set_auth_error("".into());
    app.set_auth_notice("".into());
    app.set_auth_busy(true);
    app.set_google_busy(true);
    let api = state().lock().unwrap().api.clone();
    let weak = app.as_weak();
    spawn(async move {
        let result: Result<AuthResponse, String> = async {
            let mut authorization = run_google_sign_in(&client_id, cancel.clone(), |url| {
                open_system_browser(url)
            })
            .await
            .map_err(|error| match error {
                GoogleAuthError::Cancelled => {
                    "cancelled:Google sign-in was cancelled.".to_owned()
                }
                other => other.to_string(),
            })?;
            let auth = api
                .google_desktop_exchange(
                    &authorization.code,
                    &authorization.code_verifier,
                    &authorization.redirect_uri,
                    &authorization.nonce,
                )
                .await
                .map_err(|error| {
                    if error.status == 409 || error.code == "account_link_required" {
                        "An account with this email already exists. Sign in with your password first; linking Google can be done later.".to_owned()
                    } else {
                        error.message
                    }
                });
            authorization.scrub_secrets();
            auth
        }
        .await;
        let _ = weak.upgrade_in_event_loop(move |app| {
            {
                let st = state();
                let mut guard = st.lock().unwrap();
                if guard
                    .google_cancel
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &cancel))
                {
                    guard.google_cancel = None;
                }
            }
            app.set_auth_busy(false);
            app.set_google_busy(false);
            match result {
                Ok(auth) => {
                    let user = auth.user.clone();
                    store_session(&app, &auth);
                    finish_sign_in(&app, user);
                    toast(&app, "success", "Signed in", "Welcome back to TETHERLAB.");
                }
                Err(message) => {
                    if let Some(notice) = message.strip_prefix("cancelled:") {
                        app.set_auth_notice(notice.to_owned().into());
                    } else {
                        app.set_auth_error(message.into());
                    }
                }
            }
        });
    });
}

fn google_cancel() {
    if let Some(cancel) = &state().lock().unwrap().google_cancel {
        cancel.store(true, Ordering::SeqCst);
    }
}

fn open_simulation(app: &AppWindow, id: &str) {
    let run = state().lock().unwrap().simulations.get(id).cloned();
    if let Some(run) = run {
        state().lock().unwrap().drawer_reference = run.reference.clone();
        app.set_drawer_title("Simulation detail".into());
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
            "Package: {}\nSimulated amount: {}\nDemo credits spent: {}\nReference (not a tx hash): {}\nCreated: {}",
            run.product_name,
            simulated(run.simulated_usdt_amount),
            credits(run.demo_credits_spent),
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
    let route = if ROUTES.iter().any(|(id, _, _)| *id == route) {
        route
    } else {
        "notfound"
    };
    state().lock().unwrap().route = route.to_owned();
    app.set_mobile_open(false);
    load_route(app);
}

fn handle_action(app: &AppWindow, action: &str, value: &str) {
    match action {
        "navigate" => navigate(app, value),
        "retry" => load_route(app),
        "logout" => logout(app),
        "logout-all" => logout_all(app),
        "auth-submit" => auth_submit(app),
        "google-login" => google_login(app),
        "google-cancel" => google_cancel(),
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
                    "Internal simulation reference copied to the clipboard.",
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
                {
                    let st = state();
                    let mut guard = st.lock().unwrap();
                    guard.selected_product = Some(product.clone());
                    guard.sim_key = None;
                }
                app.set_confirm_title(product.name.clone().into());
                app.set_confirm_body(
                    format!(
                        "{} · {}\nSimulated amount: {}\nDemo credit cost: {}\nBalance after: {}",
                        "LOCAL SIMULATION · fictional",
                        product.network.to_uppercase(),
                        simulated(product.simulated_usdt_amount),
                        credits(product.demo_credit_cost),
                        credits(balance - product.demo_credit_cost)
                    )
                    .into(),
                );
                app.set_confirm_open(true);
            }
        }
        "confirm-run" => {
            let (product, key) = {
                let st = state();
                let mut guard = st.lock().unwrap();
                let key = guard
                    .sim_key
                    .get_or_insert_with(new_idempotency_key)
                    .clone();
                (guard.selected_product.clone(), key)
            };
            let Some(product) = product else { return };
            app.set_confirm_busy(true);
            let api = state().lock().unwrap().api.clone();
            let weak = app.as_weak();
            spawn(async move {
                let result = api.run_simulation(&product.id, &key).await;
                let _ = weak.upgrade_in_event_loop(move |app| {
                    app.set_confirm_busy(false);
                    match result {
                        Ok(envelope) => {
                            {
                                let st = state();
                                let mut guard = st.lock().unwrap();
                                guard.sim_key = None;
                                guard.wallet_balance = envelope.wallet.demo_credit_balance;
                                guard
                                    .simulations
                                    .insert(envelope.run.id.clone(), envelope.run.clone());
                            }
                            app.set_confirm_open(false);
                            open_simulation(&app, &envelope.run.id);
                            toast(
                                &app,
                                "success",
                                "Simulation completed",
                                &format!(
                                    "{} simulated locally. New balance: {}.",
                                    simulated(envelope.run.simulated_usdt_amount),
                                    credits(envelope.wallet.demo_credit_balance)
                                ),
                            );
                            refresh(&app);
                        }
                        Err(error) => toast(&app, "error", "Simulation failed", &error.message),
                    }
                });
            });
        }
        "credit-submit" => {
            let amount_text = app.get_credit_amount().to_string();
            let reason = app.get_credit_reason().to_string();
            match parse_credit_amount(&amount_text) {
                Err(message) => toast(app, "error", "Invalid amount", &message),
                Ok(amount) => {
                    app.set_credit_busy(true);
                    let api = state().lock().unwrap().api.clone();
                    let weak = app.as_weak();
                    spawn(async move {
                        let result = api
                            .request_credits(amount, reason.trim(), &new_idempotency_key())
                            .await;
                        let _ =
                            weak.upgrade_in_event_loop(move |app| {
                                app.set_credit_busy(false);
                                match result {
                                    Ok(_) => {
                                        app.set_credit_open(false);
                                        app.set_credit_reason("".into());
                                        toast(&app, "success", "Request submitted",
                                        "An administrator will review your demo-credit request.");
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
                    let _ = weak.upgrade_in_event_loop(move |app| {
                        app.set_busy_id("".into());
                        match result {
                            Ok(_) => {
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
                    "Test payment simulation is a development-only control and is not included in this build.",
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
                    "amount" => "Simulated amount",
                    "cost" => "Demo credits",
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
                        "notif" => guard.notif_page = (guard.notif_page + delta).max(1),
                        _ => {}
                    }
                }
                load_route(app);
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
                            end_local_session(&app, Some("Password changed. Sign in again."));
                        }
                        Err(error) => {
                            toast(&app, "error", "Password change failed", &error.message)
                        }
                    }
                });
            });
        }
        "support-compose" => {
            let subject = app.get_support_subject().to_string();
            let message = app.get_support_message().to_string();
            if let Err(error) = validate_support(&subject, &message) {
                toast(app, "error", "Add more detail", &error);
            } else {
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
                    "welcome_grant",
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
            }
            "tx-status" => {
                guard.tx_status = ["", "completed", "failed", "refunded"][index as usize].into();
                guard.tx_page = 1;
            }
            _ => return,
        }
    }
    load_route(app);
}

pub fn configure(app: &AppWindow) {
    // Phase 6C session wiring, registered before boot: refresh-token
    // rotations persist to the OS keyring (access token stays in memory),
    // and a definitive refresh rejection returns the UI to sign-in.
    {
        let api = state().lock().unwrap().api.clone();
        api.set_refresh_persister(|refresh_token| {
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
    app.set_seeded_card_title(dev_strings::SEEDED_CARD_TITLE.into());
    app.set_seeded_demo_line(dev_strings::SEEDED_DEMO_LINE.into());
    app.set_seeded_admin_line(dev_strings::SEEDED_ADMIN_LINE.into());
    app.set_seeded_card_note(dev_strings::SEEDED_CARD_NOTE.into());
    app.set_auth_mode_label(dev_strings::LOCAL_AUTH_LABEL.into());
    app.set_config_error_hint(dev_strings::CONFIG_ERROR_HINT.into());
    app.set_support_note(dev_strings::SUPPORT_LOCAL_NOTE.into());
    app.set_version_fallback(dev_strings::VERSION_FALLBACK.into());
    app.set_renderer_label(
        std::env::var("SLINT_BACKEND")
            .unwrap_or_else(|_| "winit · FemtoVG/OpenGL (software fallback)".into())
            .into(),
    );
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
    app.on_toggle_maximize_window(move || {
        if let Some(app) = weak.upgrade() {
            let maximized = app.window().is_maximized();
            app.window().set_maximized(!maximized);
        }
    });
    let weak = app.as_weak();
    app.on_close_window(move || {
        if let Some(app) = weak.upgrade() {
            let _ = app.window().hide();
        }
    });
}

/// Evidence-only labelled demonstration fixtures for Linux headless
/// screenshots. Never used in normal launch; values are not account data.
/// Compiled out of release builds unless `dev-tools` is enabled, so a
/// production binary cannot present a fake signed-in session.
#[cfg(any(debug_assertions, feature = "dev-tools"))]
pub fn evidence_fixture(app: &AppWindow, route: &str) {
    app.set_booting(false);
    app.set_signed_in(true);
    app.set_connected(true);
    app.set_unread(2);
    app.set_user_name("Demo User".into());
    app.set_user_email("demo@tetherlab.local".into());
    app.set_user_status("active".into());
    app.set_user_tier("Free".into());
    app.set_initials("DU".into());
    app.set_version("0.1.0".into());
    app.set_route(route.into());
    app.set_page_loading(false);
    app.set_welcome_title("Welcome back, Demo".into());
    app.set_demo_data(true);
    app.set_stat_balance("270".into());
    app.set_stat_runs("12".into());
    app.set_stat_volume("18,000".into());
    app.set_stat_account("Free".into());
    app.set_stat_account_detail("Active account".into());
    app.set_activity_rows(model(
        (0..7)
            .map(|i| {
                row(
                    "",
                    &format!("0{} Dec", i + 1),
                    "",
                    "",
                    "",
                    &(i + 1).to_string(),
                    &format_number((i + 1) as f64 * 1000.0),
                    "",
                    false,
                    (i + 1) as f32 / 7.0,
                )
            })
            .collect(),
    ));
    app.set_breakdown_rows(model(vec![
        row(
            "trc20",
            "",
            "5 runs · 6,000 simulated USDT",
            "",
            "TRC20",
            "",
            "",
            "",
            false,
            0.33,
        ),
        row(
            "erc20",
            "",
            "4 runs · 7,000 simulated USDT",
            "",
            "ERC20",
            "",
            "",
            "",
            false,
            0.39,
        ),
        row(
            "bep20",
            "",
            "3 runs · 5,000 simulated USDT",
            "",
            "BEP20",
            "",
            "",
            "",
            false,
            0.28,
        ),
    ]));
    let recent = vec![
        row(
            "1",
            "SIM-DEMO-0001",
            "",
            "completed",
            "TRC20",
            "1,000 simulated USDT",
            "15 Dec 2026, 10:00",
            "",
            false,
            0.0,
        ),
        row(
            "2",
            "SIM-DEMO-0002",
            "",
            "completed",
            "ERC20",
            "5,000 simulated USDT",
            "15 Dec 2026, 09:00",
            "",
            false,
            0.0,
        ),
    ];
    app.set_recent_rows(model(recent.clone()));
    app.set_tx_rows(model(
        recent
            .into_iter()
            .map(|mut r| {
                r.subtitle = "Demonstration package".into();
                r.value = format!("{} · 60 demo credits", r.value).into();
                r
            })
            .collect(),
    ));
    app.set_tx_summary("1–2 of 2".into());
    app.set_announcement_rows(model(vec![row(
        "1",
        "Demonstration data",
        "Labelled demonstration fixture for screenshot evidence only.",
        "",
        "",
        "",
        "15 Dec 2026, 10:00",
        "",
        false,
        0.0,
    )]));
    app.set_support_rows(model(vec![row(
        "1",
        "Demonstration data",
        "Labelled demonstration fixture for screenshot evidence only.",
        "",
        "",
        "",
        "15 Dec 2026, 10:00",
        "",
        false,
        0.0,
    )]));
    app.set_sim_balance("270 demo credits".into());
    let packages = [
        ("TRC20 Starter", "trc20", "1,000", "60"),
        ("TRC20 Pro", "trc20", "5,000", "250"),
        ("ERC20 Starter", "erc20", "1,000", "75"),
        ("ERC20 Pro", "erc20", "5,000", "320"),
        ("BEP20 Starter", "bep20", "1,000", "55"),
        ("BEP20 Pro", "bep20", "5,000", "230"),
    ];
    app.set_product_rows(model(
        packages
            .iter()
            .enumerate()
            .map(|(i, (name, network, amount, cost))| {
                row(
                    &i.to_string(),
                    name,
                    "Fictional local simulation package (demonstration fixture).",
                    "⚡",
                    &network.to_uppercase(),
                    amount,
                    cost,
                    if *cost == "320" {
                        "Insufficient demo credits"
                    } else {
                        "Start simulation"
                    },
                    *cost != "320",
                    0.0,
                )
            })
            .collect(),
    ));
    app.set_sim_summary("1–6 of 6".into());
    app.set_network_rows(model(vec![
        row("trc20", "TRON Shasta", "Standard: TRC20", "Chain ID: — · Broadcast: Unavailable", "TRC20",
            "TRON-provided test token (see server configuration)",
            "TRON provides a test token on Shasta; it is not Tether-issued.", "faucet", true, 0.0),
        row("erc20", "Ethereum Sepolia", "Standard: ERC20", "Chain ID: 11155111 · Broadcast: Unavailable", "ERC20",
            "No official USDT testnet contract",
            "There is no official Tether USDT contract on Sepolia; third-party mocks are not official.", "faucet", true, 0.0),
        row("bep20", "BSC Testnet", "Standard: BEP20", "Chain ID: 97 · Broadcast: Unavailable", "BEP20",
            "No official USDT testnet contract",
            "There is no official Tether USDT contract on BSC testnet; third-party mocks are not official.", "faucet", true, 0.0),
    ]));
    app.set_wallet_balance("270".into());
    app.set_wallet_pending("1".into());
    app.set_wallet_ledger_total("13".into());
    app.set_ledger_rows(model(vec![
        row(
            "1",
            "Welcome grant",
            "",
            "500",
            "welcome grant",
            "+500",
            "15 Dec 2026, 09:00",
            "",
            true,
            0.0,
        ),
        row(
            "2",
            "Simulation spend",
            "",
            "440",
            "simulation spend",
            "-60",
            "15 Dec 2026, 10:00",
            "",
            false,
            0.0,
        ),
    ]));
    app.set_ledger_summary("1–2 of 13".into());
    app.set_request_rows(model(vec![row(
        "1",
        "More practice runs",
        "—",
        "",
        "pending",
        "500 demo credits",
        "15 Dec 2026, 11:00",
        "",
        false,
        0.0,
    )]));
    app.set_plan_rows(model(vec![row(
        "1",
        "Pro Monthly",
        "Software access only (demonstration fixture).",
        "",
        "30 days",
        "5 USDT",
        "",
        "",
        true,
        0.0,
    )]));
    app.set_invoice_rows(model(vec![row(
        "1",
        "INV-DEMO-0001",
        "Pro Monthly · TRC20",
        "Verification: unverified · Expires 15 Dec 2026, 11:30",
        "awaiting payment",
        "5 USDT",
        "15 Dec 2026, 11:00",
        dev_strings::SIMULATE_WEBHOOK_LABEL,
        true,
        0.0,
    )]));
    app.set_invoice_summary("1–1 of 1".into());
    app.set_grant_rows(model(vec![row(
        "1",
        "Welcome grant",
        "",
        "",
        "welcome grant",
        "+500 demo credits",
        "15 Dec 2026, 09:00",
        "",
        true,
        0.0,
    )]));
    app.set_deposit_invoice_rows(model(vec![row(
        "1",
        "INV-DEMO-0001",
        "",
        "awaiting payment",
        "TRC20",
        "5 USDT",
        "—",
        "",
        true,
        0.0,
    )]));
    app.set_notif_rows(model(vec![
        row(
            "1",
            "Simulation completed",
            "1,000 simulated USDT locally. Fictional value only.",
            "",
            "success",
            "",
            "15 Dec 2026, 10:00",
            "",
            true,
            0.0,
        ),
        row(
            "2",
            "Welcome to TETHERLAB",
            "Demo credits are fictional and nonredeemable.",
            "",
            "info",
            "",
            "15 Dec 2026, 09:00",
            "",
            true,
            0.0,
        ),
    ]));
    app.set_notif_unread_page(2);
    app.set_notif_summary("1–2 of 2".into());
    apply_docs(app);
    app.set_settings_name("Demo User".into());
    app.set_settings_badges(
        format!(
            "active · Email not verified · {} · Free plan",
            dev_strings::LOCAL_AUTH_LABEL
        )
        .into(),
    );
    apply_palette(app);
}
