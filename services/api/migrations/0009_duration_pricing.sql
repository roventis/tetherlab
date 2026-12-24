-- 90/180-day duration pricing.
-- Products gain price_90_credits / price_180_credits; existing rows are
-- backfilled from demo_credit_cost so the 90-day price (and the legacy
-- demo_credit_cost alias) is unchanged and 180 days starts equal to it.
-- 0 remains the in-code "fall back" sentinel for rows that somehow
-- predate this migration, hence CHECK >= 0 rather than > 0.
ALTER TABLE products ADD COLUMN price_90_credits INTEGER NOT NULL DEFAULT 0 CHECK (price_90_credits >= 0);
ALTER TABLE products ADD COLUMN price_180_credits INTEGER NOT NULL DEFAULT 0 CHECK (price_180_credits >= 0);
UPDATE products SET price_90_credits = demo_credit_cost, price_180_credits = demo_credit_cost;

-- Simulations gain duration_days (existing orders were all 90-day).
-- The table is rebuilt because the status CHECK from 0001 predates
-- pending orders ('completed','failed','refunded' only) and would
-- reject every pending order insert; the rebuild widens it to include
-- 'pending'. The migration runner disables FK enforcement around the
-- transaction and runs foreign_key_check before commit; combined with
-- legacy_alter_table here, simulation_steps' foreign key keeps
-- pointing at the name "simulations" (the new table) instead of
-- following the renamed old table, so step rows survive the drop.
PRAGMA legacy_alter_table = ON;
ALTER TABLE simulations RENAME TO simulations_pre_duration;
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
    duration_days INTEGER NOT NULL DEFAULT 90 CHECK (duration_days IN (90, 180)),
    status TEXT NOT NULL CHECK (status IN ('pending','completed','failed','refunded')),
    created_at TEXT NOT NULL
);
INSERT INTO simulations(id,reference,user_id,product_id,product_name,network,mode,simulated_usdt_micro,demo_credits_spent,duration_days,status,created_at)
    SELECT id,reference,user_id,product_id,product_name,network,mode,simulated_usdt_micro,demo_credits_spent,90,status,created_at
    FROM simulations_pre_duration;
DROP TABLE simulations_pre_duration;
PRAGMA legacy_alter_table = OFF;
CREATE INDEX idx_simulations_user_created ON simulations(user_id, created_at);
