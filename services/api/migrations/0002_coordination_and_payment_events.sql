-- Phase 6D migration 0002: shared coordination + payment event uniqueness.
-- Rate-limit keys are stored only as SHA-256 hashes (keys may contain IPs).
-- SSE leases expire so a crashed process cannot hold slots forever.

CREATE TABLE payment_events (
    id TEXT PRIMARY KEY,
    provider TEXT NOT NULL,
    invoice_id TEXT NOT NULL REFERENCES invoices(id) ON DELETE RESTRICT,
    invoice_reference TEXT NOT NULL,
    event_fingerprint TEXT NOT NULL UNIQUE,
    status TEXT NOT NULL,
    amount TEXT NOT NULL,
    amount_micro INTEGER NOT NULL CHECK (amount_micro >= 0),
    currency TEXT NOT NULL,
    verification TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX idx_payment_events_invoice ON payment_events(invoice_id, created_at);

CREATE TABLE rate_limit_events (
    key_hash TEXT NOT NULL,
    occurred_at INTEGER NOT NULL
);
CREATE INDEX idx_rate_limit_key_time ON rate_limit_events(key_hash, occurred_at);
CREATE INDEX idx_rate_limit_time ON rate_limit_events(occurred_at);

CREATE TABLE sse_leases (
    connection_id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    session_id TEXT NOT NULL,
    client_identity TEXT NOT NULL,
    acquired_at TEXT NOT NULL,
    lease_expires_at TEXT NOT NULL,
    last_heartbeat_at TEXT NOT NULL
);
CREATE INDEX idx_sse_leases_user_expiry ON sse_leases(user_id, lease_expires_at);
CREATE INDEX idx_sse_leases_expiry ON sse_leases(lease_expires_at);
