-- v0.1.45 in-app F USDT transfers between accounts. Holding transfers
-- move derived network holdings (completed orders minus sent plus
-- received); balance transfers move whole USDT (credits) via the
-- ledger. Nothing moves on any blockchain; reference is internal,
-- never a transaction hash. Amount stored as integer micro-units like
-- simulations.simulated_usdt_micro (transfer amounts are max 2dp).
-- sender_id/receiver_id deliberately have no FK: transfer rows are
-- retained when an account is deleted so the counterparty's derived
-- holdings and history stay correct (PHP parity).
CREATE TABLE transfers (
    id TEXT PRIMARY KEY,
    reference TEXT NOT NULL UNIQUE,
    sender_id TEXT NOT NULL,
    receiver_id TEXT NOT NULL,
    amount_micro INTEGER NOT NULL CHECK (amount_micro > 0),
    source TEXT NOT NULL CHECK (source IN ('holding', 'balance')),
    network TEXT,
    status TEXT NOT NULL DEFAULT 'completed' CHECK (status IN ('completed')),
    created_at TEXT NOT NULL,
    CHECK ((source = 'holding' AND network IS NOT NULL)
        OR (source = 'balance' AND network IS NULL))
);
CREATE INDEX idx_transfers_sender ON transfers(sender_id, created_at);
CREATE INDEX idx_transfers_receiver ON transfers(receiver_id, created_at);
CREATE TRIGGER transfers_no_update BEFORE UPDATE ON transfers
BEGIN SELECT RAISE(ABORT, 'transfers are append-only'); END;
CREATE TRIGGER transfers_no_delete BEFORE DELETE ON transfers
BEGIN SELECT RAISE(ABORT, 'transfers are append-only'); END;
