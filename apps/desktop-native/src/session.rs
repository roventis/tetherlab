//! Secure session storage. Windows: Credential Manager via keyring
//! (`windows-native`), same service/user identifiers as before Phase 6C.
//! Tokens are never written to plaintext files/logs.
//!
//! Phase 6C migration: the value stored under [`SESSION_USER`] is now the
//! rotating *server refresh token*; the 15-minute access token lives in
//! memory only and is never persisted. A pre-6C install has an old access
//! token under that entry: boot presents it to `POST /auth/refresh`, the
//! server rejects it, and the client clears the entry and shows sign-in
//! (one forced re-login, no other migration step). [`REFRESH_USER`] held a
//! long-lived Firebase refresh token pre-6C; it is never written any more
//! (Firebase ID tokens are exchanged once via `/auth/session` for a server
//! session) and is cleared on boot, sign-in, and sign-out so no Firebase
//! credential lingers in the keyring.

pub const KEYRING_SERVICE: &str = "com.roventis.tetherlab";
/// Keyring user for the server refresh token (Phase 6C). Pre-6C this held
/// the access token; see module docs for the migration behaviour.
pub const SESSION_USER: &str = "session-token";
/// Legacy pre-6C Firebase refresh-token entry. Clear-only now.
pub const REFRESH_USER: &str = "firebase-refresh-token";

pub trait SecretStore: Send + Sync {
    fn get(&self, user: &str) -> Result<Option<String>, String>;
    fn set(&self, user: &str, value: &str) -> Result<(), String>;
    fn clear(&self, user: &str) -> Result<(), String>;
}

/// Persist (or, with `None`, remove) the server refresh token, and always
/// drop the legacy Firebase entry. Used as the API client's rotation
/// persister so a rotated refresh token replaces the old one atomically
/// from the client's point of view.
pub fn persist_refresh_token(
    store: &dyn SecretStore,
    refresh_token: Option<&str>,
) -> Result<(), String> {
    let _ = store.clear(REFRESH_USER);
    match refresh_token {
        Some(token) => store.set(SESSION_USER, token),
        None => store.clear(SESSION_USER),
    }
}

/// Read the stored server refresh token for boot-time refresh. A pre-6C
/// access token read here will fail refresh and be cleared by the caller.
pub fn load_refresh_token(store: &dyn SecretStore) -> Result<Option<String>, String> {
    let _ = store.clear(REFRESH_USER);
    store.get(SESSION_USER)
}

/// Remove every session entry (server refresh + legacy Firebase).
pub fn clear_session_entries(store: &dyn SecretStore) {
    let _ = store.clear(SESSION_USER);
    let _ = store.clear(REFRESH_USER);
}

pub struct KeyringStore;

impl SecretStore for KeyringStore {
    fn get(&self, user: &str) -> Result<Option<String>, String> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, user).map_err(|e| e.to_string())?;
        match entry.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }
    fn set(&self, user: &str, value: &str) -> Result<(), String> {
        if value.is_empty() || value.len() > 8192 {
            return Err("invalid session token".into());
        }
        let entry = keyring::Entry::new(KEYRING_SERVICE, user).map_err(|e| e.to_string())?;
        entry.set_password(value).map_err(|e| e.to_string())
    }
    fn clear(&self, user: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, user).map_err(|e| e.to_string())?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// In-memory store for tests only; never used by the production binary path.
#[derive(Default)]
pub struct MemoryStore {
    values: std::sync::Mutex<std::collections::HashMap<String, String>>,
}

impl SecretStore for MemoryStore {
    fn get(&self, user: &str) -> Result<Option<String>, String> {
        Ok(self.values.lock().unwrap().get(user).cloned())
    }
    fn set(&self, user: &str, value: &str) -> Result<(), String> {
        if value.is_empty() || value.len() > 8192 {
            return Err("invalid session token".into());
        }
        self.values
            .lock()
            .unwrap()
            .insert(user.to_owned(), value.to_owned());
        Ok(())
    }
    fn clear(&self, user: &str) -> Result<(), String> {
        self.values.lock().unwrap().remove(user);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_token_roundtrip_rotation_and_logout_clear() {
        let store = MemoryStore::default();
        // Legacy Firebase entry from a pre-6C install.
        store.set(REFRESH_USER, "legacy-firebase-refresh").unwrap();
        assert_eq!(load_refresh_token(&store).unwrap(), None);
        assert_eq!(
            store.get(REFRESH_USER).unwrap(),
            None,
            "legacy Firebase entry cleared on load"
        );

        persist_refresh_token(&store, Some("refresh-1")).unwrap();
        assert_eq!(
            load_refresh_token(&store).unwrap().as_deref(),
            Some("refresh-1")
        );
        // Rotation replaces the stored value in place.
        persist_refresh_token(&store, Some("refresh-2")).unwrap();
        assert_eq!(
            store.get(SESSION_USER).unwrap().as_deref(),
            Some("refresh-2")
        );

        persist_refresh_token(&store, None).unwrap();
        assert_eq!(store.get(SESSION_USER).unwrap(), None);
        assert!(store.set(SESSION_USER, "").is_err());

        store.set(SESSION_USER, "refresh-3").unwrap();
        store.set(REFRESH_USER, "legacy-again").unwrap();
        clear_session_entries(&store);
        assert_eq!(store.get(SESSION_USER).unwrap(), None);
        assert_eq!(store.get(REFRESH_USER).unwrap(), None);
    }
}
