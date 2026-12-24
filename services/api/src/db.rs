//! Phase 6D relational persistence (SQLite).
//!
//! PostgreSQL is the preferred future production database, but no
//! PostgreSQL/Docker/Podman runtime exists in the ₹0 local environment;
//! SQLite 3.45 is present and rusqlite (bundled) is available offline.
//! SQLite gives real ACID transactions, foreign keys, unique/check
//! constraints and same-host multi-process coordination via WAL +
//! BEGIN IMMEDIATE. It is NOT a distributed/multi-instance database and
//! no such claim is made. Schema/SQL is kept portable in shape so a
//! PostgreSQL port is a driver/dialect change, not a redesign.
//!
//! The domain `Db` struct remains the in-memory working model. Every
//! mutation runs inside one SQL transaction: reload current state from
//! relational tables, run the business closure, diff-write only changed
//! rows (ledger/audit are insert-only), commit. There is no whole-state
//! JSON/blob column and no JSON fallback on database failure.

use crate::models::*;
use crate::store::Db;
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub type DbResult<T> = Result<T, String>;

pub fn restrict_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        for suffix in ["-wal", "-shm"] {
            let side = format!("{}{suffix}", path.display());
            let _ = std::fs::set_permissions(&side, std::fs::Permissions::from_mode(0o600));
        }
    }
}

fn e(err: rusqlite::Error) -> String {
    err.to_string()
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn ts(value: DateTime<Utc>) -> String {
    value.to_rfc3339()
}
fn ts_opt(value: Option<DateTime<Utc>>) -> Option<String> {
    value.map(ts)
}
fn parse_ts(value: &str) -> DbResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value)
        .map(|d| d.with_timezone(&Utc))
        .map_err(|err| format!("invalid stored timestamp: {err}"))
}
fn parse_ts_opt(value: Option<String>) -> DbResult<Option<DateTime<Utc>>> {
    value.as_deref().map(parse_ts).transpose()
}

/// USDT is stored as integer micro-units (6 dp). Values that
/// are not exactly representable are rejected, never silently rounded.
pub fn amount_to_micro(amount: f64) -> DbResult<i64> {
    if !amount.is_finite() || amount < 0.0 {
        return Err(format!("invalid amount: {amount}"));
    }
    let micro = amount * 1_000_000.0;
    if (micro - micro.round()).abs() > 0.001 || micro > i64::MAX as f64 {
        return Err(format!(
            "amount {amount} exceeds 6-decimal precision or range"
        ));
    }
    Ok(micro.round() as i64)
}
pub fn micro_to_amount(micro: i64) -> f64 {
    micro as f64 / 1_000_000.0
}

/// Exact decimal-string to micro-units for plan/invoice amounts.
pub fn decimal_to_micro(value: &str) -> DbResult<i64> {
    let value = value.trim();
    if value.is_empty() || value.starts_with('-') || value.starts_with('+') {
        return Err(format!("invalid decimal amount: {value:?}"));
    }
    let (whole, frac) = match value.split_once('.') {
        Some((w, f)) => (w, f),
        None => (value, ""),
    };
    if whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !frac.bytes().all(|b| b.is_ascii_digit())
        || frac.len() > 6
    {
        return Err(format!("invalid decimal amount: {value:?}"));
    }
    let whole: i64 = whole
        .parse()
        .map_err(|_| format!("decimal amount overflow: {value:?}"))?;
    let frac_padded = format!("{frac:0<6}");
    let frac_value: i64 = if frac.is_empty() {
        0
    } else {
        frac_padded
            .parse()
            .map_err(|_| "invalid fraction".to_string())?
    };
    whole
        .checked_mul(1_000_000)
        .and_then(|w| w.checked_add(frac_value))
        .ok_or_else(|| format!("decimal amount overflow: {value:?}"))
}

const MIGRATION_1: &str = include_str!("../migrations/0001_initial_relational_schema.sql");
const MIGRATION_2: &str = include_str!("../migrations/0002_coordination_and_payment_events.sql");

pub const MIGRATION_3: &str = include_str!("../migrations/0003_append_only_payment_events.sql");

const MIGRATION_5: &str = include_str!("../migrations/0005_credit_purchase.sql");
const MIGRATION_6: &str = include_str!("../migrations/0006_user_ip_device_geo.sql");
const MIGRATION_7: &str = include_str!("../migrations/0007_subscriptions_messages.sql");
const MIGRATION_8: &str = include_str!("../migrations/0008_announcement_schedule.sql");
const MIGRATION_9: &str = include_str!("../migrations/0009_duration_pricing.sql");
const MIGRATION_10: &str = include_str!("../migrations/0010_google_subject.sql");
const MIGRATION_11: &str = include_str!("../migrations/0011_google_identity.sql");
const MIGRATION_12: &str = include_str!("../migrations/0012_transfers.sql");

fn migrations() -> Vec<(i64, &'static str, &'static str)> {
    vec![
        (1, "initial_relational_schema", MIGRATION_1),
        (2, "coordination_and_payment_events", MIGRATION_2),
        (3, "append_only_payment_events", MIGRATION_3),
        // 0004_external_identities.sql is present but not yet wired in.
        (5, "credit_purchase", MIGRATION_5),
        (6, "user_ip_device_geo", MIGRATION_6),
        (7, "subscriptions_messages", MIGRATION_7),
        (8, "announcement_schedule", MIGRATION_8),
        (9, "duration_pricing", MIGRATION_9),
        (10, "google_subject", MIGRATION_10),
        (11, "google_identity", MIGRATION_11),
        (12, "transfers", MIGRATION_12),
    ]
}

pub struct Database {
    pub conn: Mutex<Connection>,
    #[allow(dead_code)] // operator/status surface
    pub path: PathBuf,
    last_data_version: Mutex<i64>,
    pub created_new: bool,
}

impl Database {
    pub fn open(path: &Path) -> DbResult<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
        }
        // An existing zero-byte file is corruption/truncation, not a fresh
        // install: refuse instead of silently reseeding (Phase 6D H4).
        let created_new = !path.exists();
        if !created_new {
            let len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
            if len == 0 {
                return Err(format!(
                    "database file {path:?} exists but is empty (possible truncation); refusing to reseed"
                ));
            }
        }
        let conn = Connection::open(path).map_err(e)?;
        Self::configure(&conn)?;
        let db = Self {
            conn: Mutex::new(conn),
            path: path.to_path_buf(),
            last_data_version: Mutex::new(0),
            created_new,
        };
        db.migrate()?;
        db.verify_integrity()?;
        restrict_permissions(path);
        let version = db.data_version()?;
        *db.last_data_version.lock().unwrap() = version;
        Ok(db)
    }

    fn configure(conn: &Connection) -> DbResult<()> {
        conn.busy_timeout(std::time::Duration::from_millis(5_000))
            .map_err(e)?;
        conn.pragma_update(None, "journal_mode", "WAL").map_err(e)?;
        conn.pragma_update(None, "foreign_keys", "ON").map_err(e)?;
        conn.pragma_update(None, "synchronous", "FULL").map_err(e)?;
        conn.pragma_update(None, "journal_size_limit", 67_108_864)
            .map_err(e)?;
        // Append-only triggers must also fire for INSERT OR REPLACE.
        conn.pragma_update(None, "recursive_triggers", "ON")
            .map_err(e)?;
        Ok(())
    }

    pub fn data_version(&self) -> DbResult<i64> {
        let conn = self.conn.lock().unwrap();
        conn.query_row("PRAGMA data_version", [], |row| row.get(0))
            .map_err(e)
    }

    /// True when another connection/process committed since our snapshot.
    pub fn changed_externally(&self) -> bool {
        match self.data_version() {
            Ok(version) => version != *self.last_data_version.lock().unwrap(),
            Err(_) => true,
        }
    }

    #[cfg(test)]
    pub fn mark_current(&self) {
        if let Ok(version) = self.data_version() {
            *self.last_data_version.lock().unwrap() = version;
        }
    }

    /// Record the exact data_version captured while the snapshot was loaded
    /// under lock; never sample it after releasing the lock (Phase 6D H1).
    pub fn mark_version(&self, version: i64) {
        *self.last_data_version.lock().unwrap() = version;
    }

    /// Load a cross-table consistent snapshot inside a read transaction,
    /// returning the data_version captured before the snapshot (H1/H2).
    pub fn load_snapshot(&self) -> DbResult<(Db, i64)> {
        let mut conn = self.conn.lock().unwrap();
        let version: i64 = conn
            .query_row("PRAGMA data_version", [], |row| row.get(0))
            .map_err(e)?;
        let tx = conn.transaction().map_err(e)?;
        let db = load_db(&tx)?;
        tx.commit().map_err(e)?;
        Ok((db, version))
    }

    pub fn migrate(&self) -> DbResult<Vec<i64>> {
        let mut conn = self.conn.lock().unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                checksum TEXT NOT NULL,
                applied_at TEXT NOT NULL
            );",
        )
        .map_err(e)?;
        let mut applied_now = Vec::new();
        for (version, name, sql) in migrations() {
            let checksum = sha256_hex(sql.as_bytes());
            let existing: Option<(String, String)> = conn
                .query_row(
                    "SELECT name, checksum FROM schema_migrations WHERE version = ?1",
                    params![version],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(e)?;
            match existing {
                Some((existing_name, existing_checksum)) => {
                    if existing_name != name || existing_checksum != checksum {
                        return Err(format!(
                            "migration {version} checksum mismatch: applied migration was modified; refusing to start"
                        ));
                    }
                }
                None => {
                    // Table-rebuild migrations (0004, 0009) need FK
                    // enforcement off around the transaction — the
                    // pragma is a no-op inside one — and a
                    // foreign_key_check before re-enabling it, per
                    // SQLite's recommended rebuild procedure.
                    conn.pragma_update(None, "foreign_keys", "OFF").map_err(e)?;
                    let result = (|| -> DbResult<()> {
                        let tx = conn
                            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                            .map_err(e)?;
                        tx.execute_batch(sql).map_err(|err| {
                            format!(
                                "migration {version} ({name}) failed and was rolled back: {err}"
                            )
                        })?;
                        tx.execute(
                            "INSERT INTO schema_migrations(version, name, checksum, applied_at)
                             VALUES (?1, ?2, ?3, ?4)",
                            params![version, name, checksum, ts(now())],
                        )
                        .map_err(e)?;
                        let violations: i64 = tx
                            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                                row.get(0)
                            })
                            .map_err(e)?;
                        if violations > 0 {
                            return Err(format!(
                                "migration {version} ({name}) left {violations} foreign key violation(s); rolled back"
                            ));
                        }
                        tx.commit().map_err(e)?;
                        Ok(())
                    })();
                    conn.pragma_update(None, "foreign_keys", "ON").map_err(e)?;
                    result?;
                    applied_now.push(version);
                }
            }
        }
        // Unknown newer schema: fail closed rather than guessing.
        let max_applied: Option<i64> = conn
            .query_row("SELECT MAX(version) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .map_err(e)?;
        let known_max = migrations().iter().map(|m| m.0).max().unwrap_or(0);
        if let Some(max_applied) = max_applied {
            if max_applied > known_max {
                return Err(format!(
                    "database schema version {max_applied} is newer than this build supports ({known_max}); refusing to start"
                ));
            }
        }
        Ok(applied_now)
    }

    pub fn migration_status(&self) -> DbResult<Vec<(i64, String, String)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare("SELECT version, name, applied_at FROM schema_migrations ORDER BY version")
            .map_err(e)?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .map_err(e)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(e)?);
        }
        Ok(out)
    }

    pub fn verify_integrity(&self) -> DbResult<()> {
        let conn = self.conn.lock().unwrap();
        let result: String = conn
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .map_err(e)?;
        if result != "ok" {
            return Err(format!(
                "database integrity_check failed: {result}; refusing to start, no reset performed"
            ));
        }
        let violations: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
                row.get(0)
            })
            .map_err(e)?;
        if violations > 0 {
            return Err(format!(
                "database foreign_key_check found {violations} violation(s); refusing to start"
            ));
        }
        Ok(())
    }

    pub fn is_empty(&self) -> DbResult<bool> {
        let conn = self.conn.lock().unwrap();
        let count: i64 = conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM users) + (SELECT COUNT(*) FROM products)",
                [],
                |row| row.get(0),
            )
            .map_err(e)?;
        Ok(count == 0)
    }

    pub fn table_counts(&self) -> DbResult<Vec<(String, i64)>> {
        let conn = self.conn.lock().unwrap();
        let tables = [
            "users",
            "sessions",
            "password_resets",
            "products",
            "networks",
            "wallets",
            "ledger_entries",
            "credit_requests",
            "simulations",
            "testnet_records",
            "plans",
            "invoices",
            "payment_events",
            "notifications",
            "announcements",
            "audit_logs",
            "idempotency_records",
            "rate_limit_events",
            "sse_leases",
            "device_history",
            "user_subscriptions",
            "messages",
            "transfers",
        ];
        let mut out = Vec::new();
        for table in tables {
            let count: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .map_err(e)?;
            out.push((table.to_string(), count));
        }
        Ok(out)
    }

    /// Consistent online backup via the SQLite backup API. Destination
    /// must not exist; partial output is removed on failure.
    pub fn backup_to(&self, dest: &Path) -> DbResult<String> {
        if dest.exists() {
            return Err(format!("backup destination already exists: {dest:?}"));
        }
        if let Some(parent) = dest.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
            }
        }
        create_exclusive(dest)?;
        let result = (|| -> DbResult<()> {
            let src = self.conn.lock().unwrap();
            let mut dst = Connection::open(dest).map_err(e)?;
            {
                let backup = rusqlite::backup::Backup::new(&src, &mut dst).map_err(e)?;
                backup
                    .run_to_completion(100, std::time::Duration::from_millis(10), None)
                    .map_err(e)?;
            }
            let check: String = dst
                .query_row("PRAGMA integrity_check", [], |row| row.get(0))
                .map_err(e)?;
            if check != "ok" {
                return Err(format!("backup integrity_check failed: {check}"));
            }
            Ok(())
        })();
        if let Err(err) = result {
            let _ = std::fs::remove_file(dest);
            return Err(err);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(dest, std::fs::Permissions::from_mode(0o600));
        }
        let bytes = std::fs::read(dest).map_err(|err| err.to_string())?;
        Ok(sha256_hex(&bytes))
    }
}

