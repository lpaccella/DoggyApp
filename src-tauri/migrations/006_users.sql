CREATE TABLE users(
    id TEXT PRIMARY KEY NOT NULL,
    username TEXT NOT NULL COLLATE NOCASE UNIQUE CHECK(length(trim(username)) > 0),
    role TEXT NOT NULL CHECK(role IN ('Admin','Empleado')),
    password_hash TEXT NOT NULL CHECK(length(trim(password_hash)) > 0),
    active INTEGER NOT NULL DEFAULT 1 CHECK(active IN (0,1))
);

PRAGMA user_version=6;
