-- Credit purchase (1 USDT = 1 credit): payment evidence on credit
-- requests + admin-configured payment wallet in settings.
-- Note: 0004_external_identities.sql exists in this folder but is not yet
-- wired into the migration runner; this migration is version 5.
-- No unique index on tx_hash: legacy duplicate hashes must not block
-- startup. New duplicates are blocked in the submit transaction
-- (BEGIN IMMEDIATE serializes writers) and legacy duplicates are flagged
-- in the admin listing.

ALTER TABLE credit_requests ADD COLUMN usdt_amount REAL;
UPDATE credit_requests SET usdt_amount = amount WHERE usdt_amount IS NULL;
ALTER TABLE credit_requests ADD COLUMN tx_hash TEXT;
ALTER TABLE credit_requests ADD COLUMN wallet_address_shown TEXT;
ALTER TABLE credit_requests ADD COLUMN payment_network TEXT;
ALTER TABLE credit_requests ADD COLUMN screenshot_file TEXT;
ALTER TABLE credit_requests ADD COLUMN screenshot_mime TEXT;

ALTER TABLE system_settings ADD COLUMN payment_wallet_address TEXT NOT NULL DEFAULT '';
ALTER TABLE system_settings ADD COLUMN payment_wallet_network TEXT NOT NULL DEFAULT '';
