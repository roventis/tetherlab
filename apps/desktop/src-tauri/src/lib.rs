//! TETHERLAB desktop shell (Tauri 2).
//!
//! The webview is untrusted: IPC is limited to session-token storage in the
//! OS credential store (Windows Credential Manager via `keyring`) and app
//! metadata. All business logic and authorization live in the Rust API;
//! no secrets, private keys or Firebase Admin credentials exist in this app.

use serde::Serialize;

const KEYRING_SERVICE: &str = "com.roventis.tetherlab";
const KEYRING_USER: &str = "session-token";

#[derive(Serialize)]
pub struct AppInfo {
    pub name: &'static str,
    pub version: &'static str,
    pub mode_notice: &'static str,
}

#[tauri::command]
fn get_app_info() -> AppInfo {
    AppInfo {
        name: "TETHERLAB",
        version: env!("CARGO_PKG_VERSION"),
        mode_notice: "Educational simulator: simulated USDT and demo credits are fictional.",
    }
}

#[tauri::command]
fn store_session_token(token: String) -> Result<(), String> {
    if token.is_empty() || token.len() > 8192 {
        return Err("invalid session token".into());
    }
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| e.to_string())?;
    entry.set_password(&token).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_session_token() -> Result<Option<String>, String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| e.to_string())?;
    match entry.get_password() {
        Ok(token) => Ok(Some(token)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
fn clear_session_token() -> Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| e.to_string())?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_app_info,
            store_session_token,
            get_session_token,
            clear_session_token
        ])
        .run(tauri::generate_context!())
        .expect("error while running TETHERLAB desktop");
}
