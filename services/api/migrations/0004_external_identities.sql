-- Phase 6E migration 0004: external identities (Google sign-in).
-- Identity is the immutable (provider, subject) pair; email is only a
-- snapshot/collision check, never an identity key and never a silent
-- merge key. Also widens users.auth_provider to admit 'google' for
-- accounts created through Google sign-in (SQLite table rebuild; the
-- migration runner disables FK enforcement around each migration and
-- runs foreign_key_check before re-enabling it).

CREATE TABLE external_identities (
    id TEXT PRIMARY KEY,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    provider TEXT NOT NULL CHECK (length(trim(provider)) > 0),
    subject TEXT NOT NULL CHECK (length(trim(subject)) > 0),
    email_snapshot TEXT NOT NULL,
    email_verified INTEGER NOT NULL CHECK (email_verified IN (0,1)),
    created_at TEXT NOT NULL,
    last_used_at TEXT,
    UNIQUE (provider, subject)
);
CREATE INDEX idx_external_identities_user ON external_identities(user_id, provider);

CREATE TABLE users_new (
    id TEXT PRIMARY KEY,
    email TEXT NOT NULL,
    email_lower TEXT NOT NULL UNIQUE,
    full_name TEXT NOT NULL,
    role TEXT NOT NULL CHECK (role IN ('user','admin','super_admin')),
    status TEXT NOT NULL CHECK (status IN ('active','suspended')),
    email_verified INTEGER NOT NULL CHECK (email_verified IN (0,1)),
    auth_provider TEXT NOT NULL CHECK (auth_provider IN ('local','firebase','google')),
    password_hash TEXT,
    firebase_subject TEXT UNIQUE,
    auth_version INTEGER NOT NULL DEFAULT 0 CHECK (auth_version >= 0),
    subscription_tier TEXT NOT NULL CHECK (subscription_tier IN ('free','pro')),
    subscription_expires_at TEXT,
    is_demonstration_account INTEGER NOT NULL CHECK (is_demonstration_account IN (0,1)),
    created_at TEXT NOT NULL,
    last_login_at TEXT
);
INSERT INTO users_new(id,email,email_lower,full_name,role,status,email_verified,auth_provider,password_hash,firebase_subject,auth_version,subscription_tier,subscription_expires_at,is_demonstration_account,created_at,last_login_at)
    SELECT id,email,email_lower,full_name,role,status,email_verified,auth_provider,password_hash,firebase_subject,auth_version,subscription_tier,subscription_expires_at,is_demonstration_account,created_at,last_login_at FROM users;
DROP TABLE users;
ALTER TABLE users_new RENAME TO users;
CREATE INDEX idx_users_role_status ON users(role, status);
