#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::env;
use std::path::PathBuf;
use std::time::Duration;

use slint::{ComponentHandle, PlatformError, SharedString};

slint::include_modules!();

#[derive(Debug, Clone, PartialEq, Eq)]
enum ValidationError {
    UnsupportedNetwork,
    InvalidAmount,
    AmountOutOfRange,
    MissingRecipient,
    NotAcknowledged,
}

impl ValidationError {
    fn message(&self) -> &'static str {
        match self {
            Self::UnsupportedNetwork => "Choose TRC20, ERC20, or BEP20.",
            Self::InvalidAmount => "Enter a whole simulated amount, for example 1000.",
            Self::AmountOutOfRange => "Simulated amount must be between 1 and 100,000.",
            Self::MissingRecipient => "Enter a recipient label for this practice simulation.",
            Self::NotAcknowledged => {
                "Confirm that the simulated USDT is fictional and nonredeemable."
            }
        }
    }
}

fn validate_simulation(
    network: &str,
    amount: &str,
    recipient_label: &str,
    acknowledged: bool,
) -> Result<String, ValidationError> {
    if !matches!(network, "TRC20" | "ERC20" | "BEP20") {
        return Err(ValidationError::UnsupportedNetwork);
    }
    let parsed = amount
        .trim()
        .replace(',', "")
        .parse::<u64>()
        .map_err(|_| ValidationError::InvalidAmount)?;
    if !(1..=100_000).contains(&parsed) {
        return Err(ValidationError::AmountOutOfRange);
    }
    if recipient_label.trim().is_empty() {
        return Err(ValidationError::MissingRecipient);
    }
    if !acknowledged {
        return Err(ValidationError::NotAcknowledged);
    }
    Ok(format!(
        "Valid prototype input: {parsed} simulated USDT on {network} for {}. No transaction was created or broadcast.",
        recipient_label.trim()
    ))
}

fn renderer_label() -> String {
    env::var("SLINT_BACKEND").unwrap_or_else(|_| "auto (winit)".to_owned())
}

fn summary_text(app: &AppWindow) -> String {
    format!(
        "TETHERLAB native renderer prototype\nNetwork: {}\nSimulated amount: {}\nRecipient label: {}\nSimulated USDT and demo credits are fictional and nonredeemable.",
        app.get_network(),
        app.get_amount(),
        app.get_recipient_label()
    )
}

