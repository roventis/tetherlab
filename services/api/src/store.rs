//! Persistence layer (Phase 6D).
//!
//! Authoritative state lives in relational SQLite tables (see `db.rs`).
//! Every mutation runs in one SQL transaction (BEGIN IMMEDIATE): reload
//! current rows, run the business closure, diff-write changed rows,
//! commit. Database failure never falls back to JSON. The legacy JSON
//! file is only an import source for the explicit operator importer.

use crate::models::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, RwLock, RwLockReadGuard};

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Db {
    pub users: Vec<UserRecord>,
    pub products: Vec<Product>,
    pub networks: Vec<NetworkConfig>,
    pub wallets: Vec<Wallet>,
    pub ledger: Vec<LedgerEntry>,
    pub credit_requests: Vec<CreditRequest>,
    pub simulations: Vec<SimulationRun>,
    pub testnet_records: Vec<TestnetRecord>,
    pub plans: Vec<SubscriptionPlan>,
    pub invoices: Vec<PaymentInvoice>,
    pub notifications: Vec<NotificationItem>,
    pub announcements: Vec<Announcement>,
    pub settings: Option<SystemSettings>,
    pub audit_logs: Vec<AuditLogEntry>,
    pub idempotency: Vec<IdempotencyRecord>,
    #[serde(default)]
    pub sessions: Vec<SessionRecord>,
    #[serde(default)]
    pub password_resets: Vec<PasswordResetRecord>,
    #[serde(default)]
    pub payment_events: Vec<PaymentEventRecord>,
    #[serde(default)]
    pub device_history: Vec<DeviceHistoryEntry>,
    #[serde(default)]
    pub user_subscriptions: Vec<UserSubscription>,
    #[serde(default)]
    pub messages: Vec<SupportMessage>,
    #[serde(default)]
    pub transfers: Vec<TransferRecord>,
    /// Transient, never persisted: set only by delete-user cascade so
    /// sync_diff may purge that user's append-only history rows (and
    /// nullify actor references) inside the same transaction.
    #[serde(skip)]
    pub purge_user_ids: Vec<String>,
    #[serde(skip)]
    pub purge_invoice_ids: Vec<String>,
}

/// Why a `transact_persist` closure did not commit.
#[derive(Debug)]
pub enum TransactError<E> {
    /// Business-rule rejection; in-memory state was rolled back.
    Business(E),
    /// Serialization/write/fsync/rename failure; rolled back, nothing saved.
    Persist(String),
}

pub struct Store {
    /// In-memory working snapshot, refreshed when another process commits.
    pub db: RwLock<Db>,
    /// Last snapshot known to match the database (for direct persist()).
    last_snapshot: Mutex<Db>,
    pub database: crate::db::Database,
    pub backend_name: &'static str,
    /// False after a failed snapshot refresh: auth must fail closed (H2).
    healthy: AtomicBool,
}

