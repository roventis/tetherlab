//! Legacy whole-state JSON importer (Phase 6D).
//!
//! Operator-invoked only. Dry-run validates and reports without writes.
//! Apply requires the exact source checksum, a clean target database,
//! and runs in one SQL transaction. The source JSON file is preserved
//! untouched. Sessions/password-reset tokens are never imported (users
//! authenticate again after cutover); reserved development-seeded
//! identities are disabled with hashes cleared, never imported as
//! known-credential accounts.

use crate::db::{amount_to_micro, decimal_to_micro, load_db, sha256_hex, sync_diff, Database};
use crate::store::{is_reserved_seeded_email, Db};
use rusqlite::params;
use std::collections::HashSet;
use std::path::Path;

pub struct ImportReport {
    pub checksum: String,
    pub counts: Vec<(String, usize)>,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl ImportReport {
    pub fn render(&self) -> String {
        let mut out = format!("source_checksum={}\n", self.checksum);
        for (name, count) in &self.counts {
            out.push_str(&format!("count.{name}={count}\n"));
        }
        for warning in &self.warnings {
            out.push_str(&format!("warning: {warning}\n"));
        }
        for error in &self.errors {
            out.push_str(&format!("error: {error}\n"));
        }
        out.push_str(if self.errors.is_empty() {
            "validation=ok\n"
        } else {
            "validation=failed\n"
        });
        out
    }
}

fn duplicates(ids: impl Iterator<Item = String>, label: &str, errors: &mut Vec<String>) {
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id.clone()) {
            errors.push(format!("duplicate {label} id: {id}"));
        }
    }
}