/// Restore a backup into a brand-new target file. Never overwrites an
/// existing database; validates integrity, foreign keys and schema
/// version before reporting success.
/// Atomically create the destination (O_EXCL) with 0600 before any backup
/// bytes land, closing the overwrite/permission windows (Phase 6D M4).
fn create_exclusive(dest: &Path) -> DbResult<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(dest).map(|_| ()).map_err(|err| {
        format!("destination already exists or cannot be created exclusively: {dest:?}: {err}")
    })
}

pub fn restore_backup(src: &Path, dest: &Path) -> DbResult<String> {
    if !src.exists() {
        return Err(format!("backup source does not exist: {src:?}"));
    }
    if dest.exists() {
        return Err(format!(
            "restore destination already exists, refusing to overwrite: {dest:?}"
        ));
    }
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
        }
    }
    create_exclusive(dest)?;
    let result = (|| -> DbResult<()> {
        let src_conn = Connection::open_with_flags(src, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(e)?;
        let check: String = src_conn
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .map_err(e)?;
        if check != "ok" {
            return Err(format!("backup integrity_check failed: {check}"));
        }
        let mut dst = Connection::open(dest).map_err(e)?;
        {
            let backup = rusqlite::backup::Backup::new(&src_conn, &mut dst).map_err(e)?;
            backup
                .run_to_completion(100, std::time::Duration::from_millis(10), None)
                .map_err(e)?;
        }
        drop(dst);
        // Full open runs migration checksum + integrity + FK validation.
        let restored = Database::open(dest)?;
        restored.verify_integrity()?;
        Ok(())
    })();
    if let Err(err) = result {
        let _ = std::fs::remove_file(dest);
        let _ = std::fs::remove_file(format!("{}-wal", dest.display()));
        let _ = std::fs::remove_file(format!("{}-shm", dest.display()));
        return Err(err);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(dest, std::fs::Permissions::from_mode(0o600));
    }
    let bytes = std::fs::read(dest).map_err(|err| err.to_string())?;
    Ok(sha256_hex(&bytes))
}

// ---------------------------------------------------------------------------
// Load: relational rows -> domain Db
// ---------------------------------------------------------------------------

fn bool_col(v: i64) -> bool {
    v != 0
}

