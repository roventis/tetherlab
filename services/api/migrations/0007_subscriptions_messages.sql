-- v0.1.20 subscriptions + support messages.
-- Plans gain a credit price (charged by POST /subscription/purchase),
-- bonus credits, a newline-separated feature list, popular flag and
-- sort order. Existing plans are backfilled price_credits from
-- price_amount (1 USDT = 1 credit) so a migrated plan never becomes free.
ALTER TABLE plans ADD COLUMN price_credits INTEGER NOT NULL DEFAULT 0;
ALTER TABLE plans ADD COLUMN credits_included INTEGER NOT NULL DEFAULT 0;
ALTER TABLE plans ADD COLUMN features TEXT;
ALTER TABLE plans ADD COLUMN popular INTEGER NOT NULL DEFAULT 0;
ALTER TABLE plans ADD COLUMN sort_order INTEGER NOT NULL DEFAULT 0;
UPDATE plans SET price_credits = CAST(ROUND(CAST(price_amount AS REAL)) AS INTEGER);

-- One row per purchase/assignment; stacking extends expires_at.
-- plan_id has no FK: history must survive plan edits/deletion attempts
-- (the API disables instead of deleting a plan that has subscriptions).
CREATE TABLE user_subscriptions (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED,
    plan_id TEXT,
    plan_name TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('active','cancelled','expired')),
    source TEXT NOT NULL CHECK (source IN ('credits','admin')),
    credits_paid INTEGER NOT NULL DEFAULT 0,
    started_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX idx_user_subscriptions_user ON user_subscriptions(user_id, created_at);
CREATE INDEX idx_user_subscriptions_status ON user_subscriptions(status, expires_at);

-- Support thread: one thread per user, sender user|admin.
CREATE TABLE messages (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT DEFERRABLE INITIALLY DEFERRED,
    sender TEXT NOT NULL CHECK (sender IN ('user','admin')),
    sender_id TEXT,
    body TEXT NOT NULL,
    read_by_user INTEGER NOT NULL DEFAULT 0 CHECK (read_by_user IN (0,1)),
    read_by_admin INTEGER NOT NULL DEFAULT 0 CHECK (read_by_admin IN (0,1)),
    created_at TEXT NOT NULL
);
CREATE INDEX idx_messages_user ON messages(user_id, created_at);
CREATE INDEX idx_plans_sort ON plans(active, sort_order);

-- Delete-user cascade vs append-only history: ledger/payment_events rows
-- owned by a deleted plain user must go with the account (PHP parity),
-- and actor references from surviving rows are nullified. That is the
-- ONLY exception to append-only: sync_diff inserts history_purge rows
-- for the exact user/invoices being deleted inside the same transaction
-- and clears them before commit; without a purge row the triggers below
-- abort exactly as before.
CREATE TABLE history_purge (
    kind TEXT NOT NULL,
    id TEXT NOT NULL,
    PRIMARY KEY (kind, id)
);
DROP TRIGGER IF EXISTS ledger_no_update;
CREATE TRIGGER ledger_no_update BEFORE UPDATE ON ledger_entries
WHEN NOT EXISTS (SELECT 1 FROM history_purge WHERE kind = 'user' AND id = OLD.actor_id)
BEGIN SELECT RAISE(ABORT, 'ledger_entries is append-only'); END;
DROP TRIGGER IF EXISTS ledger_no_delete;
CREATE TRIGGER ledger_no_delete BEFORE DELETE ON ledger_entries
WHEN NOT EXISTS (SELECT 1 FROM history_purge WHERE kind = 'user' AND id = OLD.user_id)
BEGIN SELECT RAISE(ABORT, 'ledger_entries is append-only'); END;
DROP TRIGGER IF EXISTS audit_no_update;
CREATE TRIGGER audit_no_update BEFORE UPDATE ON audit_logs
WHEN NOT EXISTS (SELECT 1 FROM history_purge WHERE kind = 'user' AND id = OLD.actor_id)
BEGIN SELECT RAISE(ABORT, 'audit_logs is append-only'); END;
DROP TRIGGER IF EXISTS payment_events_no_delete;
CREATE TRIGGER payment_events_no_delete BEFORE DELETE ON payment_events
WHEN NOT EXISTS (SELECT 1 FROM history_purge WHERE kind = 'invoice' AND id = OLD.invoice_id)
BEGIN SELECT RAISE(ABORT, 'payment_events are append-only'); END;
