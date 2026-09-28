-- Keep user rows and their historical references when an account is deleted.
ALTER TABLE users ADD COLUMN deleted_at TEXT;

PRAGMA user_version=13;
