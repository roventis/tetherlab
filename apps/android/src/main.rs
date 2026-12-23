//! Host-only evidence renderer: renders the Android UI (portrait
//! 412x915) to PNG with the Slint software renderer, same headless
//! approach as the desktop evidence tooling. Sample rows are evidence
//! fixtures only, never shipped data.
//! Usage: tetherlab-android-evidence <screen> <dark:0|1> <out.png>
//!   screen: splash | login | overview | usdt | wallet | settings | update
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
use slint::{ComponentHandle, Global, ModelRc, VecModel};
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
        amount: "".into(), network: "".into(), after: "".into(),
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
    match screen {
        "splash" => app.set_screen("splash".into()),
        "register" => { app.set_screen("register".into()); app.set_remember(true); }
        "settings" | "update" => {
            app.set_screen("app".into());
            app.set_route("settings".into());
            app.set_user_name("Prajwal C".into());
            app.set_user_email("roventistechnologies@gmail.com".into());
            app.set_settings_name("Prajwal C".into());
            if screen == "update" {
                app.set_update_open(true);
                app.set_update_version("0.1.37".into());
                app.set_update_notes("Play Store style design\nPill chips and list rows\nDark theme only".into());
                app.set_update_state("available".into());
            } else {
                app.set_update_state("uptodate".into());
            }
        }
        "overview" | "usdt" | "wallet" | "transactions" | "more" => {
            app.set_screen("app".into());
            app.set_route(screen.into());
            app.set_user_name("Prajwal C".into());
            app.set_user_email("roventistechnologies@gmail.com".into());
            app.set_balance("500".into());
            app.set_stat_runs("3".into());
            app.set_stat_usdt("3,000".into());
            app.set_rows(ModelRc::new(VecModel::from(vec![
                row("FLASH USDT", "1,000 USDT · 90 days", "22 Dec 2026", "Pending", "-40 cr"),
                row("FLASH USDT", "1,000 USDT · 90 days", "21 Dec 2026", "Completed", "-40 cr"),
            ])));
            let mk = |title: &str, amount: &str, network: &str, p90: &str, p180: &str,
                      duration: i32, after: &str| {
                let mut p = row(title, &format!("{amount} USDT · {network}"), "", "F", "");
                p.detail = "F USDT package, fictional in-app value.".into();
                p.price_90 = p90.into(); p.price_180 = p180.into();
                p.duration = duration; p.amount = amount.into();
                p.network = network.into(); p.after = after.into();
                p
            };
            app.set_products(ModelRc::new(VecModel::from(vec![
                mk("FLASH USDT", "3,000", "TRC20", "60", "100", 90, "440"),
                mk("FLASH USDT", "100,000", "BEP20", "440", "700", 180, "-200"),
                mk("FLASH USDT PRO", "10,000", "ERC20", "150", "260", 90, "350"),
            ])));
            app.set_payment_wallet("TPlaceholderWalletAddressForEvidenceOnly123 (TRC20)".into());
            app.set_credit_amount("10".into());
        }
        _ => {
            app.set_screen("login".into());
            app.set_login_email("roventistechnologies@gmail.com".into());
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
