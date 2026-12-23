-- Announcement schedule window: nullable RFC3339 timestamps (same TEXT
-- storage as created_at/updated_at). NULL bound = open-ended. An
-- announcement is live when active AND (starts_at IS NULL OR
-- starts_at <= now) AND (ends_at IS NULL OR ends_at > now).
ALTER TABLE announcements ADD COLUMN starts_at TEXT;
ALTER TABLE announcements ADD COLUMN ends_at TEXT;
