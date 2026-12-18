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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();
    let width: u32 = arg_value(&args, "--width")
        .and_then(|value| value.parse().ok())
        .unwrap_or(1280);
    let height: u32 = arg_value(&args, "--height")
        .and_then(|value| value.parse().ok())
        .unwrap_or(820);

    #[cfg(target_os = "linux")]
    let headless = env::var_os("TETHERLAB_HEADLESS").is_some();
    #[cfg(target_os = "linux")]
    if headless {
        headless::init(width, height);
    }

    let app = AppWindow::new()?;
    app::configure(&app);
    // Evidence fixtures and forced colour scheme are development-only:
    // compiled out of release builds unless the `dev-tools` feature is on,
    // so a production binary cannot present a fake signed-in session.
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
    let evidence_route = arg_value(&args, "--evidence-route");
    #[cfg(not(any(debug_assertions, feature = "dev-tools")))]
    let evidence_route: Option<String> = None;
    #[cfg(any(debug_assertions, feature = "dev-tools"))]
    let evidence_auth = args.iter().any(|arg| arg == "--evidence-auth");
    #[cfg(not(any(debug_assertions, feature = "dev-tools")))]
    let evidence_auth = false;
    if let Some(route) = &evidence_route {
        #[cfg(any(debug_assertions, feature = "dev-tools"))]
        app::evidence_fixture(&app, route);
        #[cfg(not(any(debug_assertions, feature = "dev-tools")))]
        let _ = route;
    } else if evidence_auth {
        app.set_booting(false);
        app.set_signed_in(false);
    } else {
        app::boot(&app);
    }

    if let Some(path) = arg_value(&args, "--snapshot").map(PathBuf::from) {
        #[cfg(target_os = "linux")]
        if headless {
            app.show()?;
            slint::platform::update_timers_and_animations();
            return headless::render_png(&path, width, height);
        }
        save_snapshot(&app, &path)?;
        return Ok(());
    }

    app.run()
        .map_err(|error: PlatformError| Box::<dyn std::error::Error>::from(error.to_string()))
}
