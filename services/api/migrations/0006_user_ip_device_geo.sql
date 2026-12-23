ALTER TABLE users ADD COLUMN registration_ip TEXT;
ALTER TABLE users ADD COLUMN last_login_ip TEXT;
ALTER TABLE users ADD COLUMN last_seen_ip TEXT;
ALTER TABLE users ADD COLUMN last_seen_at TEXT;
ALTER TABLE users ADD COLUMN last_device_json TEXT;
ALTER TABLE users ADD COLUMN last_device_at TEXT;
ALTER TABLE users ADD COLUMN geo_country TEXT;
ALTER TABLE users ADD COLUMN geo_region TEXT;
ALTER TABLE users ADD COLUMN geo_city TEXT;
ALTER TABLE users ADD COLUMN geo_ip TEXT;
CREATE TABLE IF NOT EXISTS device_history (
  id TEXT PRIMARY KEY, user_id TEXT NOT NULL, event TEXT NOT NULL,
  ip TEXT, device_json TEXT, created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS ip_geo_cache (
  ip TEXT PRIMARY KEY, country TEXT, region TEXT, city TEXT, created_at TEXT NOT NULL
);
