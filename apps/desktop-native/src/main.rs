#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;

use std::env;
use std::path::PathBuf;
use std::time::Duration;

use slint::{ComponentHandle, PlatformError};

slint::include_modules!();

#[cfg(target_os = "linux")]
mod headless {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::Instant;

    use slint::platform::software_renderer::{
        MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
    };
    use slint::platform::{EventLoopProxy, Platform, WindowAdapter};
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::Mutex;

    enum LoopMsg {
        Invoke(Box<dyn FnOnce() + Send>),
        Quit,
    }
    struct HeadlessProxy {
        sender: Sender<LoopMsg>,
    }
    impl EventLoopProxy for HeadlessProxy {
        fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
            self.sender
                .send(LoopMsg::Quit)
                .map_err(|_| slint::EventLoopError::NoEventLoopProvider)
        }
        fn invoke_from_event_loop(
            &self,
            event: Box<dyn FnOnce() + Send>,
        ) -> Result<(), slint::EventLoopError> {
            self.sender
                .send(LoopMsg::Invoke(event))
                .map_err(|_| slint::EventLoopError::NoEventLoopProvider)
        }
    }

    thread_local! {
        static WINDOW: RefCell<Option<Rc<MinimalSoftwareWindow>>> = const { RefCell::new(None) };
    }
    struct HeadlessPlatform {
        window: Rc<MinimalSoftwareWindow>,
        start: Instant,
        sender: Sender<LoopMsg>,
        receiver: Mutex<Receiver<LoopMsg>>,
    }
    impl Platform for HeadlessPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.window.clone())
        }
        fn duration_since_start(&self) -> std::time::Duration {
            self.start.elapsed()
        }
        fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
            Some(Box::new(HeadlessProxy {
                sender: self.sender.clone(),
            }))
        }
        fn run_event_loop(&self) -> Result<(), slint::PlatformError> {
            // Minimal loop for headless evidence runs: process cross-thread
            // invokes (async API completions) and timers until quit.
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
    pub fn init(width: u32, height: u32) {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        window.set_size(slint::PhysicalSize::new(width, height));
        WINDOW.with(|slot| *slot.borrow_mut() = Some(window.clone()));
        let (sender, receiver) = channel();
        slint::platform::set_platform(Box::new(HeadlessPlatform {
            window,
            start: Instant::now(),
            sender,
            receiver: Mutex::new(receiver),
        }))
        .expect("headless platform");
    }
    pub fn render_png(
        path: &PathBuf,
        width: u32,
        height: u32,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let window = WINDOW
            .with(|slot| slot.borrow().clone())
            .ok_or("headless window missing")?;
        window.set_size(slint::PhysicalSize::new(width, height));
        slint::platform::update_timers_and_animations();
        let mut buffer = vec![PremultipliedRgbaColor::default(); (width * height) as usize];
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, width as usize);
        });
        let mut pixels = Vec::with_capacity(buffer.len() * 4);
        for px in &buffer {
            pixels.extend_from_slice(&[px.red, px.green, px.blue, px.alpha]);
        }
        let file = std::fs::File::create(path)?;
        let writer = std::io::BufWriter::new(file);
        let mut encoder = png::Encoder::new(writer, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut png_writer = encoder.write_header()?;
        png_writer.write_image_data(&pixels)?;
        png_writer.finish()?;
        Ok(())
    }
}

fn arg_value(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == name)
        .and_then(|index| args.get(index + 1).cloned())
}

fn save_snapshot(app: &AppWindow, path: &PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    app.show()?;
    std::thread::sleep(Duration::from_millis(350));
    let snapshot = app.window().take_snapshot()?;
    let width = snapshot.size().width;
    let height = snapshot.size().height;
    let pixels = snapshot.as_bytes().to_vec();
    let file = std::fs::File::create(path)?;
    let writer = std::io::BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png_writer = encoder.write_header()?;
    png_writer.write_image_data(&pixels)?;
    png_writer.finish()?;
    let _ = app.window().hide();
    Ok(())
}

