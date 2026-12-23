#![cfg(debug_assertions)]
//! Regression: first click must activate controls (user bug 2026-12-20:
//! "if I click anything first time it won't respond, after clicking
//! multiple times it only responds").
//!
//! Root cause was Slint FocusScope's default `focus-on-click: true`:
//! layered above each control's TouchArea, it accepted the first press
//! just to take focus, so `clicked` never fired until the second click.
//! Every component FocusScope now sets `focus-on-click: false` and the
//! TouchArea focuses explicitly inside its click handler.
//!
//! This test simulates ONE real pointer click (press+release at the
//! element centre) per control on a fresh, unfocused window and asserts
//! the action happened immediately.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::ElementQuery;
use slint::platform::PointerEventButton;
use slint::ComponentHandle;

slint::include_modules!();

fn click_once(app: &AppWindow, accessible_label: &str) {
    let element = ElementQuery::from_root(app)
        .match_accessible_label(accessible_label)
        .find_first()
        .unwrap_or_else(|| panic!("element not found: {accessible_label}"));
    element.mock_single_click(PointerEventButton::Left);
}

#[test]
fn first_click_activates_controls() {
    i_slint_backend_testing::init_no_event_loop();
    let app = AppWindow::new().expect("AppWindow");
    app.window()
        .set_size(slint::LogicalSize::new(1024.0, 640.0));
    app.set_booting(false);
    app.set_signed_in(false);
    app.set_auth_view("login".into());

    let actions: Rc<RefCell<Vec<(String, String)>>> = Rc::new(RefCell::new(Vec::new()));
    let recorded = actions.clone();
    app.on_action(move |name, value| {
        recorded
            .borrow_mut()
            .push((name.to_string(), value.to_string()));
    });
    app.show().expect("show");

    // Theme toggle: one click, theme flips (action recorded once).
    click_once(&app, "White theme on. Switch to dark theme");
    assert_eq!(
        actions.borrow().as_slice(),
        &[("theme-toggle".to_string(), String::new())],
        "first click on theme toggle was swallowed"
    );

    // Create-account link: one click switches login -> register.
    click_once(&app, "Create account");
    assert_eq!(
        app.get_auth_view().as_str(),
        "register",
        "first click on Create account was swallowed"
    );

    // Back to sign in: one click switches back (focus was elsewhere).
    click_once(&app, "Back to sign in");
    assert_eq!(
        app.get_auth_view().as_str(),
        "login",
        "first click on Back to sign in was swallowed"
    );

    // Check for updates: one click records the action exactly once.
    click_once(&app, "Check for updates");
    let recorded = actions.borrow();
    assert_eq!(
        recorded.last().map(|(n, _)| n.as_str()),
        Some("update-check"),
        "first click on Check for updates was swallowed: {recorded:?}"
    );
}
