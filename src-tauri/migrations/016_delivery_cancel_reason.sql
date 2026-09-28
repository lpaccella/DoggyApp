-- Older cancelled deliveries may have no recorded reason; new cancellations supply one.
ALTER TABLE deliveries ADD COLUMN cancel_reason TEXT CHECK(cancel_reason IS NULL OR length(trim(cancel_reason)) > 0);

PRAGMA user_version=16;