pub fn validate_source(bytes: &[u8]) -> (Option<Db>, ImportReport) {
    let checksum = sha256_hex(bytes);
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let value: serde_json::Value = match serde_json::from_slice(bytes) {
        Ok(value) => value,
        Err(e) => {
            return (
                None,
                ImportReport {
                    checksum,
                    counts: vec![],
                    errors: vec![format!("invalid JSON: {e}")],
                    warnings,
                },
            );
        }
    };
    let known = [
        "users",
        "products",
        "networks",
        "wallets",
        "ledger",
        "credit_requests",
        "simulations",
        "testnet_records",
        "plans",
        "invoices",
        "notifications",
        "announcements",
        "settings",
        "audit_logs",
        "idempotency",
        "sessions",
        "password_resets",
        "payment_events",
        "device_history",
        "user_subscriptions",
        "messages",
        "transfers",
    ];
    if let Some(object) = value.as_object() {
        for key in object.keys() {
            if !known.contains(&key.as_str()) {
                errors.push(format!("unsupported top-level field: {key}"));
            }
        }
    } else {
        errors.push("legacy store root must be a JSON object".to_string());
    }
    let db: Db = match serde_json::from_value(value) {
        Ok(db) => db,
        Err(e) => {
            errors.push(format!("legacy store schema mismatch: {e}"));
            return (
                None,
                ImportReport {
                    checksum,
                    counts: vec![],
                    errors,
                    warnings,
                },
            );
        }
    };

    duplicates(db.users.iter().map(|u| u.id.clone()), "user", &mut errors);
    duplicates(
        db.products.iter().map(|p| p.id.clone()),
        "product",
        &mut errors,
    );
    duplicates(
        db.networks.iter().map(|n| n.id.clone()),
        "network",
        &mut errors,
    );
    duplicates(
        db.wallets.iter().map(|w| w.user_id.clone()),
        "wallet",
        &mut errors,
    );
    duplicates(
        db.ledger.iter().map(|l| l.id.clone()),
        "ledger",
        &mut errors,
    );
    duplicates(
        db.invoices.iter().map(|i| i.id.clone()),
        "invoice",
        &mut errors,
    );
    duplicates(
        db.invoices.iter().map(|i| i.reference.clone()),
        "invoice reference",
        &mut errors,
    );
    duplicates(
        db.simulations.iter().map(|s| s.reference.clone()),
        "reference",
        &mut errors,
    );
    duplicates(
        db.transfers.iter().map(|t| t.id.clone()),
        "transfer",
        &mut errors,
    );
    duplicates(
        db.transfers.iter().map(|t| t.reference.clone()),
        "transfer reference",
        &mut errors,
    );
    let mut emails = HashSet::new();
    let mut subjects = HashSet::new();
    for user in &db.users {
        if !emails.insert(user.email.to_lowercase()) {
            errors.push(format!("duplicate user email: {}", user.email));
        }
        if let Some(subject) = &user.firebase_subject {
            if !subjects.insert(subject.clone()) {
                errors.push("duplicate firebase subject".to_string());
            }
        }
        if is_reserved_seeded_email(&user.email) {
            warnings.push(format!(
                "reserved development-seeded identity {} will be disabled, hash cleared",
                user.email
            ));
        }
    }
    let user_ids: HashSet<&str> = db.users.iter().map(|u| u.id.as_str()).collect();
    let network_ids: HashSet<&str> = db.networks.iter().map(|n| n.id.as_str()).collect();
    for product in &db.products {
        if !network_ids.contains(product.network.as_str()) {
            errors.push(format!(
                "product {} references missing network {}",
                product.id, product.network
            ));
        }
        if let Err(e) = amount_to_micro(product.simulated_usdt_amount) {
            errors.push(format!("product {} amount: {e}", product.id));
        }
        if product.demo_credit_cost < 0 {
            errors.push(format!(
                "product {} has negative demo_credit_cost",
                product.id
            ));
        }
        // Duration prices: absent/0 is the legacy fallback and loads
        // fine; negative is never valid.
        if product.price_90_credits < 0 {
            errors.push(format!(
                "product {} has negative price_90_credits",
                product.id
            ));
        }
        if product.price_180_credits < 0 {
            errors.push(format!(
                "product {} has negative price_180_credits",
                product.id
            ));
        }
    }
    for wallet in &db.wallets {
        if !user_ids.contains(wallet.user_id.as_str()) {
            errors.push(format!("wallet references missing user {}", wallet.user_id));
        }
        if wallet.demo_credit_balance < 0 {
            errors.push(format!("wallet {} has negative balance", wallet.user_id));
        }
    }
    for entry in &db.ledger {
        if !user_ids.contains(entry.user_id.as_str()) {
            errors.push(format!("ledger {} references missing user", entry.id));
        }
        if entry.balance_after < 0 {
            errors.push(format!("ledger {} has negative balance_after", entry.id));
        }
    }
    for run in &db.simulations {
        if !user_ids.contains(run.user_id.as_str()) {
            errors.push(format!("run {} references missing user", run.id));
        }
        if let Err(e) = amount_to_micro(run.simulated_usdt_amount) {
            errors.push(format!("run {} amount: {e}", run.id));
        }
        // Absent duration_days already defaulted to 90 on load; any
        // other stored value than 90/180 is invalid.
        if !matches!(run.duration_days, 90 | 180) {
            errors.push(format!(
                "run {} has invalid duration_days {}",
                run.id, run.duration_days
            ));
        }
    }
    for plan in &db.plans {
        if let Err(e) = decimal_to_micro(&plan.price_amount) {
            errors.push(format!("plan {} price: {e}", plan.id));
        }
    }
    for invoice in &db.invoices {
        if !user_ids.contains(invoice.user_id.as_str()) {
            errors.push(format!("invoice {} references missing user", invoice.id));
        }
        if let Err(e) = decimal_to_micro(&invoice.amount) {
            errors.push(format!("invoice {} amount: {e}", invoice.id));
        }
        if invoice.provider_is_test_double && invoice.payment_address.is_some() {
            errors.push(format!(
                "invoice {} is a test double but carries a payment address",
                invoice.id
            ));
        }
    }
    for sub in &db.user_subscriptions {
        if !user_ids.contains(sub.user_id.as_str()) {
            errors.push(format!("subscription {} references missing user", sub.id));
        }
    }
    for transfer in &db.transfers {
        // Sender/receiver may dangle (rows retained after account
        // deletion for counterparty holdings), so no user check here.
        if let Err(e) = amount_to_micro(transfer.amount) {
            errors.push(format!("transfer {} amount: {e}", transfer.id));
        }
        if transfer.amount <= 0.0 {
            errors.push(format!("transfer {} has non-positive amount", transfer.id));
        }
        let combo_ok = matches!(
            (transfer.source.as_str(), transfer.network.is_some()),
            ("holding", true) | ("balance", false)
        );
        if !combo_ok || transfer.status != "completed" {
            errors.push(format!(
                "transfer {} has invalid source/network/status",
                transfer.id
            ));
        }
    }
    for message in &db.messages {
        if !user_ids.contains(message.user_id.as_str()) {
            errors.push(format!("message {} references missing user", message.id));
        }
    }
    if !db.sessions.is_empty() {
        warnings.push(format!(
            "{} session(s) will not be imported; users must authenticate again",
            db.sessions.len()
        ));
    }
    if !db.password_resets.is_empty() {
        warnings.push(format!(
            "{} password-reset token(s) will not be imported",
            db.password_resets.len()
        ));
    }
    let counts = vec![
        ("users".into(), db.users.len()),
        ("products".into(), db.products.len()),
        ("networks".into(), db.networks.len()),
        ("wallets".into(), db.wallets.len()),
        ("ledger".into(), db.ledger.len()),
        ("credit_requests".into(), db.credit_requests.len()),
        ("simulations".into(), db.simulations.len()),
        ("testnet_records".into(), db.testnet_records.len()),
        ("plans".into(), db.plans.len()),
        ("invoices".into(), db.invoices.len()),
        ("notifications".into(), db.notifications.len()),
        ("announcements".into(), db.announcements.len()),
        ("audit_logs".into(), db.audit_logs.len()),
        ("idempotency".into(), db.idempotency.len()),
        ("user_subscriptions".into(), db.user_subscriptions.len()),
        ("messages".into(), db.messages.len()),
        ("transfers".into(), db.transfers.len()),
        ("sessions_excluded".into(), db.sessions.len()),
        ("password_resets_excluded".into(), db.password_resets.len()),
    ];
    (
        Some(db),
        ImportReport {
            checksum,
            counts,
            errors,
            warnings,
        },
    )
}

