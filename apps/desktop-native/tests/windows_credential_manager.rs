//! Windows Credential Manager integration test using the production
//! `KeyringStore` implementation. Ignored by default: run explicitly on an
//! isolated Windows CI runner. Unique credential user names are used and
//! always cleaned up; secret values are never printed.

#![cfg(windows)]

use tetherlab_desktop_native::session::{KeyringStore, SecretStore};

struct Cleanup<'a> {
    store: &'a KeyringStore,
    users: Vec<String>,
}

impl Drop for Cleanup<'_> {
    fn drop(&mut self) {
        for user in &self.users {
            let _ = self.store.clear(user);
        }
    }
}

#[test]
#[ignore = "requires isolated Windows Credential Manager"]
fn credential_manager_create_restore_and_logout_clear() {
    let store = KeyringStore;
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    let session_user = format!("tetherlab-ci-{suffix}-session");
    let refresh_user = format!("tetherlab-ci-{suffix}-refresh");
    let cleanup = Cleanup {
        store: &store,
        users: vec![session_user.clone(), refresh_user.clone()],
    };

    assert_eq!(store.get(&session_user).unwrap(), None);
    store.set(&session_user, "ci-session-placeholder").unwrap();
    store.set(&refresh_user, "ci-refresh-placeholder").unwrap();

    // A fresh store object models application restart/session restoration.
    let restored = KeyringStore;
    assert!(restored.get(&session_user).unwrap().is_some());
    assert!(restored.get(&refresh_user).unwrap().is_some());

    // Logout clearing, then restart must not restore either entry.
    restored.clear(&session_user).unwrap();
    restored.clear(&refresh_user).unwrap();
    let after_logout = KeyringStore;
    assert_eq!(after_logout.get(&session_user).unwrap(), None);
    assert_eq!(after_logout.get(&refresh_user).unwrap(), None);

    drop(cleanup);
}