pub fn load_db(conn: &Connection) -> DbResult<Db> {
    let mut db = Db::default();
    {
        let mut stmt = conn
            .prepare("SELECT id,email,full_name,role,status,email_verified,auth_provider,password_hash,firebase_subject,auth_version,subscription_tier,subscription_expires_at,is_demonstration_account,created_at,last_login_at,registration_ip,last_login_ip,last_seen_ip,last_seen_at,last_device_json,last_device_at,geo_country,geo_region,geo_city,geo_ip,google_subject,avatar_url,google_linked_at,last_google_login_at,google_identity_json,google_login_count FROM users ORDER BY rowid")
            .map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, i64>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, Option<String>>(11)?,
                    row.get::<_, i64>(12)?,
                    row.get::<_, String>(13)?,
                    row.get::<_, Option<String>>(14)?,
                    row.get::<_, Option<String>>(15)?,
                    row.get::<_, Option<String>>(16)?,
                    row.get::<_, Option<String>>(17)?,
                    row.get::<_, Option<String>>(18)?,
                    row.get::<_, Option<String>>(19)?,
                    row.get::<_, Option<String>>(20)?,
                    row.get::<_, Option<String>>(21)?,
                    row.get::<_, Option<String>>(22)?,
                    row.get::<_, Option<String>>(23)?,
                    row.get::<_, Option<String>>(24)?,
                    row.get::<_, Option<String>>(25)?,
                    row.get::<_, Option<String>>(26)?,
                    row.get::<_, Option<String>>(27)?,
                    row.get::<_, Option<String>>(28)?,
                    row.get::<_, Option<String>>(29)?,
                    row.get::<_, Option<i64>>(30)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.users.push(UserRecord {
                id: r.0,
                email: r.1,
                full_name: r.2,
                role: Role::parse(&r.3).ok_or_else(|| format!("invalid stored role {}", r.3))?,
                status: r.4,
                email_verified: bool_col(r.5),
                auth_provider: r.6,
                password_hash: r.7,
                firebase_subject: r.8,
                auth_version: u64::try_from(r.9)
                    .map_err(|_| "negative auth_version".to_string())?,
                subscription_tier: r.10,
                subscription_expires_at: parse_ts_opt(r.11)?,
                is_demonstration_account: bool_col(r.12),
                created_at: parse_ts(&r.13)?,
                last_login_at: parse_ts_opt(r.14)?,
                registration_ip: r.15,
                last_login_ip: r.16,
                last_seen_ip: r.17,
                last_seen_at: parse_ts_opt(r.18)?,
                last_device: r.19.as_deref().and_then(|j| serde_json::from_str(j).ok()),
                last_device_at: parse_ts_opt(r.20)?,
                geo_country: r.21,
                geo_region: r.22,
                geo_city: r.23,
                geo_ip: r.24,
                google_subject: r.25,
                avatar_url: r.26,
                google_linked_at: parse_ts_opt(r.27)?,
                last_google_login_at: parse_ts_opt(r.28)?,
                google_identity_json: r.29,
                google_login_count: r.30.unwrap_or(0),
            });
        }
    }
    {
        let mut stmt = conn
            .prepare("SELECT id,user_id,refresh_hash,auth_version,client_type,last_rotated_at,created_at,expires_at,last_used_at,revoked_at FROM sessions ORDER BY rowid")
            .map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, Option<String>>(9)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            let mut previous = Vec::new();
            let mut stmt2 = conn
                .prepare("SELECT refresh_hash FROM session_previous_refresh_hashes WHERE session_id=?1 ORDER BY position")
                .map_err(e)?;
            let hashes = stmt2
                .query_map(params![r.0], |row| row.get::<_, String>(0))
                .map_err(e)?;
            for hash in hashes {
                previous.push(hash.map_err(e)?);
            }
            db.sessions.push(SessionRecord {
                id: r.0,
                user_id: r.1,
                refresh_hash: r.2,
                previous_refresh_hashes: previous,
                auth_version: u64::try_from(r.3)
                    .map_err(|_| "negative auth_version".to_string())?,
                client_type: r.4,
                last_rotated_at: parse_ts_opt(r.5)?,
                created_at: parse_ts(&r.6)?,
                expires_at: parse_ts(&r.7)?,
                last_used_at: parse_ts(&r.8)?,
                revoked_at: parse_ts_opt(r.9)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,user_id,token_hash,expires_at,used_at,created_at FROM password_resets ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, String>(5)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.password_resets.push(PasswordResetRecord {
                id: r.0,
                user_id: r.1,
                token_hash: r.2,
                expires_at: parse_ts(&r.3)?,
                used_at: parse_ts_opt(r.4)?,
                created_at: parse_ts(&r.5)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,label,standard,testnet_name,chain_id,explorer_url,faucet_url,official_test_token_contract,official_test_token_note,broadcast_available,enabled FROM networks ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, Option<i64>>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, i64>(9)?,
                    row.get::<_, i64>(10)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.networks.push(NetworkConfig {
                id: r.0,
                label: r.1,
                standard: r.2,
                testnet_name: r.3,
                chain_id: r.4,
                explorer_url: r.5,
                faucet_url: r.6,
                official_test_token_contract: r.7,
                official_test_token_note: r.8,
                broadcast_available: bool_col(r.9),
                enabled: bool_col(r.10),
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,name,network,simulated_usdt_micro,demo_credit_cost,price_90_credits,price_180_credits,description,icon,active,sort_order,created_at,updated_at FROM products ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, i64>(9)?,
                    row.get::<_, i64>(10)?,
                    row.get::<_, String>(11)?,
                    row.get::<_, String>(12)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            let mut product = Product {
                id: r.0,
                name: r.1,
                network: r.2,
                simulated_usdt_amount: micro_to_amount(r.3),
                demo_credit_cost: r.4,
                price_90_credits: r.5,
                price_180_credits: r.6,
                description: r.7,
                icon: r.8,
                active: bool_col(r.9),
                sort_order: r.10,
                created_at: parse_ts(&r.11)?,
                updated_at: parse_ts(&r.12)?,
            };
            // 0-price rows (pre-migration/manual) materialize their
            // fallback prices; demo_credit_cost re-syncs to price_90.
            product.normalize_prices();
            db.products.push(product);
        }
    }
    {
        let mut stmt = conn
            .prepare("SELECT user_id,demo_credit_balance,updated_at FROM wallets ORDER BY rowid")
            .map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.wallets.push(Wallet {
                user_id: r.0,
                demo_credit_balance: r.1,
                updated_at: parse_ts(&r.2)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,user_id,entry_type,amount,balance_after,reason,reference_id,actor_id,created_at FROM ledger_entries ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, String>(8)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.ledger.push(LedgerEntry {
                id: r.0,
                user_id: r.1,
                entry_type: r.2,
                amount: r.3,
                balance_after: r.4,
                reason: r.5,
                reference_id: r.6,
                actor_id: r.7,
                created_at: parse_ts(&r.8)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,user_id,amount,usdt_amount,tx_hash,wallet_address_shown,payment_network,screenshot_file,screenshot_mime,reason,status,reviewed_by,review_note,created_at,reviewed_at FROM credit_requests ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, Option<f64>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, Option<String>>(11)?,
                    row.get::<_, Option<String>>(12)?,
                    row.get::<_, String>(13)?,
                    row.get::<_, Option<String>>(14)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.credit_requests.push(CreditRequest {
                id: r.0,
                user_id: r.1,
                amount: r.2,
                usdt_amount: r.3,
                tx_hash: r.4,
                wallet_address_shown: r.5,
                payment_network: r.6,
                screenshot_file: r.7,
                screenshot_mime: r.8,
                reason: r.9,
                status: r.10,
                reviewed_by: r.11,
                review_note: r.12,
                created_at: parse_ts(&r.13)?,
                reviewed_at: parse_ts_opt(r.14)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,reference,user_id,product_id,product_name,network,mode,simulated_usdt_micro,demo_credits_spent,duration_days,status,created_at FROM simulations ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, i64>(7)?,
                    row.get::<_, i64>(8)?,
                    row.get::<_, i64>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, String>(11)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            let mut steps = Vec::new();
            let mut stmt2 = conn.prepare("SELECT label,detail,at_offset_ms FROM simulation_steps WHERE simulation_id=?1 ORDER BY position").map_err(e)?;
            let step_rows = stmt2
                .query_map(params![r.0], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                })
                .map_err(e)?;
            for step in step_rows {
                let s = step.map_err(e)?;
                steps.push(SimulationStep {
                    label: s.0,
                    detail: s.1,
                    at_offset_ms: s.2,
                });
            }
            db.simulations.push(SimulationRun {
                id: r.0,
                reference: r.1,
                user_id: r.2,
                product_id: r.3,
                product_name: r.4,
                network: r.5,
                mode: r.6,
                simulated_usdt_amount: micro_to_amount(r.7),
                demo_credits_spent: r.8,
                duration_days: r.9,
                status: r.10,
                steps,
                created_at: parse_ts(&r.11)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,user_id,network,mode,status,tx_hash,confirmations,note,created_at FROM testnet_records ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<i64>>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.testnet_records.push(TestnetRecord {
                id: r.0,
                user_id: r.1,
                network: r.2,
                mode: r.3,
                status: r.4,
                tx_hash: r.5,
                confirmations: r.6,
                note: r.7,
                created_at: parse_ts(&r.8)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,name,tier,duration_days,price_amount,price_currency,description,active,price_credits,credits_included,features,popular,sort_order FROM plans ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, i64>(7)?,
                    row.get::<_, i64>(8)?,
                    row.get::<_, i64>(9)?,
                    row.get::<_, Option<String>>(10)?,
                    row.get::<_, i64>(11)?,
                    row.get::<_, i64>(12)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.plans.push(SubscriptionPlan {
                id: r.0,
                name: r.1,
                tier: r.2,
                duration_days: r.3,
                price_amount: r.4,
                price_currency: r.5,
                description: r.6,
                active: bool_col(r.7),
                price_credits: r.8,
                credits_included: r.9,
                features_text: r.10.unwrap_or_default(),
                popular: bool_col(r.11),
                sort_order: r.12,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,user_id,plan_id,plan_name,status,source,credits_paid,started_at,expires_at,created_at,updated_at FROM user_subscriptions ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.user_subscriptions.push(UserSubscription {
                id: r.0,
                user_id: r.1,
                plan_id: r.2,
                plan_name: r.3,
                status: r.4,
                source: r.5,
                credits_paid: r.6,
                started_at: parse_ts(&r.7)?,
                expires_at: parse_ts(&r.8)?,
                created_at: parse_ts(&r.9)?,
                updated_at: parse_ts(&r.10)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,user_id,sender,sender_id,body,read_by_user,read_by_admin,created_at FROM messages ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, String>(7)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.messages.push(SupportMessage {
                id: r.0,
                user_id: r.1,
                sender: r.2,
                sender_id: r.3,
                body: r.4,
                read_by_user: bool_col(r.5),
                read_by_admin: bool_col(r.6),
                created_at: parse_ts(&r.7)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,reference,sender_id,receiver_id,amount_micro,source,network,status,created_at FROM transfers ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.transfers.push(TransferRecord {
                id: r.0,
                reference: r.1,
                sender_id: r.2,
                receiver_id: r.3,
                amount: micro_to_amount(r.4),
                source: r.5,
                network: r.6,
                status: r.7,
                created_at: parse_ts(&r.8)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,reference,user_id,plan_id,plan_name,network,currency,amount,status,provider,provider_is_test_double,payment_address,provider_invoice_id,verification,created_at,expires_at,paid_at FROM invoices ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, i64>(10)?,
                    row.get::<_, Option<String>>(11)?,
                    row.get::<_, Option<String>>(12)?,
                    row.get::<_, String>(13)?,
                    row.get::<_, String>(14)?,
                    row.get::<_, String>(15)?,
                    row.get::<_, Option<String>>(16)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.invoices.push(PaymentInvoice {
                id: r.0,
                reference: r.1,
                user_id: r.2,
                plan_id: r.3,
                plan_name: r.4,
                network: r.5,
                currency: r.6,
                amount: r.7,
                status: r.8,
                provider: r.9,
                provider_is_test_double: bool_col(r.10),
                payment_address: r.11,
                provider_invoice_id: r.12,
                verification: r.13,
                created_at: parse_ts(&r.14)?,
                expires_at: parse_ts(&r.15)?,
                paid_at: parse_ts_opt(r.16)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,provider,invoice_id,invoice_reference,event_fingerprint,status,amount,currency,verification,created_at FROM payment_events ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.payment_events.push(PaymentEventRecord {
                id: r.0,
                provider: r.1,
                invoice_id: r.2,
                invoice_reference: r.3,
                event_fingerprint: r.4,
                status: r.5,
                amount: r.6,
                currency: r.7,
                verification: r.8,
                created_at: parse_ts(&r.9)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,user_id,title,body,kind,is_read,created_at FROM notifications ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, String>(6)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.notifications.push(NotificationItem {
                id: r.0,
                user_id: r.1,
                title: r.2,
                body: r.3,
                kind: r.4,
                read: bool_col(r.5),
                created_at: parse_ts(&r.6)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,user_id,event,ip,device_json,created_at FROM device_history ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, String>(5)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.device_history.push(DeviceHistoryEntry {
                id: r.0,
                user_id: r.1,
                event: r.2,
                ip: r.3,
                device: r.4.as_deref().and_then(|j| serde_json::from_str(j).ok()),
                created_at: parse_ts(&r.5)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,title,body,active,starts_at,ends_at,created_at,updated_at FROM announcements ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.announcements.push(Announcement {
                id: r.0,
                title: r.1,
                body: r.2,
                active: bool_col(r.3),
                starts_at: parse_ts_opt(r.4)?,
                ends_at: parse_ts_opt(r.5)?,
                created_at: parse_ts(&r.6)?,
                updated_at: parse_ts(&r.7)?,
            });
        }
    }
    {
        #[allow(clippy::type_complexity)]
        let settings: Option<(String,i64,String,String,i64,i64,i64,i64,i64,String,String,String,String)> = conn
            .query_row("SELECT app_name,maintenance_mode,maintenance_message,announcement_banner,simulator_enabled,testnet_mode_visible,crypto_payments_enabled,credit_requests_enabled,registrations_open,version,updated_at,payment_wallet_address,payment_wallet_network FROM system_settings WHERE id=1", [], |row| {
                Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?,row.get(6)?,row.get(7)?,row.get(8)?,row.get(9)?,row.get(10)?,row.get(11)?,row.get(12)?))
            })
            .optional()
            .map_err(e)?;
        if let Some(s) = settings {
            db.settings = Some(SystemSettings {
                app_name: s.0,
                maintenance_mode: bool_col(s.1),
                maintenance_message: s.2,
                announcement_banner: s.3,
                feature_flags: FeatureFlags {
                    simulator_enabled: bool_col(s.4),
                    testnet_mode_visible: bool_col(s.5),
                    crypto_payments_enabled: bool_col(s.6),
                    credit_requests_enabled: bool_col(s.7),
                    registrations_open: bool_col(s.8),
                },
                payment_wallet_address: s.11,
                payment_wallet_network: s.12,
                version: s.9,
                updated_at: parse_ts(&s.10)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT id,actor_id,actor_email,action,target_type,target_id,detail,created_at FROM audit_logs ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.audit_logs.push(AuditLogEntry {
                id: r.0,
                actor_id: r.1,
                actor_email: r.2,
                action: r.3,
                target_type: r.4,
                target_id: r.5,
                detail: r.6,
                created_at: parse_ts(&r.7)?,
            });
        }
    }
    {
        let mut stmt = conn.prepare("SELECT scope,idempotency_key,user_id,request_fingerprint,response_json,created_at,expires_at FROM idempotency_records ORDER BY rowid").map_err(e)?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ))
            })
            .map_err(e)?;
        for row in rows {
            let r = row.map_err(e)?;
            db.idempotency.push(IdempotencyRecord {
                scope: r.0,
                key: r.1,
                user_id: r.2,
                request_fingerprint: r.3,
                response_json: serde_json::from_str(&r.4)
                    .map_err(|err| format!("invalid stored idempotency response: {err}"))?,
                created_at: parse_ts(&r.5)?,
                expires_at: parse_ts_opt(r.6)?,
            });
        }
    }
    Ok(db)
}

// ---------------------------------------------------------------------------
// Diff-sync: write only changed rows inside the caller's transaction.
// Ledger/audit are insert-only; changing or deleting history aborts.
// ---------------------------------------------------------------------------

fn value_of<T: serde::Serialize>(item: &T) -> serde_json::Value {
    serde_json::to_value(item).unwrap_or(serde_json::Value::Null)
}

#[allow(clippy::too_many_arguments)]
fn sync_collection<T, K, U, D>(
    conn: &Connection,
    name: &str,
    before: &[T],
    after: &[T],
    key: K,
    append_only: bool,
    upsert: U,
    delete: D,
) -> DbResult<()>
where
    T: serde::Serialize,
    K: Fn(&T) -> String,
    U: Fn(&Connection, &T) -> DbResult<()>,
    D: Fn(&Connection, &T) -> DbResult<()>,
{
    let before_map: HashMap<String, serde_json::Value> = before
        .iter()
        .map(|item| (key(item), value_of(item)))
        .collect();
    let after_keys: std::collections::HashSet<String> = after.iter().map(&key).collect();
    if before_map.len() != before.len() || after_keys.len() != after.len() {
        return Err(format!("duplicate primary key in {name}"));
    }
    for item in before {
        if !after_keys.contains(&key(item)) {
            if append_only {
                return Err(format!("{name} is append-only; delete refused"));
            }
            delete(conn, item)?;
        }
    }
    for item in after {
        match before_map.get(&key(item)) {
            None => upsert(conn, item)?,
            Some(previous) if *previous != value_of(item) => {
                if append_only {
                    return Err(format!("{name} is append-only; update refused"));
                }
                upsert(conn, item)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Append-only collection sync. Deletes/updates are refused unless
/// `allow_change(before, after)` authorizes the exact change — used only
/// for the delete-user history purge (see history_purge migration).
#[allow(clippy::too_many_arguments)]
fn sync_append_only<T, K, U, D, A>(
    conn: &Connection,
    name: &str,
    before: &[T],
    after: &[T],
    key: K,
    upsert: U,
    delete: D,
    allow_change: A,
) -> DbResult<()>
where
    T: serde::Serialize,
    K: Fn(&T) -> String,
    U: Fn(&Connection, &T) -> DbResult<()>,
    D: Fn(&Connection, &T) -> DbResult<()>,
    A: Fn(&T, Option<&T>) -> bool,
{
    let before_map: HashMap<String, &T> = before.iter().map(|item| (key(item), item)).collect();
    let after_map: HashMap<String, &T> = after.iter().map(|item| (key(item), item)).collect();
    if before_map.len() != before.len() || after_map.len() != after.len() {
        return Err(format!("duplicate primary key in {name}"));
    }
    for item in before {
        match after_map.get(&key(item)) {
            None => {
                if !allow_change(item, None) {
                    return Err(format!("{name} is append-only; delete refused"));
                }
                delete(conn, item)?;
            }
            Some(current) if value_of(item) != value_of(current) => {
                if !allow_change(item, Some(current)) {
                    return Err(format!("{name} is append-only; update refused"));
                }
                upsert(conn, current)?;
            }
            _ => {}
        }
    }
    for item in after {
        if !before_map.contains_key(&key(item)) {
            upsert(conn, item)?;
        }
    }
    Ok(())
}

/// True when `after` equals `before` except actor_id nullified, and the
/// old actor is being purged (delete-user cascade).
fn actor_nullified<T: serde::Serialize>(
    before: &T,
    after: Option<&T>,
    purge_user_ids: &[String],
    old_actor: Option<&str>,
) -> bool {
    let Some(after) = after else { return false };
    let Some(actor) = old_actor else { return false };
    if !purge_user_ids.iter().any(|id| id == actor) {
        return false;
    }
    let mut b = value_of(before);
    let mut a = value_of(after);
    if let (Some(b), Some(a)) = (b.as_object_mut(), a.as_object_mut()) {
        b.insert("actor_id".into(), serde_json::Value::Null);
        a.insert("actor_id".into(), serde_json::Value::Null);
    }
    b == a && value_of(after)["actor_id"].is_null()
}

fn upsert_user(conn: &Connection, u: &UserRecord) -> DbResult<()> {
    conn.execute(
        "INSERT INTO users(id,email,email_lower,full_name,role,status,email_verified,auth_provider,password_hash,firebase_subject,auth_version,subscription_tier,subscription_expires_at,is_demonstration_account,created_at,last_login_at,registration_ip,last_login_ip,last_seen_ip,last_seen_at,last_device_json,last_device_at,geo_country,geo_region,geo_city,geo_ip,google_subject,avatar_url,google_linked_at,last_google_login_at,google_identity_json,google_login_count)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27,?28,?29,?30,?31,?32)
         ON CONFLICT(id) DO UPDATE SET email=?2,email_lower=?3,full_name=?4,role=?5,status=?6,email_verified=?7,auth_provider=?8,password_hash=?9,firebase_subject=?10,auth_version=?11,subscription_tier=?12,subscription_expires_at=?13,is_demonstration_account=?14,created_at=?15,last_login_at=?16,registration_ip=?17,last_login_ip=?18,last_seen_ip=?19,last_seen_at=?20,last_device_json=?21,last_device_at=?22,geo_country=?23,geo_region=?24,geo_city=?25,geo_ip=?26,google_subject=?27,avatar_url=?28,google_linked_at=?29,last_google_login_at=?30,google_identity_json=?31,google_login_count=?32",
        params![u.id, u.email, u.email.to_lowercase(), u.full_name, u.role.as_str(), u.status,
            u.email_verified as i64, u.auth_provider, u.password_hash, u.firebase_subject,
            i64::try_from(u.auth_version).map_err(|_| "auth_version overflow".to_string())?,
            u.subscription_tier, ts_opt(u.subscription_expires_at),
            u.is_demonstration_account as i64, ts(u.created_at), ts_opt(u.last_login_at),
            u.registration_ip, u.last_login_ip, u.last_seen_ip, ts_opt(u.last_seen_at),
            u.last_device.as_ref().map(|d| serde_json::to_string(d).unwrap_or_default()),
            ts_opt(u.last_device_at), u.geo_country, u.geo_region, u.geo_city, u.geo_ip, u.google_subject, u.avatar_url, ts_opt(u.google_linked_at), ts_opt(u.last_google_login_at), u.google_identity_json, u.google_login_count],
    ).map_err(e)?;
    Ok(())
}

fn upsert_session(conn: &Connection, s: &SessionRecord) -> DbResult<()> {
    conn.execute(
        "INSERT INTO sessions(id,user_id,refresh_hash,auth_version,client_type,last_rotated_at,created_at,expires_at,last_used_at,revoked_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
         ON CONFLICT(id) DO UPDATE SET user_id=?2,refresh_hash=?3,auth_version=?4,client_type=?5,last_rotated_at=?6,created_at=?7,expires_at=?8,last_used_at=?9,revoked_at=?10",
        params![s.id, s.user_id, s.refresh_hash,
            i64::try_from(s.auth_version).map_err(|_| "auth_version overflow".to_string())?,
            s.client_type, ts_opt(s.last_rotated_at), ts(s.created_at), ts(s.expires_at),
            ts(s.last_used_at), ts_opt(s.revoked_at)],
    ).map_err(e)?;
    conn.execute(
        "DELETE FROM session_previous_refresh_hashes WHERE session_id=?1",
        params![s.id],
    )
    .map_err(e)?;
    for (position, hash) in s.previous_refresh_hashes.iter().enumerate() {
        conn.execute(
            "INSERT INTO session_previous_refresh_hashes(session_id,position,refresh_hash) VALUES (?1,?2,?3)",
            params![s.id, position as i64, hash],
        ).map_err(e)?;
    }
    Ok(())
}

pub fn sync_diff(conn: &Connection, before: &Db, after: &Db) -> DbResult<()> {
    // FK checks deferred to commit: collection sync order then cannot
    // break delete-user cascade (dependents removed in the same tx).
    // Checks still run before commit; violations roll everything back.
    conn.execute_batch("PRAGMA defer_foreign_keys = ON")
        .map_err(e)?;
    conn.execute("DELETE FROM history_purge", []).map_err(e)?;
    for id in &after.purge_user_ids {
        conn.execute(
            "INSERT OR IGNORE INTO history_purge(kind, id) VALUES ('user', ?1)",
            params![id],
        )
        .map_err(e)?;
    }
    for id in &after.purge_invoice_ids {
        conn.execute(
            "INSERT OR IGNORE INTO history_purge(kind, id) VALUES ('invoice', ?1)",
            params![id],
        )
        .map_err(e)?;
    }
    let purge_users = &after.purge_user_ids;
    let purge_invoices = &after.purge_invoice_ids;
    sync_collection(
        conn,
        "networks",
        &before.networks,
        &after.networks,
        |n| n.id.clone(),
        false,
        |conn, n| {
            conn.execute("INSERT INTO networks(id,label,standard,testnet_name,chain_id,explorer_url,faucet_url,official_test_token_contract,official_test_token_note,broadcast_available,enabled) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11) ON CONFLICT(id) DO UPDATE SET label=?2,standard=?3,testnet_name=?4,chain_id=?5,explorer_url=?6,faucet_url=?7,official_test_token_contract=?8,official_test_token_note=?9,broadcast_available=?10,enabled=?11",
            params![n.id,n.label,n.standard,n.testnet_name,n.chain_id,n.explorer_url,n.faucet_url,n.official_test_token_contract,n.official_test_token_note,n.broadcast_available as i64,n.enabled as i64]).map_err(e)?;
            Ok(())
        },
        |conn, n| {
            conn.execute("DELETE FROM networks WHERE id=?1", params![n.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    sync_collection(
        conn,
        "users",
        &before.users,
        &after.users,
        |u| u.id.clone(),
        false,
        upsert_user,
        |conn, u| {
            conn.execute("DELETE FROM users WHERE id=?1", params![u.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    sync_collection(
        conn,
        "products",
        &before.products,
        &after.products,
        |p| p.id.clone(),
        false,
        |conn, p| {
            conn.execute("INSERT INTO products(id,name,network,simulated_usdt_micro,demo_credit_cost,price_90_credits,price_180_credits,description,icon,active,sort_order,created_at,updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13) ON CONFLICT(id) DO UPDATE SET name=?2,network=?3,simulated_usdt_micro=?4,demo_credit_cost=?5,price_90_credits=?6,price_180_credits=?7,description=?8,icon=?9,active=?10,sort_order=?11,created_at=?12,updated_at=?13",
            params![p.id,p.name,p.network,amount_to_micro(p.simulated_usdt_amount)?,p.effective_price_90(),p.effective_price_90(),p.effective_price_180(),p.description,p.icon,p.active as i64,p.sort_order,ts(p.created_at),ts(p.updated_at)]).map_err(e)?;
            Ok(())
        },
        |conn, p| {
            conn.execute("DELETE FROM products WHERE id=?1", params![p.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    sync_collection(
        conn,
        "plans",
        &before.plans,
        &after.plans,
        |p| p.id.clone(),
        false,
        |conn, p| {
            conn.execute("INSERT INTO plans(id,name,tier,duration_days,price_amount,price_amount_micro,price_currency,description,active,price_credits,credits_included,features,popular,sort_order) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14) ON CONFLICT(id) DO UPDATE SET name=?2,tier=?3,duration_days=?4,price_amount=?5,price_amount_micro=?6,price_currency=?7,description=?8,active=?9,price_credits=?10,credits_included=?11,features=?12,popular=?13,sort_order=?14",
            params![p.id,p.name,p.tier,p.duration_days,p.price_amount,decimal_to_micro(&p.price_amount)?,p.price_currency,p.description,p.active as i64,p.price_credits,p.credits_included,p.features_text,p.popular as i64,p.sort_order]).map_err(e)?;
            Ok(())
        },
        |conn, p| {
            conn.execute("DELETE FROM plans WHERE id=?1", params![p.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    // user_subscriptions/messages FKs are DEFERRABLE INITIALLY DEFERRED,
    // so delete-user cascade order inside one transaction is safe.
    sync_collection(
        conn,
        "user_subscriptions",
        &before.user_subscriptions,
        &after.user_subscriptions,
        |s| s.id.clone(),
        false,
        |conn, s| {
            conn.execute("INSERT INTO user_subscriptions(id,user_id,plan_id,plan_name,status,source,credits_paid,started_at,expires_at,created_at,updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11) ON CONFLICT(id) DO UPDATE SET user_id=?2,plan_id=?3,plan_name=?4,status=?5,source=?6,credits_paid=?7,started_at=?8,expires_at=?9,created_at=?10,updated_at=?11",
            params![s.id,s.user_id,s.plan_id,s.plan_name,s.status,s.source,s.credits_paid,ts(s.started_at),ts(s.expires_at),ts(s.created_at),ts(s.updated_at)]).map_err(e)?;
            Ok(())
        },
        |conn, s| {
            conn.execute("DELETE FROM user_subscriptions WHERE id=?1", params![s.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    sync_collection(
        conn,
        "messages",
        &before.messages,
        &after.messages,
        |m| m.id.clone(),
        false,
        |conn, m| {
            conn.execute("INSERT INTO messages(id,user_id,sender,sender_id,body,read_by_user,read_by_admin,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET user_id=?2,sender=?3,sender_id=?4,body=?5,read_by_user=?6,read_by_admin=?7,created_at=?8",
            params![m.id,m.user_id,m.sender,m.sender_id,m.body,m.read_by_user as i64,m.read_by_admin as i64,ts(m.created_at)]).map_err(e)?;
            Ok(())
        },
        |conn, m| {
            conn.execute("DELETE FROM messages WHERE id=?1", params![m.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    sync_collection(
        conn,
        "sessions",
        &before.sessions,
        &after.sessions,
        |s| s.id.clone(),
        false,
        upsert_session,
        |conn, s| {
            conn.execute("DELETE FROM sessions WHERE id=?1", params![s.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    sync_collection(
        conn,
        "password_resets",
        &before.password_resets,
        &after.password_resets,
        |r| r.id.clone(),
        false,
        |conn, r| {
            conn.execute("INSERT INTO password_resets(id,user_id,token_hash,expires_at,used_at,created_at) VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET user_id=?2,token_hash=?3,expires_at=?4,used_at=?5,created_at=?6",
            params![r.id,r.user_id,r.token_hash,ts(r.expires_at),ts_opt(r.used_at),ts(r.created_at)]).map_err(e)?;
            Ok(())
        },
        |conn, r| {
            conn.execute("DELETE FROM password_resets WHERE id=?1", params![r.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    sync_collection(
        conn,
        "wallets",
        &before.wallets,
        &after.wallets,
        |w| w.user_id.clone(),
        false,
        |conn, w| {
            conn.execute("INSERT INTO wallets(user_id,demo_credit_balance,updated_at) VALUES (?1,?2,?3) ON CONFLICT(user_id) DO UPDATE SET demo_credit_balance=?2,updated_at=?3",
            params![w.user_id,w.demo_credit_balance,ts(w.updated_at)]).map_err(e)?;
            Ok(())
        },
        |conn, w| {
            conn.execute("DELETE FROM wallets WHERE user_id=?1", params![w.user_id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    sync_append_only(
        conn,
        "ledger_entries",
        &before.ledger,
        &after.ledger,
        |l| l.id.clone(),
        |conn, l| {
            conn.execute("INSERT INTO ledger_entries(id,user_id,entry_type,amount,balance_after,reason,reference_id,actor_id,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(id) DO UPDATE SET actor_id=?8",
            params![l.id,l.user_id,l.entry_type,l.amount,l.balance_after,l.reason,l.reference_id,l.actor_id,ts(l.created_at)]).map_err(e)?;
            Ok(())
        },
        |conn, l| {
            conn.execute("DELETE FROM ledger_entries WHERE id=?1", params![l.id])
                .map_err(e)?;
            Ok(())
        },
        |before_entry, after_entry| match after_entry {
            None => purge_users.iter().any(|id| id == &before_entry.user_id),
            Some(_) => actor_nullified(
                before_entry,
                after_entry,
                purge_users,
                before_entry.actor_id.as_deref(),
            ),
        },
    )?;

    sync_collection(
        conn,
        "credit_requests",
        &before.credit_requests,
        &after.credit_requests,
        |r| r.id.clone(),
        false,
        |conn, r| {
            conn.execute("INSERT INTO credit_requests(id,user_id,amount,usdt_amount,tx_hash,wallet_address_shown,payment_network,screenshot_file,screenshot_mime,reason,status,reviewed_by,review_note,created_at,reviewed_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15) ON CONFLICT(id) DO UPDATE SET user_id=?2,amount=?3,usdt_amount=?4,tx_hash=?5,wallet_address_shown=?6,payment_network=?7,screenshot_file=?8,screenshot_mime=?9,reason=?10,status=?11,reviewed_by=?12,review_note=?13,created_at=?14,reviewed_at=?15",
            params![r.id,r.user_id,r.amount,r.usdt_amount,r.tx_hash,r.wallet_address_shown,r.payment_network,r.screenshot_file,r.screenshot_mime,r.reason,r.status,r.reviewed_by,r.review_note,ts(r.created_at),ts_opt(r.reviewed_at)]).map_err(e)?;
            Ok(())
        },
        |conn, r| {
            conn.execute("DELETE FROM credit_requests WHERE id=?1", params![r.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    sync_collection(
        conn,
        "simulations",
        &before.simulations,
        &after.simulations,
        |s| s.id.clone(),
        false,
        |conn, s| {
            conn.execute("INSERT INTO simulations(id,reference,user_id,product_id,product_name,network,mode,simulated_usdt_micro,demo_credits_spent,duration_days,status,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12) ON CONFLICT(id) DO UPDATE SET reference=?2,user_id=?3,product_id=?4,product_name=?5,network=?6,mode=?7,simulated_usdt_micro=?8,demo_credits_spent=?9,duration_days=?10,status=?11,created_at=?12",
                params![s.id,s.reference,s.user_id,s.product_id,s.product_name,s.network,s.mode,amount_to_micro(s.simulated_usdt_amount)?,s.demo_credits_spent,s.duration_days,s.status,ts(s.created_at)]).map_err(e)?;
            conn.execute(
                "DELETE FROM simulation_steps WHERE simulation_id=?1",
                params![s.id],
            )
            .map_err(e)?;
            for (position, step) in s.steps.iter().enumerate() {
                conn.execute("INSERT INTO simulation_steps(simulation_id,position,label,detail,at_offset_ms) VALUES (?1,?2,?3,?4,?5)",
                    params![s.id, position as i64, step.label, step.detail, step.at_offset_ms]).map_err(e)?;
            }
            Ok(())
        },
        |conn, s| {
            conn.execute("DELETE FROM simulations WHERE id=?1", params![s.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    sync_collection(
        conn,
        "testnet_records",
        &before.testnet_records,
        &after.testnet_records,
        |r| r.id.clone(),
        false,
        |conn, r| {
            conn.execute("INSERT INTO testnet_records(id,user_id,network,mode,status,tx_hash,confirmations,note,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(id) DO UPDATE SET user_id=?2,network=?3,mode=?4,status=?5,tx_hash=?6,confirmations=?7,note=?8,created_at=?9",
            params![r.id,r.user_id,r.network,r.mode,r.status,r.tx_hash,r.confirmations,r.note,ts(r.created_at)]).map_err(e)?;
            Ok(())
        },
        |conn, r| {
            conn.execute("DELETE FROM testnet_records WHERE id=?1", params![r.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    sync_collection(
        conn,
        "invoices",
        &before.invoices,
        &after.invoices,
        |i| i.id.clone(),
        false,
        |conn, i| {
            conn.execute("INSERT INTO invoices(id,reference,user_id,plan_id,plan_name,network,currency,amount,amount_micro,status,provider,provider_is_test_double,payment_address,provider_invoice_id,verification,created_at,expires_at,paid_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18) ON CONFLICT(id) DO UPDATE SET reference=?2,user_id=?3,plan_id=?4,plan_name=?5,network=?6,currency=?7,amount=?8,amount_micro=?9,status=?10,provider=?11,provider_is_test_double=?12,payment_address=?13,provider_invoice_id=?14,verification=?15,created_at=?16,expires_at=?17,paid_at=?18",
            params![i.id,i.reference,i.user_id,i.plan_id,i.plan_name,i.network,i.currency,i.amount,decimal_to_micro(&i.amount)?,i.status,i.provider,i.provider_is_test_double as i64,i.payment_address,i.provider_invoice_id,i.verification,ts(i.created_at),ts(i.expires_at),ts_opt(i.paid_at)]).map_err(e)?;
            Ok(())
        },
        |conn, i| {
            conn.execute("DELETE FROM invoices WHERE id=?1", params![i.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    sync_append_only(
        conn,
        "payment_events",
        &before.payment_events,
        &after.payment_events,
        |p| p.id.clone(),
        |conn, p| {
            conn.execute("INSERT INTO payment_events(id,provider,invoice_id,invoice_reference,event_fingerprint,status,amount,amount_micro,currency,verification,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![p.id,p.provider,p.invoice_id,p.invoice_reference,p.event_fingerprint,p.status,p.amount,decimal_to_micro(&p.amount)?,p.currency,p.verification,ts(p.created_at)]).map_err(e)?;
            Ok(())
        },
        |conn, p| {
            conn.execute("DELETE FROM payment_events WHERE id=?1", params![p.id])
                .map_err(e)?;
            Ok(())
        },
        |before_event, after_event| {
            after_event.is_none()
                && purge_invoices
                    .iter()
                    .any(|id| id == &before_event.invoice_id)
        },
    )?;

    sync_collection(
        conn,
        "notifications",
        &before.notifications,
        &after.notifications,
        |n| n.id.clone(),
        false,
        |conn, n| {
            conn.execute("INSERT INTO notifications(id,user_id,title,body,kind,is_read,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET user_id=?2,title=?3,body=?4,kind=?5,is_read=?6,created_at=?7",
            params![n.id,n.user_id,n.title,n.body,n.kind,n.read as i64,ts(n.created_at)]).map_err(e)?;
            Ok(())
        },
        |conn, n| {
            conn.execute("DELETE FROM notifications WHERE id=?1", params![n.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    sync_collection(
        conn,
        "device_history",
        &before.device_history,
        &after.device_history,
        |d| d.id.clone(),
        false,
        |conn, d| {
            conn.execute("INSERT INTO device_history(id,user_id,event,ip,device_json,created_at) VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET user_id=?2,event=?3,ip=?4,device_json=?5,created_at=?6",
            params![d.id,d.user_id,d.event,d.ip,d.device.as_ref().map(|x| serde_json::to_string(x).unwrap_or_default()),ts(d.created_at)]).map_err(e)?;
            Ok(())
        },
        |conn, d| {
            conn.execute("DELETE FROM device_history WHERE id=?1", params![d.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    sync_collection(
        conn,
        "announcements",
        &before.announcements,
        &after.announcements,
        |a| a.id.clone(),
        false,
        |conn, a| {
            conn.execute("INSERT INTO announcements(id,title,body,active,starts_at,ends_at,created_at,updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET title=?2,body=?3,active=?4,starts_at=?5,ends_at=?6,created_at=?7,updated_at=?8",
            params![a.id,a.title,a.body,a.active as i64,ts_opt(a.starts_at),ts_opt(a.ends_at),ts(a.created_at),ts(a.updated_at)]).map_err(e)?;
            Ok(())
        },
        |conn, a| {
            conn.execute("DELETE FROM announcements WHERE id=?1", params![a.id])
                .map_err(e)?;
            Ok(())
        },
    )?;

    // Settings singleton.
    match (&before.settings, &after.settings) {
        (Some(old), Some(new)) if value_of(old) == value_of(new) => {}
        (_, Some(s)) => {
            conn.execute("INSERT INTO system_settings(id,app_name,maintenance_mode,maintenance_message,announcement_banner,simulator_enabled,testnet_mode_visible,crypto_payments_enabled,credit_requests_enabled,registrations_open,version,updated_at,payment_wallet_address,payment_wallet_network) VALUES (1,?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13) ON CONFLICT(id) DO UPDATE SET app_name=?1,maintenance_mode=?2,maintenance_message=?3,announcement_banner=?4,simulator_enabled=?5,testnet_mode_visible=?6,crypto_payments_enabled=?7,credit_requests_enabled=?8,registrations_open=?9,version=?10,updated_at=?11,payment_wallet_address=?12,payment_wallet_network=?13",
                params![s.app_name,s.maintenance_mode as i64,s.maintenance_message,s.announcement_banner,s.feature_flags.simulator_enabled as i64,s.feature_flags.testnet_mode_visible as i64,s.feature_flags.crypto_payments_enabled as i64,s.feature_flags.credit_requests_enabled as i64,s.feature_flags.registrations_open as i64,s.version,ts(s.updated_at),s.payment_wallet_address,s.payment_wallet_network]).map_err(e)?;
        }
        (Some(_), None) => {
            conn.execute("DELETE FROM system_settings WHERE id=1", [])
                .map_err(e)?;
        }
        (None, None) => {}
    }

    sync_append_only(
        conn,
        "audit_logs",
        &before.audit_logs,
        &after.audit_logs,
        |a| a.id.clone(),
        |conn, a| {
            conn.execute("INSERT INTO audit_logs(id,actor_id,actor_email,action,target_type,target_id,detail,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET actor_id=?2",
            params![a.id,a.actor_id,a.actor_email,a.action,a.target_type,a.target_id,a.detail,ts(a.created_at)]).map_err(e)?;
            Ok(())
        },
        |_, _| Err("audit_logs is append-only".to_string()),
        |before_entry, after_entry| {
            actor_nullified(
                before_entry,
                after_entry,
                purge_users,
                before_entry.actor_id.as_deref(),
            )
        },
    )?;

    // Transfers are immutable history (also DB triggers): insert-only,
    // never updated or deleted — including on user deletion, so the
    // counterparty's derived holdings stay correct.
    sync_append_only(
        conn,
        "transfers",
        &before.transfers,
        &after.transfers,
        |t| t.id.clone(),
        |conn, t| {
            conn.execute("INSERT INTO transfers(id,reference,sender_id,receiver_id,amount_micro,source,network,status,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![t.id,t.reference,t.sender_id,t.receiver_id,amount_to_micro(t.amount)?,t.source,t.network,t.status,ts(t.created_at)]).map_err(e)?;
            Ok(())
        },
        |_, _| Err("transfers are append-only".to_string()),
        |_, _| false,
    )?;

    sync_collection(
        conn,
        "idempotency_records",
        &before.idempotency,
        &after.idempotency,
        |r| format!("{}\u{1f}{}\u{1f}{}", r.scope, r.key, r.user_id),
        false,
        |conn, r| {
            conn.execute("INSERT INTO idempotency_records(scope,idempotency_key,user_id,request_fingerprint,response_json,created_at,expires_at) VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(scope,idempotency_key,user_id) DO UPDATE SET request_fingerprint=?4,response_json=?5,created_at=?6,expires_at=?7",
            params![r.scope,r.key,r.user_id,r.request_fingerprint,r.response_json.to_string(),ts(r.created_at),ts_opt(r.expires_at)]).map_err(e)?;
            Ok(())
        },
        |conn, r| {
            conn.execute("DELETE FROM idempotency_records WHERE scope=?1 AND idempotency_key=?2 AND user_id=?3", params![r.scope,r.key,r.user_id]).map_err(e)?;
            Ok(())
        },
    )?;

    conn.execute("DELETE FROM history_purge", []).map_err(e)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Shared rate limiting + SSE leases (same-host multi-process via SQLite)
// ---------------------------------------------------------------------------

impl Database {
    /// Atomic check-and-record over a 60s window. Keys are hashed before
    /// storage. Database failure returns Err; callers must fail closed.
    pub fn rate_check_many(
        &self,
        checks: &[(&str, u32)],
        now_secs: i64,
        cap: usize,
    ) -> DbResult<bool> {
        self.rate_check_many_window(checks, 60, now_secs, cap)
    }

    pub fn rate_check_many_window(
        &self,
        checks: &[(&str, u32)],
        window_secs: i64,
        now_secs: i64,
        cap: usize,
    ) -> DbResult<bool> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(e)?;
        tx.execute(
            "DELETE FROM rate_limit_events WHERE occurred_at <= ?1",
            params![now_secs - window_secs],
        )
        .map_err(e)?;
        let hashed: Vec<(String, u32)> = checks
            .iter()
            .map(|(key, limit)| (sha256_hex(key.as_bytes()), *limit))
            .collect();
        for (key_hash, limit) in &hashed {
            let used: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM rate_limit_events WHERE key_hash=?1 AND occurred_at > ?2",
                    params![key_hash, now_secs - window_secs],
                    |row| row.get(0),
                )
                .map_err(e)?;
            if used >= *limit as i64 {
                tx.rollback().map_err(e)?;
                return Ok(false);
            }
        }
        let distinct: i64 = tx
            .query_row(
                "SELECT COUNT(DISTINCT key_hash) FROM rate_limit_events WHERE occurred_at > ?1",
                params![now_secs - window_secs],
                |row| row.get(0),
            )
            .map_err(e)?;
        let mut new_keys = 0i64;
        let mut seen = std::collections::HashSet::new();
        for (key_hash, _) in &hashed {
            if seen.insert(key_hash.clone()) {
                let exists: i64 = tx.query_row(
                    "SELECT COUNT(*) FROM rate_limit_events WHERE key_hash=?1 AND occurred_at > ?2",
                    params![key_hash, now_secs - window_secs], |row| row.get(0)).map_err(e)?;
                if exists == 0 {
                    new_keys += 1;
                }
            }
        }
        if distinct + new_keys > cap as i64 {
            tx.rollback().map_err(e)?;
            return Ok(false);
        }
        for (key_hash, _) in &hashed {
            tx.execute(
                "INSERT INTO rate_limit_events(key_hash, occurred_at) VALUES (?1, ?2)",
                params![key_hash, now_secs],
            )
            .map_err(e)?;
        }
        tx.commit().map_err(e)?;
        Ok(true)
    }

    /// Acquire an SSE lease; expired leases are reclaimed atomically.
    pub fn sse_acquire(
        &self,
        connection_id: &str,
        user_id: &str,
        session_id: &str,
        client_identity: &str,
        max_per_user: usize,
        lease_secs: i64,
    ) -> DbResult<bool> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(e)?;
        let at = now();
        tx.execute(
            "DELETE FROM sse_leases WHERE lease_expires_at <= ?1",
            params![ts(at)],
        )
        .map_err(e)?;
        let count: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM sse_leases WHERE user_id=?1 AND lease_expires_at > ?2",
                params![user_id, ts(at)],
                |row| row.get(0),
            )
            .map_err(e)?;
        if count >= max_per_user as i64 {
            tx.rollback().map_err(e)?;
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO sse_leases(connection_id,user_id,session_id,client_identity,acquired_at,lease_expires_at,last_heartbeat_at) VALUES (?1,?2,?3,?4,?5,?6,?5)",
            params![connection_id, user_id, session_id, client_identity, ts(at),
                ts(at + chrono::Duration::seconds(lease_secs))],
        ).map_err(e)?;
        tx.commit().map_err(e)?;
        Ok(true)
    }

    pub fn sse_renew(&self, connection_id: &str, lease_secs: i64) -> DbResult<bool> {
        let conn = self.conn.lock().unwrap();
        let at = now();
        let changed = conn.execute(
            "UPDATE sse_leases SET lease_expires_at=?2, last_heartbeat_at=?3 WHERE connection_id=?1 AND lease_expires_at > ?3",
            params![connection_id, ts(at + chrono::Duration::seconds(lease_secs)), ts(at)],
        ).map_err(e)?;
        Ok(changed > 0)
    }

    pub fn sse_release(&self, connection_id: &str) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute(
                "DELETE FROM sse_leases WHERE connection_id=?1",
                params![connection_id],
            );
        }
    }

    #[cfg(test)]
    pub fn sse_lease_count(&self, user_id: &str) -> DbResult<i64> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT COUNT(*) FROM sse_leases WHERE user_id=?1 AND lease_expires_at > ?2",
            params![user_id, ts(now())],
            |row| row.get(0),
        )
        .map_err(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tetherlab-6d-{name}-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("test.db")
    }

    #[test]
    fn amount_conversion_exact_or_rejected() {
        assert_eq!(amount_to_micro(1000.0).unwrap(), 1_000_000_000);
        assert_eq!(amount_to_micro(0.000001).unwrap(), 1);
        assert!(amount_to_micro(0.0000001).is_err());
        assert!(amount_to_micro(-1.0).is_err());
        assert!(amount_to_micro(f64::NAN).is_err());
        assert!(amount_to_micro(f64::INFINITY).is_err());
        assert_eq!(decimal_to_micro("10").unwrap(), 10_000_000);
        assert_eq!(decimal_to_micro("10.5").unwrap(), 10_500_000);
        assert_eq!(decimal_to_micro("0.000001").unwrap(), 1);
        assert!(decimal_to_micro("0.0000001").is_err());
        assert!(decimal_to_micro("-5").is_err());
        assert!(decimal_to_micro("1e3").is_err());
        assert!(decimal_to_micro("99999999999999999999").is_err());
        assert!(decimal_to_micro("").is_err());
    }

    #[test]
    fn migrations_fresh_repeat_and_checksum_guard() {
        let path = temp_db("migrate");
        let db = Database::open(&path).unwrap();
        let status = db.migration_status().unwrap();
        assert_eq!(status.len(), 11);
        assert_eq!(status[10].0, 12);
        assert_eq!(status[9].0, 11);
        assert_eq!(status[8].0, 10);
        assert_eq!(status[7].0, 9);
        assert_eq!(status[6].0, 8);
        assert_eq!(status[5].0, 7);
        assert_eq!(status[4].0, 6);
        assert_eq!(status[0].0, 1);
        assert_eq!(status[1].0, 2);
        // Repeated migrate is a no-op.
        assert!(db.migrate().unwrap().is_empty());
        drop(db);
        // Tampered checksum fails closed.
        let conn = Connection::open(&path).unwrap();
        conn.execute(
            "UPDATE schema_migrations SET checksum='tampered' WHERE version=1",
            [],
        )
        .unwrap();
        drop(conn);
        assert!(Database::open(&path).is_err());
        // Newer unknown schema fails closed.
        let path2 = temp_db("newer");
        let db2 = Database::open(&path2).unwrap();
        {
            let conn = db2.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO schema_migrations(version,name,checksum,applied_at) VALUES (99,'future','x','2026-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
        }
        drop(db2);
        assert!(Database::open(&path2).is_err());
    }

    #[test]
    fn transfers_roundtrip_and_append_only() {
        let path = temp_db("transfers");
        let store = crate::store::Store::load(path.clone());
        store
            .transact_persist(|db: &mut Db| -> Result<(), String> {
                db.transfers.push(TransferRecord {
                    id: "t1".into(),
                    reference: "TRF-TEST1".into(),
                    sender_id: "u-sender".into(),
                    receiver_id: "u-receiver".into(),
                    amount: 50.25,
                    source: "holding".into(),
                    network: Some("trc20".into()),
                    status: "completed".into(),
                    created_at: now(),
                });
                db.transfers.push(TransferRecord {
                    id: "t2".into(),
                    reference: "TRF-TEST2".into(),
                    sender_id: "u-sender".into(),
                    receiver_id: "u-receiver".into(),
                    amount: 30.0,
                    source: "balance".into(),
                    network: None,
                    status: "completed".into(),
                    created_at: now(),
                });
                Ok(())
            })
            .unwrap();
        // Reload from disk: micro-unit amount and nullable network survive.
        let reloaded = crate::store::Store::load(path);
        let db = reloaded.read_db();
        assert_eq!(db.transfers.len(), 2);
        assert_eq!(db.transfers[0].amount, 50.25);
        assert_eq!(db.transfers[0].network.as_deref(), Some("trc20"));
        assert_eq!(db.transfers[1].amount, 30.0);
        assert_eq!(db.transfers[1].network, None);
        drop(db);
        // History cannot be rewritten or deleted via a transaction.
        let result: Result<(), crate::store::TransactError<String>> =
            reloaded.transact_persist(|db: &mut Db| {
                db.transfers[0].amount = 999.0;
                Ok(())
            });
        assert!(matches!(
            result,
            Err(crate::store::TransactError::Persist(_))
        ));
        let result: Result<(), crate::store::TransactError<String>> =
            reloaded.transact_persist(|db: &mut Db| {
                db.transfers.clear();
                Ok(())
            });
        assert!(matches!(
            result,
            Err(crate::store::TransactError::Persist(_))
        ));
        assert_eq!(reloaded.read_db().transfers.len(), 2);
    }

    #[test]
    fn credit_purchase_columns_and_wallet_settings_roundtrip() {
        let path = temp_db("credit-purchase");
        let store = crate::store::Store::load(path.clone());
        store
            .transact_persist(|db: &mut Db| -> Result<(), String> {
                crate::seed::seed_catalogue(db);
                let settings = db.settings.as_mut().unwrap();
                assert_eq!(settings.payment_wallet_address, "");
                assert_eq!(settings.payment_wallet_network, "");
                settings.payment_wallet_address = "TTestWallet123".into();
                settings.payment_wallet_network = "TRC20".into();
                db.users.push(UserRecord {
                    id: "u1".into(),
                    email: "a@example.com".into(),
                    full_name: "A".into(),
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
                db.credit_requests.push(CreditRequest {
                    id: "cr1".into(),
                    user_id: "u1".into(),
                    amount: 10,
                    usdt_amount: Some(10.0),
                    tx_hash: Some("a".repeat(64)),
                    wallet_address_shown: Some("TTestWallet123".into()),
                    payment_network: Some("TRC20".into()),
                    screenshot_file: Some("0123456789abcdef0123456789abcdef.png".into()),
                    screenshot_mime: Some("image/png".into()),
                    reason: "purchase".into(),
                    status: "pending".into(),
                    reviewed_by: None,
                    review_note: None,
                    created_at: now(),
                    reviewed_at: None,
                });
                Ok(())
            })
            .unwrap();
        drop(store);
        let reopened = crate::store::Store::load(path);
        let db = reopened.read_db();
        let settings = db.settings.as_ref().unwrap();
        assert_eq!(settings.payment_wallet_address, "TTestWallet123");
        assert_eq!(settings.payment_wallet_network, "TRC20");
        let request = &db.credit_requests[0];
        assert_eq!(request.usdt_amount, Some(10.0));
        assert_eq!(request.tx_hash.as_deref(), Some("a".repeat(64).as_str()));
        assert_eq!(
            request.wallet_address_shown.as_deref(),
            Some("TTestWallet123")
        );
        assert_eq!(request.payment_network.as_deref(), Some("TRC20"));
        assert_eq!(
            request.screenshot_file.as_deref(),
            Some("0123456789abcdef0123456789abcdef.png")
        );
        assert_eq!(request.screenshot_mime.as_deref(), Some("image/png"));
    }

    #[test]
    fn migration_7_backfills_plan_credit_price() {
        // Pre-v0.1.20 plans table: price_credits must backfill from
        // price_amount (1 USDT = 1 credit), never silently become free.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE users (id TEXT PRIMARY KEY);
             CREATE TABLE ledger_entries (id TEXT PRIMARY KEY, user_id TEXT, actor_id TEXT);
             CREATE TABLE audit_logs (id TEXT PRIMARY KEY, actor_id TEXT);
             CREATE TABLE payment_events (id TEXT PRIMARY KEY, invoice_id TEXT);
             CREATE TABLE plans (id TEXT PRIMARY KEY, name TEXT, tier TEXT,
               duration_days INTEGER, price_amount TEXT, price_amount_micro INTEGER,
               price_currency TEXT, description TEXT, active INTEGER);
             INSERT INTO plans VALUES ('p1','Old Pro','pro',30,'25',25000000,'USDT','old',1);",
        )
        .unwrap();
        conn.execute_batch(MIGRATION_7).unwrap();
        let credits: i64 = conn
            .query_row("SELECT price_credits FROM plans WHERE id='p1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(credits, 25);
        for table in ["user_subscriptions", "messages"] {
            let n: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                    params![table],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 1, "{table}");
        }
    }

    #[test]
    fn migration_8_announcement_schedule_and_roundtrip() {
        // Pre-schedule announcements table: existing rows keep NULL
        // (open-ended) bounds after the migration.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE announcements (id TEXT PRIMARY KEY, title TEXT, body TEXT,
               active INTEGER, created_at TEXT, updated_at TEXT);
             INSERT INTO announcements VALUES ('a1','Old','Body',1,
               '2026-01-01T00:00:00Z','2026-01-01T00:00:00Z');",
        )
        .unwrap();
        conn.execute_batch(MIGRATION_8).unwrap();
        let bounds: (Option<String>, Option<String>) = conn
            .query_row(
                "SELECT starts_at, ends_at FROM announcements WHERE id='a1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(bounds, (None, None));
        drop(conn);
        // Schedule bounds survive a store save/reload roundtrip.
        let path = temp_db("announcement-schedule");
        let starts = parse_ts("2027-01-01T00:00:00Z").unwrap();
        let ends = parse_ts("2027-02-01T00:00:00Z").unwrap();
        let store = crate::store::Store::load(path.clone());
        store
            .transact_persist(|db: &mut Db| -> Result<(), String> {
                db.announcements.push(Announcement {
                    id: "a-sched".into(),
                    title: "Scheduled".into(),
                    body: "Later".into(),
                    active: true,
                    starts_at: Some(starts),
                    ends_at: Some(ends),
                    created_at: now(),
                    updated_at: now(),
                });
                Ok(())
            })
            .unwrap();
        drop(store);
        let reopened = crate::store::Store::load(path);
        let db = reopened.read_db();
        assert_eq!(db.announcements.len(), 1);
        assert_eq!(db.announcements[0].starts_at, Some(starts));
        assert_eq!(db.announcements[0].ends_at, Some(ends));
    }

    #[test]
    fn migration_9_duration_pricing_backfill_and_pending_status() {
        // Pre-duration schema: products without price columns,
        // simulations without duration_days and with the 0001 status
        // CHECK that predates pending orders. Existing rows backfill
        // both prices from demo_credit_cost, runs default to 90 days,
        // and simulation_steps survive the table rebuild.
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        conn.execute_batch(
            "CREATE TABLE users (id TEXT PRIMARY KEY);
             INSERT INTO users VALUES ('u1');
             CREATE TABLE products (id TEXT PRIMARY KEY, name TEXT, network TEXT,
               simulated_usdt_micro INTEGER, demo_credit_cost INTEGER,
               description TEXT, icon TEXT, active INTEGER, sort_order INTEGER,
               created_at TEXT, updated_at TEXT);
             INSERT INTO products VALUES ('p1','Old','trc20',1000000000,60,'','zap',1,1,
               '2026-01-01T00:00:00Z','2026-01-01T00:00:00Z');
             CREATE TABLE simulations (
               id TEXT PRIMARY KEY, reference TEXT NOT NULL UNIQUE,
               user_id TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
               product_id TEXT NOT NULL, product_name TEXT NOT NULL,
               network TEXT NOT NULL,
               mode TEXT NOT NULL CHECK (mode = 'local_simulation'),
               simulated_usdt_micro INTEGER NOT NULL,
               demo_credits_spent INTEGER NOT NULL,
               status TEXT NOT NULL CHECK (status IN ('completed','failed','refunded')),
               created_at TEXT NOT NULL);
             CREATE INDEX idx_simulations_user_created ON simulations(user_id, created_at);
             CREATE TABLE simulation_steps (
               simulation_id TEXT NOT NULL REFERENCES simulations(id) ON DELETE CASCADE,
               position INTEGER NOT NULL, label TEXT NOT NULL,
               detail TEXT NOT NULL, at_offset_ms INTEGER NOT NULL,
               PRIMARY KEY (simulation_id, position));
             INSERT INTO simulations VALUES ('r1','TL-OLD','u1','p1','Old','trc20',
               'local_simulation',1000000000,60,'completed','2026-01-01T00:00:00Z');
             INSERT INTO simulation_steps VALUES ('r1',0,'Completed','done',0);",
        )
        .unwrap();
        // Apply exactly like migrate(): FK enforcement off around the
        // transaction (pragma is a no-op inside one), back on after.
        conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        tx.execute_batch(MIGRATION_9).unwrap();
        tx.commit().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        let prices: (i64, i64, i64) = conn
            .query_row(
                "SELECT demo_credit_cost, price_90_credits, price_180_credits FROM products WHERE id='p1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(prices, (60, 60, 60));
        let duration: i64 = conn
            .query_row(
                "SELECT duration_days FROM simulations WHERE id='r1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(duration, 90);
        // Steps preserved and still FK-linked to the rebuilt table.
        let steps: i64 = conn
            .query_row("SELECT COUNT(*) FROM simulation_steps", [], |r| r.get(0))
            .unwrap();
        assert_eq!(steps, 1);
        let violations: i64 = conn
            .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(violations, 0);
        // Pending 180-day orders now insert; other durations rejected.
        conn.execute(
            "INSERT INTO simulations(id,reference,user_id,product_id,product_name,network,mode,simulated_usdt_micro,demo_credits_spent,duration_days,status,created_at)
             VALUES ('r2','TL-NEW','u1','p1','Old','trc20','local_simulation',1000000000,100,180,'pending','2026-01-02T00:00:00Z')",
            [],
        )
        .unwrap();
        assert!(conn
            .execute(
                "INSERT INTO simulations(id,reference,user_id,product_id,product_name,network,mode,simulated_usdt_micro,demo_credits_spent,duration_days,status,created_at)
                 VALUES ('r3','TL-BAD','u1','p1','Old','trc20','local_simulation',1000000000,10,30,'pending','2026-01-02T00:00:00Z')",
                [],
            )
            .is_err());
    }

    #[test]
    fn existing_db_upgrades_to_duration_pricing_on_open() {
        // Build a pre-0009 database (migrations < 9 recorded), seed
        // catalogue + order rows, then open through Database::open:
        // migration 9 must apply, backfill, and preserve steps.
        let path = temp_db("upgrade-duration");
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE schema_migrations (
                    version INTEGER PRIMARY KEY, name TEXT NOT NULL,
                    checksum TEXT NOT NULL, applied_at TEXT NOT NULL);",
            )
            .unwrap();
            for (version, name, sql) in migrations() {
                if version >= 9 {
                    continue;
                }
                conn.execute_batch(sql).unwrap();
                conn.execute(
                    "INSERT INTO schema_migrations(version,name,checksum,applied_at) VALUES (?1,?2,?3,'2026-01-01T00:00:00Z')",
                    params![version, name, sha256_hex(sql.as_bytes())],
                )
                .unwrap();
            }
            conn.execute_batch(
                "INSERT INTO networks(id,label,standard,testnet_name,explorer_url,official_test_token_note,broadcast_available,enabled)
                 VALUES ('trc20','TRC20','TRC-20','Shasta','https://example.invalid','note',0,1);
                 INSERT INTO products(id,name,network,simulated_usdt_micro,demo_credit_cost,description,icon,active,sort_order,created_at,updated_at)
                 VALUES ('p1','Old','trc20',1000000000,60,'','zap',1,1,'2026-01-01T00:00:00Z','2026-01-01T00:00:00Z');
                 INSERT INTO users(id,email,email_lower,full_name,role,status,email_verified,auth_provider,subscription_tier,is_demonstration_account,created_at)
                 VALUES ('u1','a@example.com','a@example.com','A','user','active',0,'local','free',0,'2026-01-01T00:00:00Z');
                 INSERT INTO simulations(id,reference,user_id,product_id,product_name,network,mode,simulated_usdt_micro,demo_credits_spent,status,created_at)
                 VALUES ('r1','TL-OLD','u1','p1','Old','trc20','local_simulation',1000000000,60,'completed','2026-01-01T00:00:00Z');
                 INSERT INTO simulation_steps(simulation_id,position,label,detail,at_offset_ms)
                 VALUES ('r1',0,'Completed','done',0);",
            )
            .unwrap();
        }
        let db = Database::open(&path).unwrap();
        let status = db.migration_status().unwrap();
        assert_eq!(status.last().unwrap().0, 12);
        // Repeated migrate is a no-op (idempotent).
        assert!(db.migrate().unwrap().is_empty());
        let (snapshot, _) = db.load_snapshot().unwrap();
        assert_eq!(snapshot.products[0].price_90_credits, 60);
        assert_eq!(snapshot.products[0].price_180_credits, 60);
        assert_eq!(snapshot.products[0].demo_credit_cost, 60);
        assert_eq!(snapshot.simulations[0].duration_days, 90);
        assert_eq!(snapshot.simulations[0].steps.len(), 1);
    }

    #[test]
    fn constraints_and_append_only_triggers() {
        let path = temp_db("constraints");
        let db = Database::open(&path).unwrap();
        let conn = db.conn.lock().unwrap();
        // FK violation rejected.
        assert!(conn
            .execute(
                "INSERT INTO wallets(user_id,demo_credit_balance,updated_at) VALUES ('ghost',1,'2026-01-01T00:00:00Z')",
                [],
            )
            .is_err());
        conn.execute(
            "INSERT INTO users(id,email,email_lower,full_name,role,status,email_verified,auth_provider,auth_version,subscription_tier,is_demonstration_account,created_at) VALUES ('u1','a@example.com','a@example.com','A','user','active',0,'local',0,'free',0,'2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        // Duplicate email_lower rejected.
        assert!(conn
            .execute(
                "INSERT INTO users(id,email,email_lower,full_name,role,status,email_verified,auth_provider,auth_version,subscription_tier,is_demonstration_account,created_at) VALUES ('u2','A@example.com','a@example.com','B','user','active',0,'local',0,'free',0,'2026-01-01T00:00:00Z')",
                [],
            )
            .is_err());
        // Negative balance rejected by CHECK.
        assert!(conn
            .execute(
                "INSERT INTO wallets(user_id,demo_credit_balance,updated_at) VALUES ('u1',-5,'2026-01-01T00:00:00Z')",
                [],
            )
            .is_err());
        conn.execute(
            "INSERT INTO ledger_entries(id,user_id,entry_type,amount,balance_after,reason,created_at) VALUES ('l1','u1','grant',10,10,'test','2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        assert!(conn
            .execute("UPDATE ledger_entries SET amount=999 WHERE id='l1'", [])
            .is_err());
        assert!(conn
            .execute("DELETE FROM ledger_entries WHERE id='l1'", [])
            .is_err());
        conn.execute(
            "INSERT INTO audit_logs(id,action,target_type,detail,created_at) VALUES ('a1','test','test','d','2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        assert!(conn
            .execute("DELETE FROM audit_logs WHERE id='a1'", [])
            .is_err());
    }

    #[test]
    fn rate_limit_shared_across_instances_and_bounded() {
        let path = temp_db("rate");
        let db1 = Database::open(&path).unwrap();
        let db2 = Database::open(&path).unwrap();
        let now = 1_800_000_000i64;
        assert!(db1
            .rate_check_many(&[("login:ip:1.2.3.4", 2)], now, 100)
            .unwrap());
        assert!(db2
            .rate_check_many(&[("login:ip:1.2.3.4", 2)], now, 100)
            .unwrap());
        // Third attempt from either instance is throttled (shared state).
        assert!(!db1
            .rate_check_many(&[("login:ip:1.2.3.4", 2)], now, 100)
            .unwrap());
        assert!(!db2
            .rate_check_many(&[("login:ip:1.2.3.4", 2)], now, 100)
            .unwrap());
        // Window expiry frees the key.
        assert!(db1
            .rate_check_many(&[("login:ip:1.2.3.4", 2)], now + 61, 100)
            .unwrap());
        // Cardinality cap fails closed for new keys.
        assert!(db1.rate_check_many(&[("k1", 10)], now, 2).unwrap());
        assert!(!db1.rate_check_many(&[("k2", 10)], now, 2).unwrap());
        // Raw keys are not stored.
        let conn = db1.conn.lock().unwrap();
        let raw: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM rate_limit_events WHERE key_hash LIKE '%1.2.3.4%'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(raw, 0);
    }

    #[test]
    fn sse_leases_shared_limit_expiry_release() {
        let path = temp_db("sse");
        let db1 = Database::open(&path).unwrap();
        let db2 = Database::open(&path).unwrap();
        {
            let conn = db1.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO users(id,email,email_lower,full_name,role,status,email_verified,auth_provider,auth_version,subscription_tier,is_demonstration_account,created_at) VALUES ('u1','a@example.com','a@example.com','A','user','active',0,'local',0,'free',0,'2026-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
        }
        assert!(db1.sse_acquire("c1", "u1", "s1", "browser", 2, 45).unwrap());
        assert!(db2.sse_acquire("c2", "u1", "s1", "browser", 2, 45).unwrap());
        // Cross-instance limit enforced.
        assert!(!db1.sse_acquire("c3", "u1", "s1", "browser", 2, 45).unwrap());
        db1.sse_release("c1");
        assert!(db2.sse_acquire("c3", "u1", "s1", "browser", 2, 45).unwrap());
        // Expired lease is reclaimed (crash: no release).
        {
            let conn = db1.conn.lock().unwrap();
            conn.execute(
                "UPDATE sse_leases SET lease_expires_at='2000-01-01T00:00:00Z' WHERE connection_id='c2'",
                [],
            )
            .unwrap();
        }
        assert!(db1.sse_acquire("c4", "u1", "s1", "browser", 2, 45).unwrap());
        assert_eq!(db2.sse_lease_count("u1").unwrap(), 2);
        // Renewal of a live lease works; expired lease cannot renew.
        assert!(db1.sse_renew("c4", 45).unwrap());
        assert!(!db1.sse_renew("c2", 45).unwrap());
    }

    #[test]
    fn backup_restore_drill_and_corruption_fail_closed() {
        let path = temp_db("backup");
        let store = crate::store::Store::load(path.clone());
        store
            .transact_persist(|db| {
                db.users.push(UserRecord {
                    id: "u-backup".into(),
                    email: "backup@example.com".into(),
                    full_name: "Backup Tester".into(),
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
                    auth_version: 3,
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
                db.apply_credit_delta("u-backup", 500, "grant", "drill", None, None)
                    .unwrap();
                db.audit(None, "drill", "test", None, "backup drill");
                Ok::<(), &str>(())
            })
            .unwrap();
        let backup_path = path.with_extension("backup.db");
        let checksum = store.database.backup_to(&backup_path).unwrap();
        assert_eq!(checksum.len(), 64);
        // Backup to existing destination refused.
        assert!(store.database.backup_to(&backup_path).is_err());
        let restored_path = path.with_extension("restored.db");
        restore_backup(&backup_path, &restored_path).unwrap();
        // Restore over existing refused.
        assert!(restore_backup(&backup_path, &restored_path).is_err());
        let restored = crate::store::Store::load(restored_path);
        let db = restored.read_db();
        let user = db.users.iter().find(|u| u.id == "u-backup").unwrap();
        assert_eq!(user.password_hash.as_deref(), Some("$argon2id$synthetic"));
        assert_eq!(user.auth_version, 3);
        assert_eq!(
            db.wallets
                .iter()
                .find(|w| w.user_id == "u-backup")
                .unwrap()
                .demo_credit_balance,
            500
        );
        assert_eq!(db.ledger.len(), 1);
        assert!(db.audit_logs.iter().any(|a| a.action == "drill"));
        drop(db);
        // Corrupted file: open fails closed, no reset/reseed.
        let corrupt_path = path.with_extension("corrupt.db");
        std::fs::write(&corrupt_path, b"this is not a sqlite database at all").unwrap();
        assert!(Database::open(&corrupt_path).is_err());
        assert_eq!(
            std::fs::read(&corrupt_path).unwrap(),
            b"this is not a sqlite database at all"
        );
        // Invalid backup rejected without creating destination.
        let bad_dest = path.with_extension("bad-restore.db");
        assert!(restore_backup(&corrupt_path, &bad_dest).is_err());
        assert!(!bad_dest.exists());
    }
}
