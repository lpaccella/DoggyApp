-- A recovery code is optional; only its hash may be stored for an Admin.
ALTER TABLE users ADD COLUMN recovery_code_hash TEXT
    CHECK(recovery_code_hash IS NULL OR (role='Admin' AND length(trim(recovery_code_hash)) > 0));

PRAGMA user_version=14;
