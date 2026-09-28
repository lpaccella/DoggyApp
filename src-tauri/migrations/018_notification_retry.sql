-- A short lease prevents concurrent workers from sending the same pending row.
-- Zero makes every pre-v18 pending event immediately eligible.
ALTER TABLE notification_outbox ADD COLUMN next_attempt_at INTEGER NOT NULL DEFAULT 0 CHECK(next_attempt_at >= 0);
ALTER TABLE notification_outbox ADD COLUMN lease_token TEXT;
ALTER TABLE notification_outbox ADD COLUMN lease_until INTEGER CHECK(lease_until IS NULL OR lease_until >= 0);
CREATE INDEX notification_outbox_due ON notification_outbox(status,next_attempt_at,lease_until);

PRAGMA user_version=18;
