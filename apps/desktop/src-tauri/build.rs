fn main() {
    // Restrict custom commands: by default they are allowed to all windows.
    // Listing them in the app manifest makes them deny-by-default; the
    // capability file then grants them to the main window only.
    let attributes = tauri_build::Attributes::new().app_manifest(
        tauri_build::AppManifest::new().commands(&[
            "get_app_info",
            "store_session_token",
            "get_session_token",
            "clear_session_token",
        ]),
    );
    tauri_build::try_build(attributes).expect("failed to run tauri-build");
}