impl Store {
    /// Open (creating/migrating if needed) the relational database.
    /// A legacy `.json` path is mapped to the sibling `.db` file; the
    /// JSON file itself is never read, overwritten or deleted here.
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let db_path = if path.extension().map(|e| e == "json").unwrap_or(false) {
            path.with_extension("db")
        } else {
            path
        };
        let database = crate::db::Database::open(&db_path)?;
        let store = Self {
            db: RwLock::new(Db::default()),
            last_snapshot: Mutex::new(Db::default()),
            database,
            backend_name: "sqlite_relational",
            healthy: AtomicBool::new(true),
        };
        store.initialize()?;
        Ok(store)
    }

    #[cfg(test)]
    pub fn load(path: PathBuf) -> Self {
        Self::open(path)
            .unwrap_or_else(|e| panic!("database open failed (fail closed, no JSON fallback): {e}"))
    }

    fn initialize(&self) -> Result<(), String> {
        let bootstrap = crate::seed::BootstrapAdmin::from_env();
        self.transact_persist(|db| -> Result<(), String> {
            // Seed only a brand-new database: an existing DB whose admin
            // deleted every product must not silently reseed (H4).
            if self.database.created_new && db.products.is_empty() {
                crate::seed::seed_catalogue(db);
            }
            {
                // Legacy databases may contain reserved seeded identities
                // from older builds: disable (never delete) them unless
                // created via offline bootstrap. No new seeded accounts
                // are ever created.
                let bootstrapped: std::collections::HashSet<String> = db
                    .audit_logs
                    .iter()
                    .filter(|a| a.action == "auth.bootstrap_admin")
                    .filter_map(|a| a.target_id.clone())
                    .collect();
                for user in db.users.iter_mut() {
                    if is_reserved_seeded_email(&user.email)
                        && !bootstrapped.contains(&user.id)
                        && (user.status != "suspended" || user.password_hash.is_some())
                    {
                        tracing::warn!(
                            "disabling reserved seeded account {} from a legacy database",
                            user.email
                        );
                        user.status = "suspended".into();
                        user.password_hash = None;
                    }
                }
            }
            match &bootstrap {
                Some(Ok(spec)) => match crate::seed::bootstrap_admin(db, spec) {
                    Ok(true) => tracing::warn!(
                        "bootstrap administrator created; remove bootstrap env vars and password file now"
                    ),
                    Ok(false) => {}
                    Err(e) => tracing::error!("bootstrap administrator refused: {e}"),
                },
                Some(Err(e)) => tracing::error!("bootstrap administrator refused: {e}"),
                None => {}
            }
            Ok(())
        })
        .map_err(|e| match e {
            TransactError::Business(e) => e,
            TransactError::Persist(e) => e,
        })
    }

    /// Refresh the in-memory snapshot if another process committed.
    pub fn is_healthy(&self) -> bool {
        self.healthy.load(Ordering::SeqCst)
    }

    pub fn refresh(&self) {
        if self.database.changed_externally() {
            match self.database.load_snapshot() {
                Ok((fresh, version)) => {
                    *self.db.write().unwrap() = fresh.clone();
                    *self.last_snapshot.lock().unwrap() = fresh;
                    self.database.mark_version(version);
                    self.healthy.store(true, Ordering::SeqCst);
                }
                Err(e) => {
                    tracing::error!("database refresh failed, failing closed: {e}");
                    self.healthy.store(false, Ordering::SeqCst);
                }
            }
        }
    }

    /// Read guard over a snapshot refreshed from the database.
    pub fn read_db(&self) -> RwLockReadGuard<'_, Db> {
        self.refresh();
        self.db.read().unwrap()
    }

    /// Persist direct in-memory mutations (legacy/test paths) as one SQL
    /// transaction. Fails if another process changed state meanwhile
    /// (no lost updates); callers must not report false success.
    #[cfg(test)]
    pub fn persist(&self) -> Result<(), String> {
        let cache = self.db.read().unwrap().clone();
        let last = self.last_snapshot.lock().unwrap().clone();
        if serde_json::to_value(&cache).ok() == serde_json::to_value(&last).ok() {
            return Ok(());
        }
        let mut conn = self.database.conn.lock().unwrap();
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        let current = crate::db::load_db(&tx)?;
        if serde_json::to_value(&current).ok() != serde_json::to_value(&last).ok() {
            return Err("database changed in another process; direct persist refused".to_string());
        }
        crate::db::sync_diff(&tx, &current, &cache)?;
        tx.commit().map_err(|e| e.to_string())?;
        drop(conn);
        *self.last_snapshot.lock().unwrap() = cache;
        self.database.mark_current();
        Ok(())
    }

    /// Run `f` inside one SQL transaction over freshly loaded state.
    /// Business or persistence failure rolls back everything; the
    /// in-memory snapshot is reset to the committed database state.
    pub fn transact_persist<T, E, F>(&self, f: F) -> Result<T, TransactError<E>>
    where
        F: FnOnce(&mut Db) -> Result<T, E>,
    {
        let mut conn = self.database.conn.lock().unwrap();
        let tx = match conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) {
            Ok(tx) => tx,
            Err(e) => return Err(TransactError::Persist(e.to_string())),
        };
        // Writers are blocked by BEGIN IMMEDIATE, so this version exactly
        // matches the state loaded below (H1).
        let version: i64 = tx
            .query_row("PRAGMA data_version", [], |row| row.get(0))
            .unwrap_or(0);
        let before = match crate::db::load_db(&tx) {
            Ok(db) => db,
            Err(e) => return Err(TransactError::Persist(e)),
        };
        let mut working = before.clone();
        match f(&mut working) {
            Ok(value) => {
                if let Err(e) = crate::db::sync_diff(&tx, &before, &working) {
                    drop(tx);
                    *self.db.write().unwrap() = before.clone();
                    *self.last_snapshot.lock().unwrap() = before;
                    return Err(TransactError::Persist(e));
                }
                match tx.commit() {
                    Ok(()) => {
                        *self.db.write().unwrap() = working.clone();
                        *self.last_snapshot.lock().unwrap() = working;
                        drop(conn);
                        self.database.mark_version(version);
                        self.healthy.store(true, Ordering::SeqCst);
                        Ok(value)
                    }
                    Err(e) => {
                        *self.db.write().unwrap() = before.clone();
                        *self.last_snapshot.lock().unwrap() = before;
                        Err(TransactError::Persist(e.to_string()))
                    }
                }
            }
            Err(e) => {
                drop(tx);
                *self.db.write().unwrap() = before.clone();
                *self.last_snapshot.lock().unwrap() = before;
                Err(TransactError::Business(e))
            }
        }
    }

    #[allow(dead_code)]
    pub fn db_path(&self) -> &Path {
        &self.database.path
    }
}

