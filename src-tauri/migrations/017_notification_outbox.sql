-- Pending notifications are local data. Transport credentials do not belong here.
CREATE TABLE notification_outbox(
    id TEXT PRIMARY KEY NOT NULL,
    event_type TEXT NOT NULL CHECK(length(trim(event_type)) > 0),
    request_key TEXT NOT NULL UNIQUE CHECK(length(trim(request_key)) > 0),
    content TEXT NOT NULL CHECK(length(trim(content)) > 0),
    status TEXT NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','sent','failed')),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK(attempts >= 0),
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);

PRAGMA user_version=17;
