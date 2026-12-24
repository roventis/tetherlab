<?php
declare(strict_types=1);
/* Table DDL for MySQL (InfinityFree production) and SQLite (tests).
   schema.sql in the repo root is the same MySQL DDL for manual import.
   All timestamps are Unix epoch integers (UTC); the API formats ISO-8601.
   Booleans are 0/1 integers. Only token HASHES are stored, never tokens. */

function tl_schema_statements(string $driver): array {
    $mysql = $driver === 'mysql';
    $engine = $mysql ? ' ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci' : '';
    // Column types that differ per dialect.
    $id = 'VARCHAR(36) NOT NULL';
    $str = 'VARCHAR(255)';
    $text = $mysql ? 'TEXT' : 'TEXT';
    $int = $mysql ? 'BIGINT' : 'INTEGER';
    $real = $mysql ? 'DOUBLE' : 'REAL';
    $decimal = $mysql ? 'DECIMAL(18,2)' : 'REAL';
    $tables = [
        "CREATE TABLE IF NOT EXISTS users (
            id $id PRIMARY KEY, email VARCHAR(255) NOT NULL UNIQUE, full_name VARCHAR(120) NOT NULL,
            role VARCHAR(20) NOT NULL, status VARCHAR(20) NOT NULL, email_verified $int NOT NULL DEFAULT 0,
            auth_provider VARCHAR(20) NOT NULL DEFAULT 'local', password_hash $str NULL,
            google_subject VARCHAR(255) NULL, avatar_url VARCHAR(1024) NULL,
            google_linked_at $int NULL, last_google_login_at $int NULL,
            auth_version $int NOT NULL DEFAULT 0, subscription_tier VARCHAR(10) NOT NULL DEFAULT 'free',
            subscription_expires_at $int NULL, created_at $int NOT NULL, last_login_at $int NULL,
            registration_ip VARCHAR(45) NULL, last_login_ip VARCHAR(45) NULL,
            last_seen_ip VARCHAR(45) NULL, last_seen_at $int NULL,
            last_device_json $text NULL, last_device_at $int NULL,
            geo_country VARCHAR(80) NULL, geo_region VARCHAR(80) NULL, geo_city VARCHAR(80) NULL, geo_ip VARCHAR(45) NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS sessions (
            id $id PRIMARY KEY, user_id VARCHAR(36) NOT NULL, refresh_hash CHAR(64) NOT NULL UNIQUE,
            auth_version $int NOT NULL DEFAULT 0, client_type VARCHAR(20) NOT NULL,
            last_rotated_at $int NULL, created_at $int NOT NULL, expires_at $int NOT NULL,
            last_used_at $int NOT NULL, revoked_at $int NULL
        )$engine",
        // Rotated-out refresh hashes, for reuse detection (revoke whole session).
        "CREATE TABLE IF NOT EXISTS session_previous_hashes (
            session_id VARCHAR(36) NOT NULL, refresh_hash CHAR(64) NOT NULL,
            PRIMARY KEY (session_id, refresh_hash)
        )$engine",
        "CREATE TABLE IF NOT EXISTS password_resets (
            id $id PRIMARY KEY, user_id VARCHAR(36) NOT NULL, token_hash CHAR(64) NOT NULL UNIQUE,
            expires_at $int NOT NULL, used_at $int NULL, created_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS products (
            id $id PRIMARY KEY, name VARCHAR(120) NOT NULL, network VARCHAR(10) NOT NULL,
            simulated_usdt_amount $real NOT NULL, demo_credit_cost $int NOT NULL,
            price_90_credits $int NOT NULL DEFAULT 0, price_180_credits $int NOT NULL DEFAULT 0,
            description $text NOT NULL, icon VARCHAR(64) NOT NULL, active $int NOT NULL DEFAULT 1,
            sort_order $int NOT NULL DEFAULT 0, created_at $int NOT NULL, updated_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS networks (
            id VARCHAR(10) NOT NULL PRIMARY KEY, label VARCHAR(80) NOT NULL, standard VARCHAR(20) NOT NULL,
            testnet_name VARCHAR(80) NOT NULL, chain_id $int NULL, explorer_url VARCHAR(255) NOT NULL,
            faucet_url VARCHAR(255) NULL, official_test_token_contract VARCHAR(255) NULL,
            official_test_token_note $text NOT NULL, enabled $int NOT NULL DEFAULT 1
        )$engine",
        "CREATE TABLE IF NOT EXISTS plans (
            id $id PRIMARY KEY, name VARCHAR(120) NOT NULL, tier VARCHAR(10) NOT NULL DEFAULT 'pro',
            duration_days $int NOT NULL, price_amount VARCHAR(40) NOT NULL,
            price_currency VARCHAR(10) NOT NULL, description $text NOT NULL, active $int NOT NULL DEFAULT 1,
            price_credits $int NOT NULL DEFAULT 0, credits_included $int NOT NULL DEFAULT 0,
            features $text NULL, popular $int NOT NULL DEFAULT 0, sort_order $int NOT NULL DEFAULT 0
        )$engine",
        "CREATE TABLE IF NOT EXISTS user_subscriptions (
            id $id PRIMARY KEY, user_id VARCHAR(36) NOT NULL, plan_id VARCHAR(36) NULL,
            plan_name VARCHAR(120) NOT NULL, status VARCHAR(20) NOT NULL,
            source VARCHAR(20) NOT NULL, credits_paid $int NOT NULL DEFAULT 0,
            started_at $int NOT NULL, expires_at $int NOT NULL,
            created_at $int NOT NULL, updated_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS messages (
            id $id PRIMARY KEY, user_id VARCHAR(36) NOT NULL, sender VARCHAR(10) NOT NULL,
            sender_id VARCHAR(36) NULL, body $text NOT NULL,
            read_by_user $int NOT NULL DEFAULT 0, read_by_admin $int NOT NULL DEFAULT 0,
            created_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS settings (
            id $int NOT NULL PRIMARY KEY, data $text NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS wallets (
            user_id VARCHAR(36) NOT NULL PRIMARY KEY, demo_credit_balance $int NOT NULL DEFAULT 0,
            updated_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS ledger (
            id $id PRIMARY KEY, user_id VARCHAR(36) NOT NULL, entry_type VARCHAR(40) NOT NULL,
            amount $int NOT NULL, balance_after $int NOT NULL, reason $text NOT NULL,
            reference_id VARCHAR(36) NULL, actor_id VARCHAR(36) NULL, created_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS runs (
            id $id PRIMARY KEY, reference VARCHAR(40) NOT NULL UNIQUE, user_id VARCHAR(36) NOT NULL,
            product_id VARCHAR(36) NOT NULL, product_name VARCHAR(120) NOT NULL,
            network VARCHAR(10) NOT NULL, simulated_usdt_amount $real NOT NULL,
            demo_credits_spent $int NOT NULL, status VARCHAR(20) NOT NULL,
            duration_days $int NOT NULL DEFAULT 90,
            steps_json $text NOT NULL, created_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS testnet_records (
            id $id PRIMARY KEY, user_id VARCHAR(36) NOT NULL, network VARCHAR(10) NOT NULL,
            status VARCHAR(40) NOT NULL, tx_hash VARCHAR(255) NULL, confirmations $int NULL,
            note $text NOT NULL, created_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS credit_requests (
            id $id PRIMARY KEY, user_id VARCHAR(36) NOT NULL, amount $int NOT NULL,
            usdt_amount $real NOT NULL DEFAULT 0, tx_hash VARCHAR(128) NULL,
            wallet_address_shown VARCHAR(128) NULL, payment_network VARCHAR(10) NULL,
            screenshot_file VARCHAR(128) NULL, screenshot_mime VARCHAR(64) NULL,
            reason $text NOT NULL, status VARCHAR(20) NOT NULL, reviewed_by VARCHAR(36) NULL,
            review_note $text NULL, created_at $int NOT NULL, reviewed_at $int NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS notifications (
            id $id PRIMARY KEY, user_id VARCHAR(36) NOT NULL, title VARCHAR(255) NOT NULL,
            body $text NOT NULL, kind VARCHAR(20) NOT NULL, is_read $int NOT NULL DEFAULT 0,
            created_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS announcements (
            id $id PRIMARY KEY, title VARCHAR(200) NOT NULL, body $text NOT NULL,
            active $int NOT NULL DEFAULT 1, starts_at $int NULL, ends_at $int NULL,
            created_at $int NOT NULL, updated_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS invoices (
            id $id PRIMARY KEY, reference VARCHAR(40) NOT NULL UNIQUE, user_id VARCHAR(36) NOT NULL,
            plan_id VARCHAR(36) NOT NULL, plan_name VARCHAR(120) NOT NULL,
            network VARCHAR(10) NOT NULL, currency VARCHAR(10) NOT NULL, amount VARCHAR(40) NOT NULL,
            status VARCHAR(30) NOT NULL, provider VARCHAR(60) NOT NULL,
            provider_is_test_double $int NOT NULL DEFAULT 1, payment_address VARCHAR(255) NULL,
            provider_invoice_id VARCHAR(255) NULL, verification VARCHAR(30) NOT NULL DEFAULT 'unverified',
            created_at $int NOT NULL, expires_at $int NOT NULL, paid_at $int NULL
        )$engine",
        // Verified payment events; unique fingerprint = grant exactly once.
        "CREATE TABLE IF NOT EXISTS payment_events (
            id $id PRIMARY KEY, provider VARCHAR(60) NOT NULL, invoice_id VARCHAR(36) NOT NULL,
            invoice_reference VARCHAR(40) NOT NULL, event_fingerprint CHAR(64) NOT NULL UNIQUE,
            status VARCHAR(30) NOT NULL, amount VARCHAR(40) NOT NULL, currency VARCHAR(10) NOT NULL,
            verification VARCHAR(30) NOT NULL, created_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS audit_logs (
            id $id PRIMARY KEY, actor_id VARCHAR(36) NULL, actor_email VARCHAR(255) NULL,
            action VARCHAR(80) NOT NULL, target_type VARCHAR(40) NOT NULL,
            target_id VARCHAR(36) NULL, detail $text NOT NULL, created_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS idempotency_keys (
            scope VARCHAR(40) NOT NULL, idem_key VARCHAR(128) NOT NULL, user_id VARCHAR(36) NOT NULL,
            request_fingerprint CHAR(64) NOT NULL, response_json $text NOT NULL,
            created_at $int NOT NULL, expires_at $int NULL,
            PRIMARY KEY (scope, idem_key, user_id)
        )$engine",
        // In-app F USDT transfers between accounts (v0.1.45). Holding
        // transfers move derived network holdings (completed orders
        // minus sent plus received); balance transfers move credits via
        // the ledger. No FKs (like the rest of this schema): rows are
        // retained when an account is deleted so the counterparty's
        // derived holdings/history stay correct.
        "CREATE TABLE IF NOT EXISTS transfers (
            id $id PRIMARY KEY, reference VARCHAR(40) NOT NULL UNIQUE,
            sender_id VARCHAR(36) NOT NULL, receiver_id VARCHAR(36) NOT NULL,
            amount $decimal NOT NULL, source VARCHAR(10) NOT NULL,
            network VARCHAR(10) NULL, status VARCHAR(20) NOT NULL DEFAULT 'completed',
            created_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS rate_limits (
            rl_key VARCHAR(190) NOT NULL, window_start $int NOT NULL, cnt $int NOT NULL DEFAULT 0,
            PRIMARY KEY (rl_key, window_start)
        )$engine",
    ];
    $indexes = [
        'CREATE INDEX idx_sessions_user ON sessions (user_id)',
        'CREATE INDEX idx_prev_hash ON session_previous_hashes (refresh_hash)',
        'CREATE INDEX idx_ledger_user ON ledger (user_id, created_at)',
        'CREATE INDEX idx_runs_user ON runs (user_id, created_at)',
        'CREATE INDEX idx_notifications_user ON notifications (user_id, created_at)',
        'CREATE INDEX idx_credit_requests_status ON credit_requests (status, created_at)',
        'CREATE INDEX idx_invoices_user ON invoices (user_id, created_at)',
        'CREATE INDEX idx_audit_created ON audit_logs (created_at)',
        'CREATE INDEX idx_user_subscriptions_user ON user_subscriptions (user_id, created_at)',
        'CREATE INDEX idx_user_subscriptions_status ON user_subscriptions (status, expires_at)',
        'CREATE INDEX idx_messages_user ON messages (user_id, created_at)',
        'CREATE INDEX idx_plans_sort ON plans (active, sort_order)',
        'CREATE INDEX idx_transfers_sender ON transfers (sender_id, created_at)',
        'CREATE INDEX idx_transfers_receiver ON transfers (receiver_id, created_at)',
    ];
    if ($mysql) {
        // MySQL has no CREATE INDEX IF NOT EXISTS; installer checks first.
        return [$tables, $indexes];
    }
    $indexes = array_map(fn($s) => str_replace('CREATE INDEX ', 'CREATE INDEX IF NOT EXISTS ', $s), $indexes);
    return [array_merge($tables, $indexes), []];
}

function tl_create_schema(PDO $pdo, string $driver): void {
    [$statements, $mysqlIndexes] = tl_schema_statements($driver);
    foreach ($statements as $sql) $pdo->exec($sql);
    foreach ($mysqlIndexes as $sql) {
        // Skip indexes that already exist (idempotent re-run of installer).
        if (preg_match('/CREATE INDEX (\w+) ON (\w+)/', $sql, $m)) {
            $exists = q1($pdo, 'SELECT COUNT(*) AS c FROM information_schema.STATISTICS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ? AND INDEX_NAME = ?', [$m[2], $m[1]]);
            if ($exists !== null && (int)$exists['c'] > 0) continue;
        }
        $pdo->exec($sql);
    }
    tl_ensure_credit_purchase_schema($pdo, $driver);
    tl_ensure_user_device_schema($pdo, $driver);
    tl_ensure_subscription_schema($pdo, $driver);
    tl_ensure_announcement_schema($pdo, $driver);
    tl_ensure_product_duration_schema($pdo, $driver);
    tl_ensure_transfer_schema($pdo, $driver);
}

/** Credit-purchase columns added after first release. Existing installs
    (installer locked) get them via this idempotent add-column migration,
    called by the installer and lazily by the endpoints that need them. */
function tl_credit_purchase_columns(string $driver): array {
    $real = $driver === 'mysql' ? 'DOUBLE' : 'REAL';
    return [
        'usdt_amount' => "$real NULL",
        'tx_hash' => 'VARCHAR(128) NULL',
        'wallet_address_shown' => 'VARCHAR(128) NULL',
        'payment_network' => 'VARCHAR(10) NULL',
        'screenshot_file' => 'VARCHAR(128) NULL',
        'screenshot_mime' => 'VARCHAR(64) NULL',
    ];
}
function tl_credit_request_column_names(PDO $pdo, string $driver): array {
    if ($driver === 'sqlite') {
        return array_map(fn($r) => (string)$r['name'],
            qAll($pdo, 'PRAGMA table_info(credit_requests)'));
    }
    return array_map(fn($r) => (string)$r['COLUMN_NAME'],
        qAll($pdo, 'SELECT COLUMN_NAME FROM information_schema.COLUMNS
                    WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ?', ['credit_requests']));
}
function tl_ensure_credit_purchase_schema(PDO $pdo, string $driver): void {
    static $done = false;
    if ($done) return;
    $columns = tl_credit_purchase_columns($driver);
    $existing = tl_credit_request_column_names($pdo, $driver);
    $addedUsdt = false;
    foreach ($columns as $name => $definition) {
        if (in_array($name, $existing, true)) continue;
        try {
            $pdo->exec("ALTER TABLE credit_requests ADD COLUMN $name $definition");
            if ($name === 'usdt_amount') $addedUsdt = true;
        } catch (Throwable $e) {
            // Concurrent first requests can race the ALTER; accept if the
            // column is there now, otherwise surface a clear failure.
            if (!in_array($name, tl_credit_request_column_names($pdo, $driver), true)) {
                error_log('tetherlab php-api: credit purchase migration failed: ' . $e->getMessage());
                throw new ApiError(503, 'migration_failed',
                    'credit purchase storage is not ready; contact the administrator');
            }
        }
    }
    if ($addedUsdt) {
        // Pre-purchase requests: 1 USDT = 1 credit, so backfill from amount.
        $pdo->exec('UPDATE credit_requests SET usdt_amount = amount WHERE usdt_amount IS NULL');
    }
    tl_ensure_tx_hash_unique_index($pdo, $driver);
    $done = true;
}
/** Best-effort unique index on tx_hash (case-insensitive) so concurrent
    submissions of the same payment hash cannot both insert on MySQL.
    Skipped when legacy duplicate hashes already exist — those are flagged
    in the admin listing instead, and the submit-time check still blocks
    every new duplicate. NULL hashes (pre-purchase rows) never collide. */
function tl_ensure_tx_hash_unique_index(PDO $pdo, string $driver): void {
    try {
        if ($driver === 'sqlite') {
            $exists = q1($pdo, "SELECT name FROM sqlite_master
                                WHERE type = 'index' AND name = 'uq_credit_requests_tx_hash'");
            if ($exists !== null) return;
            $dup = q1($pdo, 'SELECT LOWER(tx_hash) AS h FROM credit_requests
                             WHERE tx_hash IS NOT NULL
                             GROUP BY LOWER(tx_hash) HAVING COUNT(*) > 1 LIMIT 1');
            if ($dup !== null) return;
            $pdo->exec('CREATE UNIQUE INDEX uq_credit_requests_tx_hash
                        ON credit_requests (tx_hash COLLATE NOCASE) WHERE tx_hash IS NOT NULL');
        } else {
            $exists = q1($pdo, 'SELECT COUNT(*) AS c FROM information_schema.STATISTICS
                                WHERE TABLE_SCHEMA = DATABASE()
                                  AND TABLE_NAME = ? AND INDEX_NAME = ?',
                ['credit_requests', 'uq_credit_requests_tx_hash']);
            if ($exists !== null && (int)$exists['c'] > 0) return;
            $dup = q1($pdo, 'SELECT LOWER(tx_hash) AS h FROM credit_requests
                             WHERE tx_hash IS NOT NULL
                             GROUP BY LOWER(tx_hash) HAVING COUNT(*) > 1 LIMIT 1');
            if ($dup !== null) return;
            // utf8mb4_unicode_ci column collation makes this case-insensitive.
            $pdo->exec('CREATE UNIQUE INDEX uq_credit_requests_tx_hash ON credit_requests (tx_hash)');
        }
    } catch (Throwable $e) {
        error_log('tetherlab php-api: tx_hash unique index not created: ' . $e->getMessage());
    }
}

/** IP/device/geo columns + history/cache tables (idempotent migration). */
function tl_ensure_user_device_schema(PDO $pdo, string $driver): void {
    static $done = false;
    if ($done) return;
    $int = $driver === 'mysql' ? 'BIGINT' : 'INTEGER';
    $cols = [
        'registration_ip' => 'VARCHAR(45) NULL', 'last_login_ip' => 'VARCHAR(45) NULL',
        'last_seen_ip' => 'VARCHAR(45) NULL', 'last_seen_at' => "$int NULL",
        'last_device_json' => 'TEXT NULL', 'last_device_at' => "$int NULL",
        'geo_country' => 'VARCHAR(80) NULL', 'geo_region' => 'VARCHAR(80) NULL',
        'geo_city' => 'VARCHAR(80) NULL', 'geo_ip' => 'VARCHAR(45) NULL',
    ];
    if ($driver === 'sqlite') {
        $existing = array_map(fn($r) => (string)$r['name'], qAll($pdo, 'PRAGMA table_info(users)'));
    } else {
        $existing = array_map(fn($r) => (string)$r['COLUMN_NAME'],
            qAll($pdo, 'SELECT COLUMN_NAME FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ?', ['users']));
    }
    foreach ($cols as $name => $def) {
        if (in_array($name, $existing, true)) continue;
        try { $pdo->exec("ALTER TABLE users ADD COLUMN $name $def"); }
        catch (Throwable $e) { /* concurrent race: re-check below */ 
            $now = $driver === 'sqlite'
                ? array_map(fn($r) => (string)$r['name'], qAll($pdo, 'PRAGMA table_info(users)'))
                : array_map(fn($r) => (string)$r['COLUMN_NAME'], qAll($pdo, 'SELECT COLUMN_NAME FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ?', ['users']));
            if (!in_array($name, $now, true)) throw $e;
        }
    }
    $engine = $driver === 'mysql' ? ' ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci' : '';
    $pdo->exec("CREATE TABLE IF NOT EXISTS device_history (
        id VARCHAR(36) NOT NULL PRIMARY KEY, user_id VARCHAR(36) NOT NULL,
        event VARCHAR(20) NOT NULL, ip VARCHAR(45) NULL, device_json TEXT NULL,
        created_at $int NOT NULL)$engine");
    $pdo->exec("CREATE TABLE IF NOT EXISTS ip_geo_cache (
        ip VARCHAR(45) NOT NULL PRIMARY KEY, country VARCHAR(80) NULL,
        region VARCHAR(80) NULL, city VARCHAR(80) NULL, created_at $int NOT NULL)$engine");
    $done = true;
}

/** Google (Supabase) subject column + unique index (idempotent).
    Call BEFORE opening a transaction: MySQL ALTER/CREATE implicitly
    commits (same lesson as tl_ensure_user_device_schema). */
function tl_ensure_google_schema(PDO $pdo, string $driver): void {
    static $done = false;
    if ($done) return;
    $int = $driver === 'mysql' ? 'BIGINT' : 'INTEGER';
    $cols = [
        'google_subject' => 'VARCHAR(255) NULL',
        'avatar_url' => 'VARCHAR(1024) NULL',
        'google_linked_at' => "$int NULL",
        'last_google_login_at' => "$int NULL",
        // Sanitized Google identity claims JSON + login counter (v0.1.41).
        'google_identity_json' => 'TEXT NULL',
        'google_login_count' => "$int NULL",
    ];
    foreach ($cols as $name => $def) {
        if (in_array($name, tl_table_column_names($pdo, $driver, 'users'), true)) continue;
        try { $pdo->exec("ALTER TABLE users ADD COLUMN $name $def"); }
        catch (Throwable $e) {
            if (!in_array($name, tl_table_column_names($pdo, $driver, 'users'), true)) throw $e;
        }
    }
    try {
        if ($driver === 'sqlite') {
            $pdo->exec('CREATE UNIQUE INDEX IF NOT EXISTS uq_users_google_subject
                        ON users (google_subject) WHERE google_subject IS NOT NULL');
        } else {
            $exists = q1($pdo, 'SELECT COUNT(*) AS c FROM information_schema.STATISTICS
                                WHERE TABLE_SCHEMA = DATABASE()
                                  AND TABLE_NAME = ? AND INDEX_NAME = ?',
                ['users', 'uq_users_google_subject']);
            if ($exists === null || (int)$exists['c'] === 0) {
                $pdo->exec('CREATE UNIQUE INDEX uq_users_google_subject ON users (google_subject)');
            }
        }
    } catch (Throwable $e) {
        // Legacy duplicates would block the index; subject lookup in the
        // handler still resolves deterministically. Never fail login.
        error_log('tetherlab php-api: google_subject unique index not created: ' . $e->getMessage());
    }
    $done = true;
}

/** Column names of a table (either dialect); [] when table is absent. */
function tl_table_column_names(PDO $pdo, string $driver, string $table): array {
    if ($driver === 'sqlite') {
        return array_map(fn($r) => (string)$r['name'], qAll($pdo, "PRAGMA table_info($table)"));
    }
    return array_map(fn($r) => (string)$r['COLUMN_NAME'],
        qAll($pdo, 'SELECT COLUMN_NAME FROM information_schema.COLUMNS
                    WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ?', [$table]));
}
function tl_ensure_index(PDO $pdo, string $driver, string $table, string $index, string $columns): void {
    try {
        if ($driver === 'sqlite') {
            $pdo->exec("CREATE INDEX IF NOT EXISTS $index ON $table ($columns)");
            return;
        }
        $exists = q1($pdo, 'SELECT COUNT(*) AS c FROM information_schema.STATISTICS
                            WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = ? AND INDEX_NAME = ?',
            [$table, $index]);
        if ($exists !== null && (int)$exists['c'] > 0) return;
        $pdo->exec("CREATE INDEX $index ON $table ($columns)");
    } catch (Throwable $e) {
        error_log("tetherlab php-api: index $index not created: " . $e->getMessage());
    }
}
/** Subscription plans v0.1.20: plan credit pricing/features columns +
    user_subscriptions + messages (support thread) tables. Idempotent
    add-column/create-table migration for existing installs (installer
    locked), called by the installer and lazily by the endpoints that
    need them. Call BEFORE opening a transaction: MySQL ALTER/CREATE
    implicitly commits. */
function tl_ensure_subscription_schema(PDO $pdo, string $driver): void {
    static $done = false;
    if ($done) return;
    $int = $driver === 'mysql' ? 'BIGINT' : 'INTEGER';
    $cols = [
        'price_credits' => "$int NOT NULL DEFAULT 0",
        'credits_included' => "$int NOT NULL DEFAULT 0",
        'features' => 'TEXT NULL',
        'popular' => "$int NOT NULL DEFAULT 0",
        'sort_order' => "$int NOT NULL DEFAULT 0",
    ];
    $existing = tl_table_column_names($pdo, $driver, 'plans');
    $addedPriceCredits = false;
    foreach ($cols as $name => $def) {
        if (in_array($name, $existing, true)) continue;
        try {
            $pdo->exec("ALTER TABLE plans ADD COLUMN $name $def");
            if ($name === 'price_credits') $addedPriceCredits = true;
        } catch (Throwable $e) {
            if (!in_array($name, tl_table_column_names($pdo, $driver, 'plans'), true)) {
                error_log('tetherlab php-api: subscription migration failed: ' . $e->getMessage());
                throw new ApiError(503, 'migration_failed',
                    'subscription storage is not ready; contact the administrator');
            }
        }
    }
    if ($addedPriceCredits) {
        // Existing plans were priced in USDT and 1 USDT = 1 credit, so
        // backfill the credit price once; a migrated plan must never
        // silently become free. Admins can change it afterwards.
        $pdo->exec($driver === 'mysql'
            ? 'UPDATE plans SET price_credits = ROUND(CAST(price_amount AS DECIMAL(12,2)))'
            : 'UPDATE plans SET price_credits = CAST(ROUND(CAST(price_amount AS REAL)) AS INTEGER)');
    }
    $engine = $driver === 'mysql' ? ' ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci' : '';
    $pdo->exec("CREATE TABLE IF NOT EXISTS user_subscriptions (
        id VARCHAR(36) NOT NULL PRIMARY KEY, user_id VARCHAR(36) NOT NULL,
        plan_id VARCHAR(36) NULL, plan_name VARCHAR(120) NOT NULL,
        status VARCHAR(20) NOT NULL, source VARCHAR(20) NOT NULL,
        credits_paid $int NOT NULL DEFAULT 0, started_at $int NOT NULL,
        expires_at $int NOT NULL, created_at $int NOT NULL, updated_at $int NOT NULL)$engine");
    $pdo->exec("CREATE TABLE IF NOT EXISTS messages (
        id VARCHAR(36) NOT NULL PRIMARY KEY, user_id VARCHAR(36) NOT NULL,
        sender VARCHAR(10) NOT NULL, sender_id VARCHAR(36) NULL, body TEXT NOT NULL,
        read_by_user $int NOT NULL DEFAULT 0, read_by_admin $int NOT NULL DEFAULT 0,
        created_at $int NOT NULL)$engine");
    tl_ensure_index($pdo, $driver, 'user_subscriptions', 'idx_user_subscriptions_user', 'user_id, created_at');
    tl_ensure_index($pdo, $driver, 'user_subscriptions', 'idx_user_subscriptions_status', 'status, expires_at');
    tl_ensure_index($pdo, $driver, 'messages', 'idx_messages_user', 'user_id, created_at');
    tl_ensure_index($pdo, $driver, 'plans', 'idx_plans_sort', 'active, sort_order');
    $done = true;
}

/** Announcement schedule window (starts_at/ends_at, nullable epoch;
    NULL = open-ended). Idempotent add-column migration for existing
    installs (installer locked), called by the installer and lazily by
    the announcement endpoints. Call BEFORE opening a transaction:
    MySQL ALTER implicitly commits. */
function tl_ensure_announcement_schema(PDO $pdo, string $driver): void {
    static $done = false;
    if ($done) return;
    $int = $driver === 'mysql' ? 'BIGINT' : 'INTEGER';
    $cols = ['starts_at' => "$int NULL", 'ends_at' => "$int NULL"];
    $existing = tl_table_column_names($pdo, $driver, 'announcements');
    foreach ($cols as $name => $def) {
        if (in_array($name, $existing, true)) continue;
        try {
            $pdo->exec("ALTER TABLE announcements ADD COLUMN $name $def");
        } catch (Throwable $e) {
            if (!in_array($name, tl_table_column_names($pdo, $driver, 'announcements'), true)) {
                error_log('tetherlab php-api: announcement schedule migration failed: ' . $e->getMessage());
                throw new ApiError(503, 'migration_failed',
                    'announcement storage is not ready; contact the administrator');
            }
        }
    }
    $done = true;
}

/** 90/180-day product duration pricing: products.price_90_credits /
    price_180_credits + runs.duration_days. Idempotent add-column
    migration for existing installs (installer locked), called by the
    installer and lazily by the catalogue / admin-product / buy (and
    order-review) endpoints. Call BEFORE opening a transaction: MySQL
    ALTER implicitly commits. Backfill happens only when a column is
    first added: the existing demo_credit_cost becomes the 90-day price
    and the 180-day price defaults to the same value (no invented
    markup) until an admin edits it; demo_credit_cost stays synced to
    the 90-day price for old software. Old orders read as 90 days via
    the column default. A 0 left behind by a raced/crashed backfill is
    healed by the formatter fallbacks, never re-backfilled here, so an
    admin-set value is never overridden. */
function tl_ensure_product_duration_schema(PDO $pdo, string $driver): void {
    static $done = false;
    if ($done) return;
    $int = $driver === 'mysql' ? 'BIGINT' : 'INTEGER';
    $addColumn = function (string $table, string $name, string $def) use ($pdo, $driver): bool {
        if (in_array($name, tl_table_column_names($pdo, $driver, $table), true)) return false;
        try {
            $pdo->exec("ALTER TABLE $table ADD COLUMN $name $def");
            return true;
        } catch (Throwable $e) {
            // Concurrent first requests can race the ALTER; accept if the
            // column is there now (the winner backfills), else fail clear.
            if (in_array($name, tl_table_column_names($pdo, $driver, $table), true)) return false;
            error_log('tetherlab php-api: product duration migration failed: ' . $e->getMessage());
            throw new ApiError(503, 'migration_failed',
                'product duration storage is not ready; contact the administrator');
        }
    };
    $added90 = $addColumn('products', 'price_90_credits', "$int NOT NULL DEFAULT 0");
    $added180 = $addColumn('products', 'price_180_credits', "$int NOT NULL DEFAULT 0");
    if ($added90) {
        $pdo->exec('UPDATE products SET price_90_credits = demo_credit_cost');
    }
    if ($added180) {
        $pdo->exec('UPDATE products SET price_180_credits = demo_credit_cost');
    }
    $addColumn('runs', 'duration_days', "$int NOT NULL DEFAULT 90");
    $done = true;
}


/** In-app F USDT transfers table (v0.1.45). Idempotent create-table
    migration for existing installs (installer locked), called by the
    installer and lazily by the wallet/transfer endpoints. Call BEFORE
    opening a transaction: MySQL CREATE implicitly commits. */
function tl_ensure_transfer_schema(PDO $pdo, string $driver): void {
    static $done = false;
    if ($done) return;
    $int = $driver === 'mysql' ? 'BIGINT' : 'INTEGER';
    $amount = $driver === 'mysql' ? 'DECIMAL(18,2)' : 'REAL';
    $engine = $driver === 'mysql' ? ' ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci' : '';
    try {
        $pdo->exec("CREATE TABLE IF NOT EXISTS transfers (
            id VARCHAR(36) NOT NULL PRIMARY KEY, reference VARCHAR(40) NOT NULL UNIQUE,
            sender_id VARCHAR(36) NOT NULL, receiver_id VARCHAR(36) NOT NULL,
            amount $amount NOT NULL, source VARCHAR(10) NOT NULL,
            network VARCHAR(10) NULL, status VARCHAR(20) NOT NULL DEFAULT 'completed',
            created_at $int NOT NULL)$engine");
    } catch (Throwable $e) {
        // Concurrent first requests can race the CREATE; accept if the
        // table is there now, otherwise surface a clear failure.
        if (tl_table_column_names($pdo, $driver, 'transfers') === []) {
            error_log('tetherlab php-api: transfer migration failed: ' . $e->getMessage());
            throw new ApiError(503, 'migration_failed',
                'transfer storage is not ready; contact the administrator');
        }
    }
    tl_ensure_index($pdo, $driver, 'transfers', 'idx_transfers_sender', 'sender_id, created_at');
    tl_ensure_index($pdo, $driver, 'transfers', 'idx_transfers_receiver', 'receiver_id, created_at');
    $done = true;
}