impl Db {
    pub fn audit(
        &mut self,
        actor: Option<&UserRecord>,
        action: &str,
        target_type: &str,
        target_id: Option<&str>,
        detail: impl Into<String>,
    ) {
        self.audit_logs.push(AuditLogEntry {
            id: new_id(),
            actor_id: actor.map(|u| u.id.clone()),
            actor_email: actor.map(|u| u.email.clone()),
            action: action.to_string(),
            target_type: target_type.to_string(),
            target_id: target_id.map(|s| s.to_string()),
            detail: detail.into(),
            created_at: now(),
        });
        // Append-only: audit history is never truncated (Phase 6D).
    }

    /// Revoke every live session for a user (password/role/status change,
    /// logout-all). Returns how many were revoked.
    pub fn revoke_user_sessions(&mut self, user_id: &str) -> usize {
        let at = now();
        let mut count = 0;
        for session in self.sessions.iter_mut() {
            if session.user_id == user_id && session.revoked_at.is_none() {
                session.revoked_at = Some(at);
                count += 1;
            }
        }
        count
    }

    /// Drop expired sessions and expired/used reset tokens so the store
    /// stays bounded. Live sessions keep their full previous-hash history
    /// for reuse detection until absolute expiry.
    pub fn prune_expired_auth(&mut self) {
        let at = now();
        self.sessions.retain(|s| s.expires_at > at);
        self.password_resets
            .retain(|r| r.expires_at > at && r.used_at.is_none());
        self.idempotency
            .retain(|r| r.expires_at.map(|e| e > at).unwrap_or(true));
    }

    pub fn notify(&mut self, user_id: &str, title: &str, body: &str, kind: &str) {
        self.notifications.push(NotificationItem {
            id: new_id(),
            user_id: user_id.to_string(),
            title: title.to_string(),
            body: body.to_string(),
            kind: kind.to_string(),
            read: false,
            created_at: now(),
        });
    }