pub fn dry_run(source: &Path) -> Result<ImportReport, String> {
    let bytes = std::fs::read(source).map_err(|e| e.to_string())?;
    let (_, report) = validate_source(&bytes);
    Ok(report)
}

pub fn apply(
    source: &Path,
    target_db: &Path,
    expected_checksum: &str,
) -> Result<ImportReport, String> {
    let bytes = std::fs::read(source).map_err(|e| e.to_string())?;
    let (db, report) = validate_source(&bytes);
    if report.checksum != expected_checksum {
        return Err(format!(
            "source checksum mismatch: expected {expected_checksum}, actual {}",
            report.checksum
        ));
    }
    if !report.errors.is_empty() {
        return Err(format!("import validation failed:\n{}", report.render()));
    }
    let mut db = db.ok_or("import source could not be parsed")?;
    // Never import live sessions/reset tokens or known dev credentials.
    db.sessions.clear();
    db.password_resets.clear();
    // Legacy idempotency records carry no payload fingerprint; replaying
    // them would be unsafe, so they are not imported (M1).
    db.idempotency.clear();
    for user in db.users.iter_mut() {
        if is_reserved_seeded_email(&user.email) {
            user.status = "suspended".into();
            user.password_hash = None;
        }
    }
    let database = Database::open(target_db)?;
    if !database.is_empty()? {
        return Err("target database is not clean; import refused".to_string());
    }
    let counts_json = serde_json::to_string(
        &report
            .counts
            .iter()
            .cloned()
            .collect::<std::collections::HashMap<_, _>>(),
    )
    .unwrap_or_default();
    let mut conn = database.conn.lock().unwrap();
    let tx = conn
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .map_err(|e| e.to_string())?;
    let already: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM import_records WHERE source_checksum=?1",
            params![report.checksum],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if already > 0 {
        return Err("this source was already imported; repeated apply refused".to_string());
    }
    // Clean-target re-check inside the write transaction, across every
    // table (H3): a concurrent writer between the pre-check and here
    // must cause refusal, never a diff-overwrite.
    let existing_rows: i64 = tx
        .query_row(
            "SELECT (SELECT COUNT(*) FROM users)+(SELECT COUNT(*) FROM products)
             +(SELECT COUNT(*) FROM networks)+(SELECT COUNT(*) FROM wallets)
             +(SELECT COUNT(*) FROM ledger_entries)+(SELECT COUNT(*) FROM plans)
             +(SELECT COUNT(*) FROM invoices)+(SELECT COUNT(*) FROM audit_logs)
             +(SELECT COUNT(*) FROM system_settings)+(SELECT COUNT(*) FROM announcements)
             +(SELECT COUNT(*) FROM import_records)",
            [],
            |row| row.get(0),
        )
        .map_err(|e| e.to_string())?;
    if existing_rows > 0 {
        return Err("target database is not clean; import refused".to_string());
    }
    if db.products.is_empty() {
        crate::seed::seed_catalogue(&mut db);
    }
    let empty = load_db(&tx)?;
    sync_diff(&tx, &empty, &db)?;
    tx.execute(
        "INSERT INTO import_records(id, source_checksum, source_name, record_counts_json, imported_at) VALUES (?1,?2,?3,?4,?5)",
        params![
            crate::models::new_id(),
            report.checksum,
            source.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            counts_json,
            crate::models::now().to_rfc3339()
        ],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    drop(conn);
    database.verify_integrity()?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::*;
    use crate::store::Store;

    fn synthetic_legacy() -> (std::path::PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("tetherlab-6d-import-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut db = Db::default();
        crate::seed::seed_catalogue(&mut db);
        db.users.push(UserRecord {
            id: "u-import".into(),
            email: "import@example.com".into(),
            full_name: "Import Tester".into(),
            role: Role::User,
            status: "active".into(),
            email_verified: false,
            auth_provider: "local".into(),
            password_hash: Some("$argon2id$synthetic-import".into()),
            firebase_subject: None,
            google_subject: None,
            avatar_url: None,
            google_linked_at: None,
            last_google_login_at: None,
            google_identity_json: None,
            google_login_count: 0,
            auth_version: 2,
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
        db.apply_credit_delta("u-import", 250, "grant", "synthetic", None, None)
            .unwrap();
        db.sessions.push(SessionRecord {
            id: "s-old".into(),
            user_id: "u-import".into(),
            refresh_hash: "old-hash".into(),
            previous_refresh_hashes: vec![],
            auth_version: 2,
            client_type: "browser".into(),
            last_rotated_at: None,
            created_at: now(),
            expires_at: now() + chrono::Duration::hours(1),
            last_used_at: now(),
            revoked_at: None,
        });
        let path = dir.join("legacy.json");
        let text = serde_json::to_string(&db).unwrap();
        std::fs::write(&path, &text).unwrap();
        (path, sha256_hex(text.as_bytes()))
    }

    #[test]
    fn dry_run_validates_without_writes_and_apply_imports() {
        let (source, checksum) = synthetic_legacy();
        let report = dry_run(&source).unwrap();
        assert!(report.errors.is_empty(), "{}", report.render());
        assert_eq!(report.checksum, checksum);
        let target = source.with_extension("db");
        assert!(!target.exists(), "dry-run must not create the database");
        // Wrong checksum refused.
        assert!(apply(&source, &target, "deadbeef").is_err());
        let report = apply(&source, &target, &checksum).unwrap();
        assert!(report.errors.is_empty());
        // Source preserved byte-identical.
        assert_eq!(sha256_hex(&std::fs::read(&source).unwrap()), checksum);
        let store = Store::load(target.clone());
        let db = store.read_db();
        let user = db.users.iter().find(|u| u.id == "u-import").unwrap();
        assert_eq!(
            user.password_hash.as_deref(),
            Some("$argon2id$synthetic-import")
        );
        assert_eq!(user.auth_version, 2);
        assert_eq!(
            db.wallets
                .iter()
                .find(|w| w.user_id == "u-import")
                .unwrap()
                .demo_credit_balance,
            250
        );
        assert_eq!(db.ledger.len(), 1);
        // Sessions never imported.
        assert!(db.sessions.is_empty());
        drop(db);
        // Repeated apply refused (target not clean / already imported).
        assert!(apply(&source, &target, &checksum).is_err());
    }

    #[test]
    fn invalid_legacy_sources_rejected() {
        let dir = std::env::temp_dir().join(format!("tetherlab-6d-import-bad-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Duplicate identity + missing relationship + excess precision.
        let mut db = Db::default();
        crate::seed::seed_catalogue(&mut db);
        db.products.push(Product {
            id: new_id(),
            name: "Bad precision".into(),
            network: "trc20".into(),
            simulated_usdt_amount: 1.0000001,
            demo_credit_cost: 1,
            price_90_credits: 1,
            price_180_credits: -5,
            description: String::new(),
            icon: "zap".into(),
            active: true,
            sort_order: 1,
            created_at: now(),
            updated_at: now(),
        });
        db.wallets.push(Wallet {
            user_id: "ghost".into(),
            demo_credit_balance: 10,
            updated_at: now(),
        });
        let path = dir.join("bad.json");
        std::fs::write(&path, serde_json::to_string(&db).unwrap()).unwrap();
        let report = dry_run(&path).unwrap();
        assert!(!report.errors.is_empty());
        assert!(report.errors.iter().any(|e| e.contains("missing user")));
        assert!(report.errors.iter().any(|e| e.contains("precision")));
        assert!(report
            .errors
            .iter()
            .any(|e| e.contains("negative price_180_credits")));
        // Unsupported field.
        let path2 = dir.join("bad2.json");
        std::fs::write(&path2, "{\"users\":[],\"surprise\":true}").unwrap();
        let report2 = dry_run(&path2).unwrap();
        assert!(report2.errors.iter().any(|e| e.contains("unsupported")));
        // Not JSON at all.
        let path3 = dir.join("bad3.json");
        std::fs::write(&path3, "nope").unwrap();
        assert!(!dry_run(&path3).unwrap().errors.is_empty());
    }
}
