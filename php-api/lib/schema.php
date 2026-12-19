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
    $tables = [
        "CREATE TABLE IF NOT EXISTS users (
            id $id PRIMARY KEY, email VARCHAR(255) NOT NULL UNIQUE, full_name VARCHAR(120) NOT NULL,
            role VARCHAR(20) NOT NULL, status VARCHAR(20) NOT NULL, email_verified $int NOT NULL DEFAULT 0,
            auth_provider VARCHAR(20) NOT NULL DEFAULT 'local', password_hash $str NULL,
            auth_version $int NOT NULL DEFAULT 0, subscription_tier VARCHAR(10) NOT NULL DEFAULT 'free',
            subscription_expires_at $int NULL, created_at $int NOT NULL, last_login_at $int NULL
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
            price_currency VARCHAR(10) NOT NULL, description $text NOT NULL, active $int NOT NULL DEFAULT 1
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
            steps_json $text NOT NULL, created_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS testnet_records (
            id $id PRIMARY KEY, user_id VARCHAR(36) NOT NULL, network VARCHAR(10) NOT NULL,
            status VARCHAR(40) NOT NULL, tx_hash VARCHAR(255) NULL, confirmations $int NULL,
            note $text NOT NULL, created_at $int NOT NULL
        )$engine",
        "CREATE TABLE IF NOT EXISTS credit_requests (
            id $id PRIMARY KEY, user_id VARCHAR(36) NOT NULL, amount $int NOT NULL,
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
            active $int NOT NULL DEFAULT 1, created_at $int NOT NULL, updated_at $int NOT NULL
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
}
