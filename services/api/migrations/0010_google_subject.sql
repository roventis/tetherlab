-- Google login via Supabase: immutable Google subject bound to a user.
-- NULL for password-only accounts; unique when present (partial index).
ALTER TABLE users ADD COLUMN google_subject TEXT;
CREATE UNIQUE INDEX uq_users_google_subject ON users(google_subject) WHERE google_subject IS NOT NULL;
ALTER TABLE users ADD COLUMN avatar_url TEXT;
ALTER TABLE users ADD COLUMN google_linked_at TEXT;
ALTER TABLE users ADD COLUMN last_google_login_at TEXT;
