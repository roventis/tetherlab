//! Host-only evidence renderer: renders the Android UI (portrait
//! 412x915) to PNG with the Slint software renderer, same headless
//! approach as the desktop evidence tooling. Sample rows are evidence
//! fixtures only, never shipped data.
//! Usage: tetherlab-android-evidence <screen> <dark:0|1> <out.png>
//!   screen: splash | login | overview | usdt | buy-confirm | wallet |
//!           send | send-confirm | credit-request | history-deposit |
//!           history-usdt |
//!           subscription | notifications | messages | more |
//!           settings | update
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;
use std::time::Instant;

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{EventLoopProxy, Platform, WindowAdapter};
use slint::{ComponentHandle, Global, Model, ModelRc, VecModel};
use tetherlab_android::{AppWindow, RowData, Theme};

enum LoopMsg { Invoke(Box<dyn FnOnce() + Send>), Quit }
struct Proxy { sender: Sender<LoopMsg> }
impl EventLoopProxy for Proxy {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        self.sender.send(LoopMsg::Quit).map_err(|_| slint::EventLoopError::NoEventLoopProvider)
    }
    fn invoke_from_event_loop(&self, f: Box<dyn FnOnce() + Send>) -> Result<(), slint::EventLoopError> {
        self.sender.send(LoopMsg::Invoke(f)).map_err(|_| slint::EventLoopError::NoEventLoopProvider)
    }
}
thread_local! {
    static WINDOW: RefCell<Option<Rc<MinimalSoftwareWindow>>> = const { RefCell::new(None) };
}
struct Headless {
    window: Rc<MinimalSoftwareWindow>,
    start: Instant,
    sender: Sender<LoopMsg>,
    receiver: Mutex<Receiver<LoopMsg>>,
}
impl Platform for Headless {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.window.clone())
    }
    fn duration_since_start(&self) -> std::time::Duration { self.start.elapsed() }
    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(Proxy { sender: self.sender.clone() }))
    }
    fn run_event_loop(&self) -> Result<(), slint::PlatformError> {
        let receiver = self.receiver.lock().unwrap();
        loop {
            slint::platform::update_timers_and_animations();
            match receiver.recv_timeout(std::time::Duration::from_millis(10)) {
                Ok(LoopMsg::Invoke(f)) => f(),
                Ok(LoopMsg::Quit) => return Ok(()),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
    }
}

fn row(title: &str, subtitle: &str, meta: &str, badge: &str, value: &str) -> RowData {
    RowData {
        id: title.into(), title: title.into(), subtitle: subtitle.into(), meta: meta.into(),
        badge: badge.into(), value: value.into(), detail: "".into(),
        price_90: "".into(), price_180: "".into(), duration: 90, flag: false,
        amount: "".into(), network: "".into(), balance_label: "".into(), affordable: false,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let screen = args.get(1).map(String::as_str).unwrap_or("login");
    let dark = true; // Android dark theme only; arg kept for CLI compat
    let _ = args.get(2);
    let out = PathBuf::from(args.get(3).cloned().unwrap_or_else(|| "evidence.png".into()));
    // Optional: <width> <height> <safe-top> <safe-bottom> (logical dp)
    // to prove layout + safe-area clearance on small/large phones.
    let num = |i: usize, d: u32| args.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let (w, h) = (num(4, 412), num(5, 915));
    let (safe_top, safe_bottom) = (num(6, 0), num(7, 0));

    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    window.set_size(slint::PhysicalSize::new(w, h));
    WINDOW.with(|s| *s.borrow_mut() = Some(window.clone()));
    let (sender, receiver) = channel();
    slint::platform::set_platform(Box::new(Headless {
        window, start: Instant::now(), sender, receiver: Mutex::new(receiver),
    })).expect("headless platform");

    let app = AppWindow::new().expect("app window");
    app.set_safe_top(safe_top as f32);
    app.set_safe_bottom(safe_bottom as f32);
    Theme::get(&app).set_user_dark(dark);
    app.set_connected(true);
    // Shared signed-in fixture for every app page.
    let signed_in = |app: &AppWindow, route: &str| {
        app.set_screen("app".into());
        app.set_route(route.into());
        app.set_user_name("Prajwal C".into());
        app.set_user_email("roventistechnologies@gmail.com".into());
        app.set_settings_name("Prajwal C".into());
        app.set_balance("500".into());
        app.set_initials("PC".into());
        // Sample placeholder avatar (not a real photo) proves the
        // Google profile-photo circle crop in evidence renders.
        if let Ok(img) = slint::Image::load_from_path(std::path::Path::new(
            "docs/screenshots/avatar-sample-v0.1.41.png")) {
            app.set_avatar_image(img);
            app.set_avatar_loaded(true);
        }
        app.set_stat_runs("3".into());
        app.set_stat_usdt("103,000".into());
        // v0.1.45 evidence holdings/transfers (render path only).
        let holding = |network: &str, amount: &str, orders: &str| {
            let mut r = row(network, orders, "", "F", "");
            r.amount = amount.into();
            r.network = network.into();
            r
        };
        app.set_holdings(ModelRc::new(VecModel::from(vec![
            holding("TRC20", "3,000", "1 order"),
            holding("BEP20", "100,000", "2 orders"),
        ])));
        app.set_transfers(ModelRc::new(VecModel::from(vec![
            row("Sent to Aman", "aman@example.com · F USDT · TRC20",
                "24 Dec", "Completed", "-100 USDT"),
            row("Received from Bhuvan", "bhuvan@example.com · Buying balance",
                "23 Dec", "Completed", "+50 USDT"),
        ])));
    };
    let products = || {
        let mk = |title: &str, amount: &str, network: &str, p90: &str, p180: &str,
                  duration: i32, balance_label: &str, affordable: bool| {
            let mut p = row(title, &format!("{amount} USDT · {network}"), "", "F", "");
            p.detail = "F USDT package, fictional in-app value.".into();
            p.price_90 = p90.into(); p.price_180 = p180.into();
            p.duration = duration; p.amount = amount.into();
            p.network = network.into(); p.balance_label = balance_label.into();
            p.affordable = affordable;
            p
        };
        ModelRc::new(VecModel::from(vec![
            mk("FLASH USDT", "3,000", "TRC20", "60", "100", 90, "", true),
            mk("FLASH USDT", "100,000", "BEP20", "440", "700", 90, "", true),
            mk("FLASH USDT PRO", "10,000", "ERC20", "150", "260", 90, "", true),
            mk("FLASH USDT", "5,000", "TRC20", "90", "150", 90, "", true),
            mk("FLASH USDT MAX", "50,000", "BEP20", "260", "440", 90, "", true),
            mk("FLASH USDT", "1,000", "ERC20", "40", "70", 90, "", true),
        ]))
    };
    match screen {
        "splash" => app.set_screen("splash".into()),
        "login" | "register" => {
            // Google-only login; legacy register route shows same page.
            app.set_screen("login".into());
            app.set_remember(true);
        }
        "settings" | "update" => {
            signed_in(&app, "settings");
            if screen == "update" {
                app.set_update_open(true);
                app.set_update_version("0.1.46".into());
                app.set_update_notes("Professional design on every page\nSmoother scrolling\nClearer status and empty states".into());
                app.set_update_state("available".into());
            } else {
                app.set_update_state("uptodate".into());
            }
        }
        "overview" => {
            signed_in(&app, "overview");
            app.set_rows(ModelRc::new(VecModel::from(vec![
                row("FLASH USDT", "1,000 USDT · 90 days", "22 Dec", "Pending", "-40 USDT"),
                row("FLASH USDT", "1,000 USDT · 90 days", "21 Dec", "Completed", "-40 USDT"),
            ])));
            app.set_products(products());
        }
        "usdt" | "usdt180" | "usdt-trc20" | "buy-confirm" => {
            signed_in(&app, "usdt");
            app.set_products(products());
            app.set_networks(ModelRc::new(VecModel::from(vec![
                slint::SharedString::from("TRC20"),
                slint::SharedString::from("BEP20"),
                slint::SharedString::from("ERC20"),
            ])));
            app.set_product_count("6 packages".into());
            if screen == "usdt-trc20" {
                app.set_selected_network("TRC20".into());
                let items: Vec<RowData> = products().iter()
                    .filter(|p| p.network.as_str() == "TRC20").collect();
                app.set_product_count(
                    format!("{} packages", items.len()).into());
                app.set_products(ModelRc::new(VecModel::from(items)));
            }
            if screen == "usdt180" {
                // Global 180-day state incl. one insufficient mini card.
                app.set_selected_duration(180);
                let mut items: Vec<RowData> = products().iter().collect();
                for (i, p) in items.iter_mut().enumerate() {
                    p.duration = 180;
                    if i == 1 { p.affordable = false;
                        p.balance_label = "Need 200 more".into(); }
                }
                app.set_products(ModelRc::new(VecModel::from(items)));
            }
            if screen == "buy-confirm" {
                app.set_confirm_open(true);
                app.set_confirm_title("Buy FLASH USDT?".into());
                app.set_confirm_body("3,000 USDT · TRC20 · 90 days\nPrice: 60 USDT\nBuying balance: 500 → 440 USDT".into());
            }
        }
        "wallet" | "credit-request" => {
            signed_in(&app, "wallet");
            app.set_payment_wallet("TPlaceholderWalletAddressForEvidenceOnly123 (TRC20)".into());
            app.set_credit_amount("10".into());
            if screen == "credit-request" {
                app.set_credit_tx("evidence-transaction-id-placeholder".into());
            }
            app.set_rows(ModelRc::new(VecModel::from(vec![
                row("10 USDT", "Add USDT (Android)", "23 Dec 2026", "Pending", ""),
                row("500 USDT", "Add USDT (Android)", "21 Dec 2026", "Approved", ""),
            ])));
        }
        "send" | "send-confirm" => {
            signed_in(&app, "send");
            app.set_send_source("holding".into());
            app.set_send_network("TRC20".into());
            app.set_send_email("aman@example.com".into());
            app.set_send_amount("100".into());
            app.set_send_receiver_name("Aman".into());
            app.set_send_receiver_state("found".into());
            app.set_send_available("Available: 3,000 USDT · TRC20".into());
            if screen == "send-confirm" {
                app.set_send_step("confirm".into());
                app.set_send_source_label("F USDT · TRC20".into());
                app.set_send_after_label("2,900 USDT".into());
            }
        }
        "history-deposit" | "transactions" => {
            signed_in(&app, "transactions");
            app.set_tx_tab("deposit".into());
            app.set_rows(ModelRc::new(VecModel::from(vec![
                row("Add USDT (Android)", "Buying balance after: 510 USDT", "23 Dec 2026", "Pending", "+10 USDT"),
                row("Add USDT (Android)", "Buying balance after: 500 USDT", "21 Dec 2026", "Approved", "+500 USDT"),
                row("Admin adjustment", "Buying balance after: 100 USDT", "20 Dec 2026", "Completed", "+100 USDT"),
            ])));
        }
        "history-usdt" => {
            signed_in(&app, "transactions");
            app.set_tx_tab("usdt".into());
            app.set_rows(ModelRc::new(VecModel::from(vec![
                row("FLASH USDT", "3,000 USDT · TRC20 · 90 days", "23 Dec 2026", "Pending", "-60 USDT"),
                row("FLASH USDT", "1,000 USDT · BEP20 · 180 days", "21 Dec 2026", "Completed", "-40 USDT"),
                row("FLASH USDT PRO", "10,000 USDT · ERC20 · 90 days", "20 Dec 2026", "Refunded", "-150 USDT"),
            ])));
        }
        "subscription" => {
            signed_in(&app, "subscription");
            let mut pro = row("Pro", "30 days · priority support", "", "Popular", "100");
            pro.detail = "Fictional in-app plan. Paid from buying balance only.".into();
            pro.flag = true;
            let mut free = row("Free", "Basic access · renews never", "", "Current", "0");
            free.detail = "Basic access with fictional USDT.".into();
            app.set_rows(ModelRc::new(VecModel::from(vec![free, pro])));
        }
        "notifications" => {
            signed_in(&app, "notifications");
            app.set_rows(ModelRc::new(VecModel::from(vec![
                row("Order pending", "FLASH USDT order is waiting for admin review.", "23 Dec 2026", "New", ""),
                row("USDT approved", "500 USDT was added to your buying balance.", "21 Dec 2026", "", ""),
                row("Welcome to TETHERLAB", "F USDT is fictional in-app value.", "20 Dec 2026", "", ""),
            ])));
        }
        "messages" | "support" => {
            signed_in(&app, "messages");
            let mut admin = row("TETHERLAB team", "Hello! How can we help you today?", "23 Dec 2026", "", "");
            admin.flag = true;
            app.set_rows(ModelRc::new(VecModel::from(vec![
                admin,
                row("You", "I need help with my Add USDT request.", "23 Dec 2026", "", ""),
            ])));
            app.set_message_input("".into());
        }
        "more" => {
            signed_in(&app, "more");
        }
        _ => {
            app.set_screen("login".into());
            app.set_remember(true);
        }
    }
    app.show().expect("show");
    slint::platform::update_timers_and_animations();
    let win = WINDOW.with(|s| s.borrow().clone()).unwrap();
    win.set_size(slint::PhysicalSize::new(w, h));
    let mut buffer = vec![PremultipliedRgbaColor::default(); (w * h) as usize];
    win.draw_if_needed(|r| { r.render(&mut buffer, w as usize); });
    let mut pixels = Vec::with_capacity(buffer.len() * 4);
    for px in &buffer { pixels.extend_from_slice(&[px.red, px.green, px.blue, px.alpha]); }
    let file = std::fs::File::create(&out).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&pixels).unwrap();
    println!("wrote {}", out.display());
}
