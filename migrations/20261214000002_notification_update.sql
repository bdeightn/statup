-- Close SQLx's automatic transaction so PRAGMA foreign_keys = OFF takes effect
-- (otherwise DROP TABLE notification_channels would trigger ON DELETE CASCADE
-- on notification_deliveries).
COMMIT;
PRAGMA foreign_keys = OFF;
BEGIN;

CREATE TABLE notification_channels_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    kind TEXT NOT NULL
        CHECK (kind IN ('teams', 'slack', 'google_chat', 'discord', 'mattermost',
                        'ntfy', 'email', 'webhook', 'xmpp')),
    target TEXT NOT NULL,
    locale TEXT NOT NULL,
    on_incidents INTEGER NOT NULL DEFAULT 1 CHECK (on_incidents IN (0, 1)),
    on_maintenances INTEGER NOT NULL DEFAULT 1 CHECK (on_maintenances IN (0, 1)),
    on_publications INTEGER NOT NULL DEFAULT 1 CHECK (on_publications IN (0, 1)),
    on_detected INTEGER NOT NULL DEFAULT 0 CHECK (on_detected IN (0, 1)),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

INSERT INTO notification_channels_new (
    id, name, kind, target, locale,
    on_incidents, on_maintenances, on_publications, on_detected,
    created_at, updated_at
)
SELECT
    id, name, kind, target, locale,
    on_incidents, on_maintenances, on_publications, on_detected,
    created_at, updated_at
FROM notification_channels;

DROP TABLE notification_channels;
ALTER TABLE notification_channels_new RENAME TO notification_channels;

-- Dropping notification_channels also drops its trigger; recreate it.
CREATE TRIGGER notification_channels_updated_at AFTER UPDATE ON notification_channels
BEGIN
    UPDATE notification_channels SET updated_at = datetime('now') WHERE id = NEW.id;
END;

PRAGMA foreign_key_check;
COMMIT;
PRAGMA foreign_keys = ON;
BEGIN;
