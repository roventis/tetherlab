-- Expanded Google identity for admin (v0.1.41): sanitized claims JSON
-- (given/family name, locale, hd, providers, timestamps) + login count.
-- Never tokens/password: Google provides neither with login scopes.
ALTER TABLE users ADD COLUMN google_identity_json TEXT;
ALTER TABLE users ADD COLUMN google_login_count INTEGER;