fn configure(app: &AppWindow) {
    app.set_renderer_label(SharedString::from(renderer_label()));
    app.set_scale_label(SharedString::from(format!(
        "scale: {:.2}",
        app.window().scale_factor()
    )));

    app.on_validate_form(|network, amount, recipient, acknowledged| {
        SharedString::from(
            validate_simulation(&network, &amount, &recipient, acknowledged)
                .unwrap_or_else(|error| error.message().to_owned()),
        )
    });

    let weak = app.as_weak();
    app.on_copy_summary(move || {
        if let Some(app) = weak.upgrade() {
            let text = summary_text(&app);
            let result = arboard::Clipboard::new()
                .and_then(|mut clipboard| clipboard.set_text(text));
            app.set_status(SharedString::from(match result {
                Ok(()) => "Summary copied to the native clipboard".to_owned(),
                Err(error) => format!("Clipboard unavailable: {error}"),
            }));
        }
    });

    let weak = app.as_weak();
    app.on_show_native_dialog(move || {
        if let Some(app) = weak.upgrade() {
            // rfd uses the operating system's native message dialog where
            // supported. It is deliberately not an HTML/browser dialog.
            rfd::MessageDialog::new()
                .set_title("TETHERLAB native prototype")
                .set_description(
                    "This is an isolated Phase 5A feasibility prototype. Simulated USDT and demo credits are fictional and nonredeemable.",
                )
                .set_level(rfd::MessageLevel::Info)
                .show();
            app.set_status(SharedString::from("Native dialog shown"));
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

// Linux-only offscreen evidence renderer. The Windows build always uses the
// winit backend; this code path exists so screenshots can be captured with
// Slint's own software renderer where no display server libraries exist.
#[cfg(target_os = "linux")]
mod headless {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::Instant;

    use slint::platform::software_renderer::{
        MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
    };
    use slint::platform::{Platform, WindowAdapter};

    thread_local! {
        static WINDOW: RefCell<Option<Rc<MinimalSoftwareWindow>>> = const { RefCell::new(None) };
    }

    struct HeadlessPlatform {
        window: Rc<MinimalSoftwareWindow>,
        start: Instant,
    }

    impl Platform for HeadlessPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.window.clone())
        }
        fn duration_since_start(&self) -> std::time::Duration {
            self.start.elapsed()
        }
    }

    pub fn init(width: u32, height: u32) {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        window.set_size(slint::PhysicalSize::new(width, height));
        WINDOW.with(|slot| *slot.borrow_mut() = Some(window.clone()));
        slint::platform::set_platform(Box::new(HeadlessPlatform {
            window,
            start: Instant::now(),
        }))
        .expect("headless platform");
    }

    pub fn render_png(path: &PathBuf, width: u32, height: u32) -> Result<(), Box<dyn std::error::Error>> {
        let window = WINDOW.with(|slot| slot.borrow().clone()).ok_or("headless window missing")?;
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

fn save_snapshot(app: &AppWindow, path: &PathBuf) -> Result<(), Box<dyn std::error::Error>> {
    app.show()?;
    // Give the platform/renderer a short opportunity to lay out and paint.
    // This mode is evidence tooling only; normal launches do not sleep.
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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Linux evidence mode: offscreen software rendering for screenshots.
    // The Windows build always uses the winit backend.
    #[cfg(target_os = "linux")]
    let headless = env::var_os("TETHERLAB_HEADLESS").is_some();
    #[cfg(target_os = "linux")]
    if headless {
        headless::init(1280, 800);
    }
    let app = AppWindow::new()?;
    configure(&app);

    let args: Vec<String> = env::args().collect();
    if let Some(index) = args.iter().position(|arg| arg == "--page") {
        if let Some(value) = args.get(index + 1).and_then(|value| value.parse::<i32>().ok()) {
            if (0..=10).contains(&value) {
                app.set_page(value);
            }
        }
    }
    if args.iter().any(|arg| arg == "--dark") {
        app.global::<Theme>().set_forced_scheme(1);
    }
    if args.iter().any(|arg| arg == "--light") {
        app.global::<Theme>().set_forced_scheme(0);
    }
    if let Some(index) = args.iter().position(|arg| arg == "--width") {
        if let Some(value) = args.get(index + 1).and_then(|value| value.parse::<f32>().ok()) {
            let height = app.window().size().height as f32 / app.window().scale_factor();
            app.window().set_size(slint::LogicalSize::new(value, height));
        }
    }
    if args.iter().any(|arg| arg == "--acknowledged") {
        app.set_acknowledged(true);
    }
    if let Some(index) = args.iter().position(|arg| arg == "--snapshot") {
        let path = args
            .get(index + 1)
            .map(PathBuf::from)
            .ok_or("--snapshot requires an output path")?;
        #[cfg(target_os = "linux")]
        if headless {
            app.show()?;
            slint::platform::update_timers_and_animations();
            return headless::render_png(&path, 1280, 800);
        }
        save_snapshot(&app, &path)?;
        return Ok(());
    }

    app.run().map_err(|error: PlatformError| Box::<dyn std::error::Error>::from(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_simulation_is_explicitly_fictional() {
        let result = validate_simulation("TRC20", "1,000", "Practice recipient", true)
            .expect("valid fixture");
        assert!(result.contains("simulated USDT"));
        assert!(result.contains("No transaction was created or broadcast"));
    }

    #[test]
    fn invalid_network_is_rejected() {
        assert_eq!(
            validate_simulation("BTC", "1000", "Practice", true),
            Err(ValidationError::UnsupportedNetwork)
        );
    }

    #[test]
    fn invalid_amount_is_rejected() {
        assert_eq!(
            validate_simulation("ERC20", "ten", "Practice", true),
            Err(ValidationError::InvalidAmount)
        );
        assert_eq!(
            validate_simulation("ERC20", "0", "Practice", true),
            Err(ValidationError::AmountOutOfRange)
        );
    }

    #[test]
    fn recipient_and_acknowledgement_are_required() {
        assert_eq!(
            validate_simulation("BEP20", "1000", " ", true),
            Err(ValidationError::MissingRecipient)
        );
        assert_eq!(
            validate_simulation("BEP20", "1000", "Practice", false),
            Err(ValidationError::NotAcknowledged)
        );
    }
}
