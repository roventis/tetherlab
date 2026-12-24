-- TETHERLAB MySQL schema (InfinityFree). Generated from lib/schema.php;
-- install.php runs the same DDL and seeds catalogue config + first
-- super administrator. Importing this file alone creates empty tables
-- (no seed, no admin) — prefer install.php. Timestamps are Unix epoch
-- integers (UTC); booleans are 0/1; only token hashes are stored.

CREATE TABLE IF NOT EXISTS users (
            id VARCHAR(36) NOT NULL PRIMARY KEY, email VARCHAR(255) NOT NULL UNIQUE, full_name VARCHAR(120) NOT NULL,
            role VARCHAR(20) NOT NULL, status VARCHAR(20) NOT NULL, email_verified BIGINT NOT NULL DEFAULT 0,
            auth_provider VARCHAR(20) NOT NULL DEFAULT 'local', password_hash VARCHAR(255) NULL,
  google_subject VARCHAR(255) NULL UNIQUE,
  avatar_url VARCHAR(1024) NULL,
  google_linked_at BIGINT NULL,
  last_google_login_at BIGINT NULL,
            auth_version BIGINT NOT NULL DEFAULT 0, subscription_tier VARCHAR(10) NOT NULL DEFAULT 'free',
            subscription_expires_at BIGINT NULL, created_at BIGINT NOT NULL, last_login_at BIGINT NULL,
            registration_ip VARCHAR(45) NULL, last_login_ip VARCHAR(45) NULL, last_seen_ip VARCHAR(45) NULL,
            last_seen_at BIGINT NULL, last_device_json TEXT NULL, last_device_at BIGINT NULL,
            geo_country VARCHAR(80) NULL, geo_region VARCHAR(80) NULL, geo_city VARCHAR(80) NULL, geo_ip VARCHAR(45) NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS sessions (
            id VARCHAR(36) NOT NULL PRIMARY KEY, user_id VARCHAR(36) NOT NULL, refresh_hash CHAR(64) NOT NULL UNIQUE,
            auth_version BIGINT NOT NULL DEFAULT 0, client_type VARCHAR(20) NOT NULL,
            last_rotated_at BIGINT NULL, created_at BIGINT NOT NULL, expires_at BIGINT NOT NULL,
            last_used_at BIGINT NOT NULL, revoked_at BIGINT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS session_previous_hashes (
            session_id VARCHAR(36) NOT NULL, refresh_hash CHAR(64) NOT NULL,
            PRIMARY KEY (session_id, refresh_hash)
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS password_resets (
            id VARCHAR(36) NOT NULL PRIMARY KEY, user_id VARCHAR(36) NOT NULL, token_hash CHAR(64) NOT NULL UNIQUE,
            expires_at BIGINT NOT NULL, used_at BIGINT NULL, created_at BIGINT NOT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

-- 90/180-day duration pricing: price_90_credits / price_180_credits.
-- demo_credit_cost is kept synced to the 90-day price for old software.
-- Existing installs get these columns from the idempotent migration in
-- lib/schema.php (tl_ensure_product_duration_schema), backfilled from
-- demo_credit_cost (180 defaults to the same price, no invented markup),
-- no manual ALTER needed.
CREATE TABLE IF NOT EXISTS products (
            id VARCHAR(36) NOT NULL PRIMARY KEY, name VARCHAR(120) NOT NULL, network VARCHAR(10) NOT NULL,
            simulated_usdt_amount DOUBLE NOT NULL, demo_credit_cost BIGINT NOT NULL,
            price_90_credits BIGINT NOT NULL DEFAULT 0, price_180_credits BIGINT NOT NULL DEFAULT 0,
            description TEXT NOT NULL, icon VARCHAR(64) NOT NULL, active BIGINT NOT NULL DEFAULT 1,
            sort_order BIGINT NOT NULL DEFAULT 0, created_at BIGINT NOT NULL, updated_at BIGINT NOT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS networks (
            id VARCHAR(10) NOT NULL PRIMARY KEY, label VARCHAR(80) NOT NULL, standard VARCHAR(20) NOT NULL,
            testnet_name VARCHAR(80) NOT NULL, chain_id BIGINT NULL, explorer_url VARCHAR(255) NOT NULL,
            faucet_url VARCHAR(255) NULL, official_test_token_contract VARCHAR(255) NULL,
            official_test_token_note TEXT NOT NULL, enabled BIGINT NOT NULL DEFAULT 1
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS plans (
            id VARCHAR(36) NOT NULL PRIMARY KEY, name VARCHAR(120) NOT NULL, tier VARCHAR(10) NOT NULL DEFAULT 'pro',
            duration_days BIGINT NOT NULL, price_amount VARCHAR(40) NOT NULL,
            price_currency VARCHAR(10) NOT NULL, description TEXT NOT NULL, active BIGINT NOT NULL DEFAULT 1,
            price_credits BIGINT NOT NULL DEFAULT 0, credits_included BIGINT NOT NULL DEFAULT 0,
            features TEXT NULL, popular BIGINT NOT NULL DEFAULT 0, sort_order BIGINT NOT NULL DEFAULT 0
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

-- Subscriptions bought with credits (source=credits) or assigned by an
-- admin (source=admin); status active|cancelled|expired. Existing installs
-- get these tables/columns from tl_ensure_subscription_schema in
-- lib/schema.php (price_credits backfilled from price_amount, 1 USDT =
-- 1 credit), no manual ALTER needed.
CREATE TABLE IF NOT EXISTS user_subscriptions (
            id VARCHAR(36) NOT NULL PRIMARY KEY, user_id VARCHAR(36) NOT NULL, plan_id VARCHAR(36) NULL,
            plan_name VARCHAR(120) NOT NULL, status VARCHAR(20) NOT NULL,
            source VARCHAR(20) NOT NULL, credits_paid BIGINT NOT NULL DEFAULT 0,
            started_at BIGINT NOT NULL, expires_at BIGINT NOT NULL,
            created_at BIGINT NOT NULL, updated_at BIGINT NOT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

-- Support thread: one thread per user, sender user|admin.
CREATE TABLE IF NOT EXISTS messages (
            id VARCHAR(36) NOT NULL PRIMARY KEY, user_id VARCHAR(36) NOT NULL, sender VARCHAR(10) NOT NULL,
            sender_id VARCHAR(36) NULL, body TEXT NOT NULL,
            read_by_user BIGINT NOT NULL DEFAULT 0, read_by_admin BIGINT NOT NULL DEFAULT 0,
            created_at BIGINT NOT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS settings (
            id BIGINT NOT NULL PRIMARY KEY, data TEXT NOT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS wallets (
            user_id VARCHAR(36) NOT NULL PRIMARY KEY, demo_credit_balance BIGINT NOT NULL DEFAULT 0,
            updated_at BIGINT NOT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS ledger (
            id VARCHAR(36) NOT NULL PRIMARY KEY, user_id VARCHAR(36) NOT NULL, entry_type VARCHAR(40) NOT NULL,
            amount BIGINT NOT NULL, balance_after BIGINT NOT NULL, reason TEXT NOT NULL,
            reference_id VARCHAR(36) NULL, actor_id VARCHAR(36) NULL, created_at BIGINT NOT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS runs (
            id VARCHAR(36) NOT NULL PRIMARY KEY, reference VARCHAR(40) NOT NULL UNIQUE, user_id VARCHAR(36) NOT NULL,
            product_id VARCHAR(36) NOT NULL, product_name VARCHAR(120) NOT NULL,
            network VARCHAR(10) NOT NULL, simulated_usdt_amount DOUBLE NOT NULL,
            demo_credits_spent BIGINT NOT NULL, status VARCHAR(20) NOT NULL,
            duration_days BIGINT NOT NULL DEFAULT 90,
            steps_json TEXT NOT NULL, created_at BIGINT NOT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS testnet_records (
            id VARCHAR(36) NOT NULL PRIMARY KEY, user_id VARCHAR(36) NOT NULL, network VARCHAR(10) NOT NULL,
            status VARCHAR(40) NOT NULL, tx_hash VARCHAR(255) NULL, confirmations BIGINT NULL,
            note TEXT NOT NULL, created_at BIGINT NOT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

-- Credit purchase: usdt_amount = amount (1 USDT = 1 credit); tx_hash is the
-- user-supplied payment hash (unverified); screenshot_file is a random
-- basename in private storage, never a public path. Existing installs get
-- these columns from the idempotent migration in lib/schema.php
-- (tl_ensure_credit_purchase_schema), no manual ALTER needed.
CREATE TABLE IF NOT EXISTS credit_requests (
            id VARCHAR(36) NOT NULL PRIMARY KEY, user_id VARCHAR(36) NOT NULL, amount BIGINT NOT NULL,
            usdt_amount DOUBLE NOT NULL DEFAULT 0, tx_hash VARCHAR(128) NULL,
            wallet_address_shown VARCHAR(128) NULL, payment_network VARCHAR(10) NULL,
            screenshot_file VARCHAR(128) NULL, screenshot_mime VARCHAR(64) NULL,
            reason TEXT NOT NULL, status VARCHAR(20) NOT NULL, reviewed_by VARCHAR(36) NULL,
            review_note TEXT NULL, created_at BIGINT NOT NULL, reviewed_at BIGINT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS notifications (
            id VARCHAR(36) NOT NULL PRIMARY KEY, user_id VARCHAR(36) NOT NULL, title VARCHAR(255) NOT NULL,
            body TEXT NOT NULL, kind VARCHAR(20) NOT NULL, is_read BIGINT NOT NULL DEFAULT 0,
            created_at BIGINT NOT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

-- starts_at/ends_at: nullable epoch schedule window (NULL = open-ended).
-- Existing installs get these columns from the idempotent migration in
-- lib/schema.php (tl_ensure_announcement_schema), no manual ALTER needed.
CREATE TABLE IF NOT EXISTS announcements (
            id VARCHAR(36) NOT NULL PRIMARY KEY, title VARCHAR(200) NOT NULL, body TEXT NOT NULL,
            active BIGINT NOT NULL DEFAULT 1, starts_at BIGINT NULL, ends_at BIGINT NULL,
            created_at BIGINT NOT NULL, updated_at BIGINT NOT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS invoices (
            id VARCHAR(36) NOT NULL PRIMARY KEY, reference VARCHAR(40) NOT NULL UNIQUE, user_id VARCHAR(36) NOT NULL,
            plan_id VARCHAR(36) NOT NULL, plan_name VARCHAR(120) NOT NULL,
            network VARCHAR(10) NOT NULL, currency VARCHAR(10) NOT NULL, amount VARCHAR(40) NOT NULL,
            status VARCHAR(30) NOT NULL, provider VARCHAR(60) NOT NULL,
            provider_is_test_double BIGINT NOT NULL DEFAULT 1, payment_address VARCHAR(255) NULL,
            provider_invoice_id VARCHAR(255) NULL, verification VARCHAR(30) NOT NULL DEFAULT 'unverified',
            created_at BIGINT NOT NULL, expires_at BIGINT NOT NULL, paid_at BIGINT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS payment_events (
            id VARCHAR(36) NOT NULL PRIMARY KEY, provider VARCHAR(60) NOT NULL, invoice_id VARCHAR(36) NOT NULL,
            invoice_reference VARCHAR(40) NOT NULL, event_fingerprint CHAR(64) NOT NULL UNIQUE,
            status VARCHAR(30) NOT NULL, amount VARCHAR(40) NOT NULL, currency VARCHAR(10) NOT NULL,
            verification VARCHAR(30) NOT NULL, created_at BIGINT NOT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS audit_logs (
            id VARCHAR(36) NOT NULL PRIMARY KEY, actor_id VARCHAR(36) NULL, actor_email VARCHAR(255) NULL,
            action VARCHAR(80) NOT NULL, target_type VARCHAR(40) NOT NULL,
            target_id VARCHAR(36) NULL, detail TEXT NOT NULL, created_at BIGINT NOT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS idempotency_keys (
            scope VARCHAR(40) NOT NULL, idem_key VARCHAR(128) NOT NULL, user_id VARCHAR(36) NOT NULL,
            request_fingerprint CHAR(64) NOT NULL, response_json TEXT NOT NULL,
            created_at BIGINT NOT NULL, expires_at BIGINT NULL,
            PRIMARY KEY (scope, idem_key, user_id)
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE TABLE IF NOT EXISTS rate_limits (
            rl_key VARCHAR(190) NOT NULL, window_start BIGINT NOT NULL, cnt BIGINT NOT NULL DEFAULT 0,
            PRIMARY KEY (rl_key, window_start)
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE INDEX idx_sessions_user ON sessions (user_id);

CREATE INDEX idx_prev_hash ON session_previous_hashes (refresh_hash);

CREATE INDEX idx_ledger_user ON ledger (user_id, created_at);

CREATE INDEX idx_runs_user ON runs (user_id, created_at);

CREATE INDEX idx_notifications_user ON notifications (user_id, created_at);

CREATE INDEX idx_credit_requests_status ON credit_requests (status, created_at);

CREATE INDEX idx_invoices_user ON invoices (user_id, created_at);

CREATE INDEX idx_audit_created ON audit_logs (created_at);

CREATE INDEX idx_user_subscriptions_user ON user_subscriptions (user_id, created_at);

CREATE INDEX idx_user_subscriptions_status ON user_subscriptions (status, expires_at);

CREATE INDEX idx_messages_user ON messages (user_id, created_at);

CREATE INDEX idx_plans_sort ON plans (active, sort_order);

-- In-app F USDT transfers between accounts (v0.1.45): holding transfers
-- move derived network holdings, balance transfers move whole USDT
-- (credits) via the ledger. Existing installs get this table from
-- tl_ensure_transfer_schema in lib/schema.php, no manual ALTER needed.
CREATE TABLE IF NOT EXISTS transfers (
            id VARCHAR(36) NOT NULL PRIMARY KEY, reference VARCHAR(40) NOT NULL UNIQUE,
            sender_id VARCHAR(36) NOT NULL, receiver_id VARCHAR(36) NOT NULL,
            amount DECIMAL(18,2) NOT NULL, source VARCHAR(10) NOT NULL,
            network VARCHAR(10) NULL, status VARCHAR(20) NOT NULL DEFAULT 'completed',
            created_at BIGINT NOT NULL
        ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;

CREATE INDEX idx_transfers_sender ON transfers (sender_id, created_at);

CREATE INDEX idx_transfers_receiver ON transfers (receiver_id, created_at);


CREATE TABLE IF NOT EXISTS device_history (
  id VARCHAR(36) NOT NULL PRIMARY KEY, user_id VARCHAR(36) NOT NULL, event VARCHAR(20) NOT NULL,
  ip VARCHAR(45) NULL, device_json TEXT NULL, created_at BIGINT NOT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
CREATE TABLE IF NOT EXISTS ip_geo_cache (
  ip VARCHAR(45) NOT NULL PRIMARY KEY, country VARCHAR(80) NULL, region VARCHAR(80) NULL,
  city VARCHAR(80) NULL, created_at BIGINT NOT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci;