    /// Derived per-network F USDT holdings (v0.1.45), mirroring PHP
    /// tl_network_holdings: SUM(simulated_usdt_amount) of completed
    /// orders grouped by network, minus sent holding transfers plus
    /// received holding transfers; orders = completed count. Networks
    /// with amount > 0 or orders > 0 are included (a fully-sent
    /// holding still shows amount 0 with its order count), canonical
    /// trc20/erc20/bep20 order then A-Z. Amounts rounded to cents.
    pub fn network_holdings(&self, user_id: &str) -> Vec<NetworkHolding> {
        let mut by_network: std::collections::BTreeMap<String, (f64, i64)> =
            std::collections::BTreeMap::new();
        for run in self
            .simulations
            .iter()
            .filter(|r| r.user_id == user_id && r.status == "completed")
        {
            let entry = by_network
                .entry(run.network.to_lowercase())
                .or_insert((0.0, 0));
            entry.0 += run.simulated_usdt_amount;
            entry.1 += 1;
        }
        for transfer in self.transfers.iter().filter(|t| {
            t.source == "holding" && t.status == "completed" && t.network.is_some()
        }) {
            let network = transfer.network.as_deref().unwrap().to_lowercase();
            if transfer.sender_id == user_id {
                by_network.entry(network.clone()).or_insert((0.0, 0)).0 -= transfer.amount;
            }
            if transfer.receiver_id == user_id {
                by_network.entry(network).or_insert((0.0, 0)).0 += transfer.amount;
            }
        }
        let rank = |network: &str| match network {
            "trc20" => 0,
            "erc20" => 1,
            "bep20" => 2,
            _ => 3,
        };
        let mut holdings: Vec<NetworkHolding> = by_network
            .into_iter()
            .map(|(network, (total, orders))| NetworkHolding {
                network,
                amount: (total * 100.0).round() / 100.0,
                orders,
            })
            .filter(|h| h.amount > 0.0 || h.orders > 0)
            .collect();
        // BTreeMap iteration is A-Z; stable sort by canonical rank
        // keeps A-Z within the non-canonical networks.
        holdings.sort_by_key(|h| rank(&h.network));
        holdings
    }

    pub fn wallet_mut(&mut self, user_id: &str) -> &mut Wallet {
        if !self.wallets.iter().any(|w| w.user_id == user_id) {
            self.wallets.push(Wallet {
                user_id: user_id.to_string(),
                demo_credit_balance: 0,
                updated_at: now(),
            });
        }
        self.wallets
            .iter_mut()
            .find(|w| w.user_id == user_id)
            .unwrap()
    }

    /// Apply a signed credit delta atomically (caller holds write lock).
    /// Returns Err when the resulting balance would go negative.
    pub fn apply_credit_delta(
        &mut self,
        user_id: &str,
        delta: i64,
        entry_type: &str,
        reason: &str,
        reference_id: Option<&str>,
        actor_id: Option<&str>,
    ) -> Result<LedgerEntry, String> {
        let at = now();
        let balance = self.wallet_mut(user_id).demo_credit_balance;
        let new_balance = balance
            .checked_add(delta)
            .ok_or_else(|| "credit balance overflow".to_string())?;
        if new_balance < 0 {
            return Err(format!(
                "insufficient credits: balance {balance}, required {}",
                -delta
            ));
        }
        let wallet = self.wallet_mut(user_id);
        wallet.demo_credit_balance = new_balance;
        wallet.updated_at = at;
        let entry = LedgerEntry {
            id: new_id(),
            user_id: user_id.to_string(),
            entry_type: entry_type.to_string(),
            amount: delta,
            balance_after: new_balance,
            reason: reason.to_string(),
            reference_id: reference_id.map(|s| s.to_string()),
            actor_id: actor_id.map(|s| s.to_string()),
            created_at: at,
        };
        self.ledger.push(entry.clone());
        Ok(entry)
    }

    /// Replay lookup bound to the canonical request fingerprint.
    /// Returns Ok(Some(response)) for same key+same request,
    /// Ok(None) for a new key, Err for same key+different request.
    pub fn idempotent_replay(
        &self,
        scope: &str,
        key: &str,
        user_id: &str,
        fingerprint: &str,
    ) -> Result<Option<serde_json::Value>, String> {
        match self
            .idempotency
            .iter()
            .find(|r| r.scope == scope && r.key == key && r.user_id == user_id)
        {
            None => Ok(None),
            Some(record) if record.expires_at.map(|e| e <= now()).unwrap_or(false) => Ok(None),
            Some(record) if record.request_fingerprint == fingerprint => {
                Ok(Some(record.response_json.clone()))
            }
            Some(_) => Err("Idempotency-Key was already used with a different request".to_string()),
        }
    }