/// Ask DWM for rounded window corners + borderless light exterior frame
/// (Windows 11 "covered edge" look, no black surround,
/// ~8px radius, matching modern Windows apps). Returns true once the
/// preference was set on our own top-level window. No-op failure on
/// Windows 10 / older DWM, which keeps square corners. Does not affect
/// dragging, minimize/close, or the update banner.
#[cfg(target_os = "windows")]
fn apply_rounded_corners(dark: bool) -> bool {
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};

    let title: Vec<u16> = "TETHERLAB\0".encode_utf16().collect();
    // SAFETY: FindWindowW with a null class and a NUL-terminated title;
    // the returned handle is validated against our own process id
    // before use, and DwmSetWindowAttribute only reads the 4-byte
    // preference value passed by pointer.
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if hwnd.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != GetCurrentProcessId() {
            return false;
        }
        let preference = DWMWCP_ROUND;
        let rounded = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &preference as *const _ as *const core::ffi::c_void,
            std::mem::size_of_val(&preference) as u32,
        ) >= 0;
        // Exterior frame (owner 2026-12-19): no black border/shadow frame
        // surrounding the window. DWMWA_BORDER_COLOR = DWMWA_COLOR_NONE
        // removes the visible border line entirely; caption colour is set
        // to the light app background (#f8fafc, COLORREF 0x00FCFAF8) so any
        // DWM-drawn frame strip blends with the UI instead of reading as a
        // black surround; visible frame border thickness forced to 0.
        // Attribute ids: BORDER_COLOR 34, CAPTION_COLOR 35, TEXT_COLOR 36,
        // VISIBLE_FRAME_BORDER_THICKNESS 37 (DWMWINDOWATTRIBUTE).
        // Caption blends with current theme background (white #f8fafc /
        // dark #090d16); border stays NONE + thickness 0 in both themes,
        // so no black exterior frame ever surrounds the window.
        for (attribute, value) in [
            (34u32, 0xFFFF_FFFEu32), // DWMWA_COLOR_NONE
            (35u32, if dark { 0x0016_0D09u32 } else { 0x00FC_FAF8u32 }),
            (36u32, if dark { 0x00FC_FAF8u32 } else { 0x002A_170Fu32 }),
            (37u32, 0u32), // no visible frame border thickness
        ] {
            DwmSetWindowAttribute(
                hwnd,
                attribute,
                &value as *const _ as *const core::ffi::c_void,
                std::mem::size_of_val(&value) as u32,
            );
        }
        rounded
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();
    let width: u32 = arg_value(&args, "--width")
        .and_then(|value| value.parse().ok())
        .unwrap_or(1024);
    let height: u32 = arg_value(&args, "--height")
        .and_then(|value| value.parse().ok())
        .unwrap_or(640);

    #[cfg(target_os = "linux")]
    let headless = env::var_os("TETHERLAB_HEADLESS").is_some();
    #[cfg(target_os = "linux")]
    if headless {
        headless::init(width, height);
    }

    let app = AppWindow::new()?;
    app::configure(&app);
    // Forced colour scheme is development-only:
    // compiled out of release builds unless the `dev-tools` feature is on,
    #[cfg(any(debug_assertions, feature = "dev-tools"))]
    {
        if args.iter().any(|arg| arg == "--dark") {
            app.global::<Theme>().set_forced_scheme(1);
        }
        if args.iter().any(|arg| arg == "--light") {
            app.global::<Theme>().set_forced_scheme(0);
        }
    }
    app.window()
        .set_size(slint::LogicalSize::new(width as f32, height as f32));

    #[cfg(any(debug_assertions, feature = "dev-tools"))]
    let evidence_auth = args.iter().any(|arg| arg == "--evidence-auth");
    #[cfg(not(any(debug_assertions, feature = "dev-tools")))]
    let evidence_auth = false;
    #[cfg(any(debug_assertions, feature = "dev-tools"))]
    let evidence_login = args.iter().any(|arg| arg == "--evidence-login");
    #[cfg(not(any(debug_assertions, feature = "dev-tools")))]
    let evidence_login = false;
    #[cfg(any(debug_assertions, feature = "dev-tools"))]
    let evidence_drawer = args.iter().any(|arg| arg == "--evidence-drawer");
    #[cfg(not(any(debug_assertions, feature = "dev-tools")))]
    let evidence_drawer = false;
    let evidence_overview = {
        #[cfg(any(debug_assertions, feature = "dev-tools"))]
        { args.iter().any(|arg| arg == "--evidence-overview") }
        #[cfg(not(any(debug_assertions, feature = "dev-tools")))]
        { false }
    };
    let evidence_add = {
        #[cfg(any(debug_assertions, feature = "dev-tools"))]
        { args.iter().any(|arg| arg == "--evidence-add-usdt") }
        #[cfg(not(any(debug_assertions, feature = "dev-tools")))]
        { false }
    };
    if evidence_add {
        app.set_booting(false); app.set_signed_in(true); app.set_connected(true);
        app.set_user_name("Evidence User".into()); app.set_user_email("evidence@example.com".into());
        app.set_credit_open(true); app.set_credit_amount("100".into());
        app.set_credit_wallet_network("TRC20".into());
        app.set_credit_wallet_address("TPlaceholderWalletAddressForEvidenceOnly123".into());
    } else if evidence_overview {
        // Dev-only: signed-in overview with zero data, screenshot evidence.
        app.set_booting(false);
        app.set_signed_in(true);
        app.set_connected(true);
        app.set_user_name("Evidence User".into());
        app.set_user_email("evidence@example.com".into());
        app.set_stat_balance("0 credits".into());
        app.set_stat_runs("0".into());
        app.set_stat_volume("0".into());
    } else if evidence_drawer {
        // Dev-only: signed-in shell with navigation drawer open, for
        // screenshot evidence that all 11 options fit/scroll at 640px.
        app.set_booting(false);
        app.set_signed_in(true);
        app.set_connected(true);
        app.set_user_name("Evidence User".into());
        app.set_user_email("evidence@example.com".into());
        app.set_mobile_open(true);
    } else if evidence_auth {
        app.set_booting(false);
        app.set_signed_in(false);
        #[cfg(any(debug_assertions, feature = "dev-tools"))]
        if args.iter().any(|arg| arg == "--evidence-copy-popup") {
            app.set_auth_busy(true);
            app.set_auth_copy_popup(true);
            app.set_auth_notice(
                "Copy the login link, paste it in any browser, and sign in with Google.".into(),
            );
        }
    } else if evidence_login {
        #[cfg(any(debug_assertions, feature = "dev-tools"))]
        app::evidence_login(
            &app,
            &env::var("TETHERLAB_EVIDENCE_EMAIL").unwrap_or_default(),
            &env::var("TETHERLAB_EVIDENCE_PASSWORD").unwrap_or_default(),
        );
    } else {
        app::boot(&app);
    }

    if let Some(path) = arg_value(&args, "--snapshot").map(PathBuf::from) {
        #[cfg(target_os = "linux")]
        if headless {
            app.show()?;
            if evidence_login {
                // Run the event loop briefly so the real sign-in + first
                // page load complete, then render and quit.
                let timer = slint::Timer::default();
                let path2 = path.clone();
                timer.start(
                    slint::TimerMode::SingleShot,
                    Duration::from_secs(6),
                    move || {
                        let _ = headless::render_png(&path2, width, height);
                        let _ = slint::quit_event_loop();
                    },
                );
                app.run()?;
                return Ok(());
            }
            slint::platform::update_timers_and_animations();
            return headless::render_png(&path, width, height);
        }
        save_snapshot(&app, &path)?;
        return Ok(());
    }

    // Rounded ("covered") window corners on Windows 11 via DWM corner
    // preference. The HWND only exists once the event loop shows the
    // window, so retry briefly from a timer; failure is non-fatal
    // (Windows 10 keeps square corners).
    #[cfg(target_os = "windows")]
    {
        let attempts = std::rc::Rc::new(std::cell::Cell::new(0u32));
        let applied_dark = std::rc::Rc::new(std::cell::Cell::new(None::<bool>));
        let weak = app.as_weak();
        let timer = slint::Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(1000),
            move || {
                let Some(app) = weak.upgrade() else { return };
                let dark = app.global::<Theme>().get_dark();
                if applied_dark.get() == Some(dark) {
                    return;
                }
                attempts.set(attempts.get() + 1);
                if apply_rounded_corners(dark) || attempts.get() >= 50 {
                    applied_dark.set(Some(dark));
                    attempts.set(0);
                }
            },
        );
        std::mem::forget(timer);
    }

    app.run()
        .map_err(|error: PlatformError| Box::<dyn std::error::Error>::from(error.to_string()))
}
