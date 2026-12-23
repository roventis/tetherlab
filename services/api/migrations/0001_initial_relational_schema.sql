-- Phase 6D migration 0001: relational schema replacing whole-state JSON.
-- Amounts: demo credits are integers; simulated USDT / plan / invoice
-- amounts are integer micro-units (6 dp). No floating-point money columns.
-- Historical snapshot references (simulations.product_id, invoices.plan_id,
-- ledger.reference_id, audit actor) intentionally have no FK so catalogue
-- deletion cannot rewrite history; live ownership relations do have FKs.

CREATE TABLE users (
    id TEXT PRIMARY KEY,
    email TEXT NOT NULL,
    email_lower TEXT NOT NULL UNIQUE,
    full_name TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('user','admin','super_admin')),
    status TEXT NOT NULL CHECK (status IN ('active','suspended')),
    email_verified INTEGER NOT NULL CHECK (email_verified IN (0,1)),
    auth_provider TEXT NOT NULL CHECK (auth_provider IN ('local','firebase')),
    password_hash TEXT,
    firebase_subject TEXT UNIQUE,
    auth_version INTEGER NOT NULL DEFAULT 0 CHECK (auth_version >= 0),
    subscription_tier TEXT NOT NULL CHECK (subscription_tier IN ('free','pro')),
    subscription_expires_at TEXT,
    is_demonstration_account INTEGER NOT NULL CHECK (is_demonstration_account IN (0,1)),
    created_at TEXT NOT NULL,
    last_login_at TEXT
);
CREATE INDEX idx_users_role_status ON users(role, status);

CREATE TABLE sessions (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    refresh_hash TEXT NOT NULL UNIQUE,
    auth_version INTEGER NOT NULL CHECK (auth_version >= 0),
    client_type TEXT NOT NULL,
    last_rotated_at TEXT,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    last_used_at TEXT NOT NULL,
    revoked_at TEXT,
    CHECK (expires_at > created_at)
);
CREATE INDEX idx_sessions_user ON sessions(user_id, revoked_at, expires_at);

CREATE TABLE session_previous_refresh_hashes (
    session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    refresh_hash TEXT NOT NULL UNIQUE,
    PRIMARY KEY (session_id, position)
);