    pub fn record_idempotency(
        &mut self,
        scope: &str,
        key: &str,
        user_id: &str,
        fingerprint: &str,
        response: serde_json::Value,
    ) {
        // Append-only within retention; expired records are pruned by
        // prune_expired_auth, never silently truncated.
        self.idempotency.push(IdempotencyRecord {
            scope: scope.to_string(),
            key: key.to_string(),
            user_id: user_id.to_string(),
            request_fingerprint: fingerprint.to_string(),
            response_json: response,
            created_at: now(),
            expires_at: Some(now() + chrono::Duration::days(30)),
        });
    }
}

/// Reserved identities seeded by older builds. They are never created any
/// more; existing ones in a legacy database are disabled on startup and
/// refused by the importer.
pub fn is_reserved_seeded_email(email: &str) -> bool {
    matches!(
        email.to_lowercase().as_str(),
        "admin@tetherlab.local" | "user@tetherlab.local"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transact_persist_rolls_back_on_business_and_persist_errors() {
        let dir = std::env::temp_dir().join(format!("tetherlab-tx-test-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("store.json");
        let store = Store::load(path.clone());
        // Business error: mutation rolled back in memory and on disk.
        let before = store.db.read().unwrap().announcements.len();
        let result: Result<(), TransactError<&str>> = store.transact_persist(|db| {
            db.announcements.push(Announcement {
                id: "a-tx".into(),
                title: "T".into(),
                body: "B".into(),
                active: true,
                starts_at: None,
                ends_at: None,
                created_at: now(),
                updated_at: now(),
            });
            Err("nope")
        });
        assert!(matches!(result, Err(TransactError::Business("nope"))));
        assert_eq!(store.db.read().unwrap().announcements.len(), before);
        // Success commits and survives reload.
        store
            .transact_persist(|db| {
                db.audit(None, "test.tx", "test", None, "committed");
                Ok::<(), &str>(())
            })
            .unwrap();
        let reloaded = Store::load(path.clone());
        assert!(reloaded
            .db
            .read()
            .unwrap()
            .audit_logs
            .iter()
            .any(|a| a.action == "test.tx"));
        // Persist error: a second store on the same database file whose
        // snapshot is stale must refuse direct persist (no lost update),
        // and a constraint-violating transaction must roll back.
        let stale = Store::load(path.clone());
        store
            .transact_persist(|db| {
                db.audit(None, "test.tx2", "test", None, "other process");
                Ok::<(), &str>(())
            })
            .unwrap();
        {
            let mut db = stale.db.write().unwrap();
            db.audit(None, "test.stale", "test", None, "must not persist");
        }
        assert!(stale.persist().is_err());
        let result: Result<(), TransactError<&str>> = store.transact_persist(|db| {
            // Duplicate user email violates the unique constraint.
            let mut dup = db.users.first().cloned().unwrap_or(UserRecord {
                id: "dup-1".into(),
                email: "dup@example.com".into(),
                full_name: "D".into(),
                role: Role::User,
                status: "active".into(),
                email_verified: false,
                auth_provider: "local".into(),
                password_hash: None,
                firebase_subject: None,
                google_subject: None,
                avatar_url: None,
                google_linked_at: None,
                last_google_login_at: None,
                google_identity_json: None,
                google_login_count: 0,
                auth_version: 0,
                subscription_tier: "free".into(),
                subscription_expires_at: None,
                is_demonstration_account: false,
                created_at: now(),
                last_login_at: None,
                registration_ip: None,
                last_login_ip: None,
                last_seen_ip: None,
                last_seen_at: None,
                last_device: None,
                last_device_at: None,
                geo_country: None,
                geo_region: None,
                geo_city: None,
                geo_ip: None,
            });
            db.users.push(dup.clone());
            dup.id = "dup-2".into();
            db.users.push(dup);
            Ok(())
        });
        assert!(matches!(result, Err(TransactError::Persist(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_store_without_sessions_or_resets_loads() {
        let mut value = serde_json::to_value(Db::default()).unwrap();
        let obj = value.as_object_mut().unwrap();
        obj.remove("sessions");
        obj.remove("password_resets");
        let db: Db = serde_json::from_value(value).unwrap();
        assert!(db.sessions.is_empty());
        assert!(db.password_resets.is_empty());
    }

    #[test]
    fn reserved_seeded_emails_recognized() {
        assert!(is_reserved_seeded_email("admin@tetherlab.local"));
        assert!(is_reserved_seeded_email("User@TetherLab.Local"));
        assert!(!is_reserved_seeded_email("owner@example.com"));
    }

    #[test]
    fn store_roundtrip_preserves_password_hash_and_unrelated_fields() {
        let dir = std::env::temp_dir().join(format!("tetherlab-store-test-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("store.json");
        let hash = crate::auth::hash_password("Restart-Test-1").unwrap();
        {
            let store = Store::load(path.clone());
            let mut db = store.db.write().unwrap();
            db.users.push(UserRecord {
                id: "u-restart".into(),
                email: "restart@example.com".into(),
                full_name: "Restart Tester".into(),
                role: Role::User,
                status: "active".into(),
                email_verified: false,
                auth_provider: "local".into(),
                password_hash: Some(hash.clone()),
                firebase_subject: None,
                google_subject: None,
                avatar_url: None,
                google_linked_at: None,
                last_google_login_at: None,
                google_identity_json: None,
                google_login_count: 0,
                auth_version: 0,
                subscription_tier: "free".into(),
                subscription_expires_at: None,
                is_demonstration_account: false,
                created_at: now(),
                last_login_at: None,
                registration_ip: None,
                last_login_ip: None,
                last_seen_ip: None,
                last_seen_at: None,
                last_device: None,
                last_device_at: None,
                geo_country: None,
                geo_region: None,
                geo_city: None,
                geo_ip: None,
            });
            drop(db);
            store.persist().unwrap();
        }
        // restart: reload from the same file.
        let store = Store::load(path.clone());
        let db = store.db.read().unwrap();
        let user = db.users.iter().find(|u| u.id == "u-restart").unwrap();
        assert_eq!(user.password_hash.as_deref(), Some(hash.as_str()));
        assert!(crate::auth::verify_password("Restart-Test-1", &hash));
        assert!(!crate::auth::verify_password("wrong-password", &hash));
        assert_eq!(user.full_name, "Restart Tester");
        // No plaintext password in the database file.
        let bytes = std::fs::read(path.with_extension("db")).unwrap();
        assert!(!bytes.windows(14).any(|w| w == b"Restart-Test-1"));
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tests_phase6d {
    use super::*;
    use std::sync::Arc;

    fn test_store(name: &str) -> (Store, PathBuf) {
        let dir = std::env::temp_dir().join(format!("tetherlab-6d-{name}-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("store.db");
        let store = Store::load(path.clone());
        store
            .transact_persist(|db| {
                db.users.push(UserRecord {
                    id: "u-conc".into(),
                    email: "conc@example.com".into(),
                    full_name: "Concurrency Tester".into(),
                    role: Role::User,
                    status: "active".into(),
                    email_verified: false,
                    auth_provider: "local".into(),
                    password_hash: Some("$argon2id$synthetic".into()),
                    firebase_subject: None,
                    google_subject: None,
                    avatar_url: None,
                    google_linked_at: None,
                    last_google_login_at: None,
                    google_identity_json: None,
                    google_login_count: 0,
                    auth_version: 0,
                    subscription_tier: "free".into(),
                    subscription_expires_at: None,
                    is_demonstration_account: false,
                    created_at: now(),
                    last_login_at: None,
                    registration_ip: None,
                    last_login_ip: None,
                    last_seen_ip: None,
                    last_seen_at: None,
                    last_device: None,
                    last_device_at: None,
                    geo_country: None,
                    geo_region: None,
                    geo_city: None,
                    geo_ip: None,
                });
                db.apply_credit_delta("u-conc", 100, "grant", "test grant", None, None)
                    .unwrap();
                Ok::<(), &str>(())
            })
            .unwrap();
        (store, path)
    }

    #[test]
    fn concurrent_debits_across_instances_cannot_overspend() {
        let (store_a, path) = test_store("overspend");
        let store_a = Arc::new(store_a);
        let store_b = Arc::new(Store::load(path));
        // Two instances (running two API processes), 20 concurrent
        // debits of 10 against a balance of 100: exactly 10 succeed.
        let mut handles = Vec::new();
        for i in 0..20 {
            let store = if i % 2 == 0 {
                store_a.clone()
            } else {
                store_b.clone()
            };
            handles.push(std::thread::spawn(move || {
                store
                    .transact_persist(|db| {
                        db.apply_credit_delta("u-conc", -10, "spend", "concurrent", None, None)
                            .map(|_| ())
                    })
                    .is_ok()
            }));
        }
        let succeeded = handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .filter(|ok| *ok)
            .count();
        assert_eq!(succeeded, 10);
        let db = store_a.read_db();
        assert_eq!(
            db.wallets
                .iter()
                .find(|w| w.user_id == "u-conc")
                .unwrap()
                .demo_credit_balance,
            0
        );
        // 1 grant + 10 spends, no duplicate/lost ledger entries.
        assert_eq!(db.ledger.len(), 11);
        let ledger_sum: i64 = db.ledger.iter().map(|l| l.amount).sum();
        assert_eq!(ledger_sum, 0);
    }

    #[test]
    fn revocation_visible_across_instances_and_restart() {
        let (store_a, path) = test_store("revoke");
        store_a
            .transact_persist(|db| {
                db.sessions.push(SessionRecord {
                    id: "s-revoke".into(),
                    user_id: "u-conc".into(),
                    refresh_hash: "hash-only".into(),
                    previous_refresh_hashes: vec!["old-hash".into()],
                    auth_version: 0,
                    client_type: "browser".into(),
                    last_rotated_at: None,
                    created_at: now(),
                    expires_at: now() + chrono::Duration::hours(12),
                    last_used_at: now(),
                    revoked_at: None,
                });
                Ok::<(), &str>(())
            })
            .unwrap();
        let store_b = Store::load(path.clone());
        assert!(store_b
            .read_db()
            .sessions
            .iter()
            .any(|s| s.id == "s-revoke" && s.revoked_at.is_none()));
        // Revoke via instance A; instance B sees it on next read.
        store_a
            .transact_persist(|db| {
                db.revoke_user_sessions("u-conc");
                Ok::<(), &str>(())
            })
            .unwrap();
        assert!(store_b
            .read_db()
            .sessions
            .iter()
            .any(|s| s.id == "s-revoke" && s.revoked_at.is_some()));
        // And after restart.
        let store_c = Store::load(path);
        assert!(store_c
            .read_db()
            .sessions
            .iter()
            .any(|s| s.id == "s-revoke" && s.revoked_at.is_some()));
    }

    #[test]
    fn idempotency_fingerprint_binding() {
        let (store, _path) = test_store("idem");
        store
            .transact_persist(|db| {
                assert!(db
                    .idempotent_replay("simulation", "k1", "u-conc", "fp-a")
                    .unwrap()
                    .is_none());
                db.record_idempotency(
                    "simulation",
                    "k1",
                    "u-conc",
                    "fp-a",
                    serde_json::json!({"ok": true}),
                );
                Ok::<(), &str>(())
            })
            .unwrap();
        let db = store.read_db();
        // Same key + same fingerprint replays.
        assert!(db
            .idempotent_replay("simulation", "k1", "u-conc", "fp-a")
            .unwrap()
            .is_some());
        // Same key + different fingerprint is rejected.
        assert!(db
            .idempotent_replay("simulation", "k1", "u-conc", "fp-b")
            .is_err());
        // Different user scope is independent.
        assert!(db
            .idempotent_replay("simulation", "k1", "other", "fp-b")
            .unwrap()
            .is_none());
    }

    #[test]
    fn ledger_history_cannot_be_rewritten_via_transaction() {
        let (store, _path) = test_store("ledger");
        let result: Result<(), TransactError<&str>> = store.transact_persist(|db| {
            db.ledger[0].amount = 999_999;
            Ok(())
        });
        assert!(matches!(result, Err(TransactError::Persist(_))));
        let result: Result<(), TransactError<&str>> = store.transact_persist(|db| {
            db.ledger.clear();
            Ok(())
        });
        assert!(matches!(result, Err(TransactError::Persist(_))));
        assert_eq!(store.read_db().ledger.len(), 1);
        assert_eq!(store.read_db().ledger[0].amount, 100);
    }
}
