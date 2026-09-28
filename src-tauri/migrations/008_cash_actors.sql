-- Existing sessions and movements have no reliable actor attribution.
ALTER TABLE cash_sessions ADD COLUMN opened_by_user_id TEXT REFERENCES users(id);
ALTER TABLE cash_sessions ADD COLUMN closed_by_user_id TEXT REFERENCES users(id);
ALTER TABLE cash_movements ADD COLUMN actor_user_id TEXT REFERENCES users(id);

PRAGMA user_version=8;