CREATE TABLE password_resets (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    token_hash TEXT NOT NULL UNIQUE,
    expires_at TEXT NOT NULL,
    used_at TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_password_resets_user ON password_resets(user_id, used_at, expires_at);

CREATE TABLE networks (
    id TEXT PRIMARY KEY,
    label TEXT NOT NULL,
    standard TEXT NOT NULL,
    testnet_name TEXT NOT NULL,
    chain_id INTEGER,
    explorer_url TEXT NOT NULL,
    faucet_url TEXT,
    official_test_token_contract TEXT,
    official_test_token_note TEXT NOT NULL,
    broadcast_available INTEGER NOT NULL CHECK (broadcast_available IN (0,1)),
    enabled INTEGER NOT NULL CHECK (enabled IN (0,1))
);

CREATE TABLE products (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    network TEXT NOT NULL REFERENCES networks(id) ON DELETE RESTRICT,
    simulated_usdt_micro INTEGER NOT NULL CHECK (simulated_usdt_micro >= 0),
    demo_credit_cost INTEGER NOT NULL CHECK (demo_credit_cost >= 0),
    description TEXT NOT NULL,
    icon TEXT NOT NULL,
    active INTEGER NOT NULL CHECK (active IN (0,1)),
    sort_order INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX idx_products_active_sort ON products(active, sort_order);

CREATE TABLE wallets (
    user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE RESTRICT,
    demo_credit_balance INTEGER NOT NULL CHECK (demo_credit_balance >= 0),
    updated_at TEXT NOT NULL
);

CREATE TABLE ledger_entries (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    entry_type TEXT NOT NULL,
    amount INTEGER NOT NULL,
    balance_after INTEGER NOT NULL CHECK (balance_after >= 0),
    reason TEXT NOT NULL,
    reference_id TEXT,
    actor_id TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_ledger_user_created ON ledger_entries(user_id, created_at);
-- Append-only enforcement at the database layer.
CREATE TRIGGER ledger_no_update BEFORE UPDATE ON ledger_entries
BEGIN SELECT RAISE(ABORT, 'ledger_entries is append-only'); END;
CREATE TRIGGER ledger_no_delete BEFORE DELETE ON ledger_entries
BEGIN SELECT RAISE(ABORT, 'ledger_entries is append-only'); END;

CREATE TABLE credit_requests (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    amount INTEGER NOT NULL CHECK (amount > 0),
    reason TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pending','approved','rejected')),
    reviewed_by TEXT,
    review_note TEXT,
    created_at TEXT NOT NULL,
    reviewed_at TEXT
);
CREATE INDEX idx_credit_requests_status ON credit_requests(status, created_at);
CREATE INDEX idx_credit_requests_user ON credit_requests(user_id, created_at);

CREATE TABLE simulations (
    id TEXT PRIMARY KEY,
    reference TEXT NOT NULL UNIQUE,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    product_id TEXT NOT NULL,
    product_name TEXT NOT NULL,
    network TEXT NOT NULL,
    mode TEXT NOT NULL CHECK (mode = 'local_simulation'),
    simulated_usdt_micro INTEGER NOT NULL CHECK (simulated_usdt_micro >= 0),
    demo_credits_spent INTEGER NOT NULL CHECK (demo_credits_spent >= 0),
    status TEXT NOT NULL CHECK (status IN ('completed','failed','refunded')),
    created_at TEXT NOT NULL
);
CREATE INDEX idx_simulations_user_created ON simulations(user_id, created_at);

CREATE TABLE simulation_steps (
    simulation_id TEXT NOT NULL REFERENCES simulations(id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    label TEXT NOT NULL,
    detail TEXT NOT NULL,
    at_offset_ms INTEGER NOT NULL,
    PRIMARY KEY (simulation_id, position)
);

CREATE TABLE testnet_records (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    network TEXT NOT NULL,
    mode TEXT NOT NULL CHECK (mode = 'testnet'),
    status TEXT NOT NULL,
    tx_hash TEXT,
    confirmations INTEGER CHECK (confirmations IS NULL OR confirmations >= 0),
    note TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_testnet_user ON testnet_records(user_id, created_at);

CREATE TABLE plans (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    tier TEXT NOT NULL,
    duration_days INTEGER NOT NULL CHECK (duration_days > 0),
    price_amount TEXT NOT NULL,
    price_amount_micro INTEGER NOT NULL CHECK (price_amount_micro >= 0),
    price_currency TEXT NOT NULL,
    description TEXT NOT NULL,
    active INTEGER NOT NULL CHECK (active IN (0,1))
);

CREATE TABLE invoices (
    id TEXT PRIMARY KEY,
    reference TEXT NOT NULL UNIQUE,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    plan_id TEXT NOT NULL,
    plan_name TEXT NOT NULL,
    network TEXT NOT NULL CHECK (network IN ('trc20','erc20','bep20')),
    currency TEXT NOT NULL,
    amount TEXT NOT NULL,
    amount_micro INTEGER NOT NULL CHECK (amount_micro >= 0),
    status TEXT NOT NULL,
    provider TEXT NOT NULL,
    provider_is_test_double INTEGER NOT NULL CHECK (provider_is_test_double IN (0,1)),
    payment_address TEXT,
    provider_invoice_id TEXT,
    verification TEXT NOT NULL,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    paid_at TEXT,
    CHECK (status != 'verified_paid' OR paid_at IS NOT NULL),
    CHECK (provider_is_test_double = 0 OR payment_address IS NULL)
);
CREATE INDEX idx_invoices_user_created ON invoices(user_id, created_at);
CREATE INDEX idx_invoices_status_expiry ON invoices(status, expires_at);

CREATE TABLE notifications (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    kind TEXT NOT NULL,
    is_read INTEGER NOT NULL CHECK (is_read IN (0,1)),
    created_at TEXT NOT NULL
);
CREATE INDEX idx_notifications_user ON notifications(user_id, is_read, created_at);

CREATE TABLE announcements (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    active INTEGER NOT NULL CHECK (active IN (0,1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE system_settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    app_name TEXT NOT NULL,
    maintenance_mode INTEGER NOT NULL CHECK (maintenance_mode IN (0,1)),
    maintenance_message TEXT NOT NULL,
    announcement_banner TEXT NOT NULL,
    simulator_enabled INTEGER NOT NULL CHECK (simulator_enabled IN (0,1)),
    testnet_mode_visible INTEGER NOT NULL CHECK (testnet_mode_visible IN (0,1)),
    crypto_payments_enabled INTEGER NOT NULL CHECK (crypto_payments_enabled IN (0,1)),
    credit_requests_enabled INTEGER NOT NULL CHECK (credit_requests_enabled IN (0,1)),
    registrations_open INTEGER NOT NULL CHECK (registrations_open IN (0,1)),
    version TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE audit_logs (
    id TEXT PRIMARY KEY,
    actor_id TEXT,
    actor_email TEXT,
    action TEXT NOT NULL,
    target_type TEXT NOT NULL,
    target_id TEXT,
    detail TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_audit_created ON audit_logs(created_at);
CREATE INDEX idx_audit_actor ON audit_logs(actor_id, created_at);
CREATE TRIGGER audit_no_update BEFORE UPDATE ON audit_logs
BEGIN SELECT RAISE(ABORT, 'audit_logs is append-only'); END;
CREATE TRIGGER audit_no_delete BEFORE DELETE ON audit_logs
BEGIN SELECT RAISE(ABORT, 'audit_logs is append-only'); END;

CREATE TABLE idempotency_records (
    scope TEXT NOT NULL,
    idempotency_key TEXT NOT NULL,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    request_fingerprint TEXT NOT NULL DEFAULT '',
    response_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    expires_at TEXT,
    PRIMARY KEY (scope, idempotency_key, user_id)
);
CREATE INDEX idx_idempotency_expiry ON idempotency_records(expires_at);

CREATE TABLE import_records (
    id TEXT PRIMARY KEY,
    source_checksum TEXT NOT NULL UNIQUE,
    source_name TEXT NOT NULL,
    record_counts_json TEXT NOT NULL,
    imported_at TEXT NOT NULL
);
