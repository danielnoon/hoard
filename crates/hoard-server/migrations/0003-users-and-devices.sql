-- Users, their devices, and the library's owner on the computer the server runs on
-- (docs/design/auth.md).

-- A person with a role. AUTOINCREMENT, so a removed user's id is never given to another.
CREATE TABLE users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL COLLATE NOCASE UNIQUE CHECK (length(trim(name)) > 0),
    role TEXT NOT NULL CHECK (role IN ('viewer', 'editor', 'admin')),
    -- An admin's grant of the right to see sensitive items.
    sensitive_granted INTEGER NOT NULL DEFAULT 0 CHECK (sensitive_granted IN (0, 1)),
    -- The library's owner, whom the local socket is trusted as. Always an admin.
    owner INTEGER NOT NULL DEFAULT 0 CHECK (owner IN (0, 1)),
    created_at INTEGER NOT NULL,
    CHECK (owner = 0 OR role = 'admin')
) STRICT;

-- At most one owner.
CREATE UNIQUE INDEX users_one_owner ON users (owner) WHERE owner = 1;

-- One client installation of a user. A paired device holds a token, of which only the
-- BLAKE3 hash is kept; the local device, the computer the server runs on, holds none.
-- Revoking a device deletes its row.
CREATE TABLE devices (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    token_hash BLOB UNIQUE CHECK (token_hash IS NULL OR length(token_hash) = 32),
    local INTEGER NOT NULL DEFAULT 0 CHECK (local IN (0, 1)),
    -- The user's opt-in to sensitive items on this device.
    shows_sensitive INTEGER NOT NULL DEFAULT 0 CHECK (shows_sensitive IN (0, 1)),
    created_at INTEGER NOT NULL,
    last_seen_at INTEGER,
    CHECK ((local = 1) = (token_hash IS NULL))
) STRICT;

-- At most one local device.
CREATE UNIQUE INDEX devices_one_local ON devices (local) WHERE local = 1;
CREATE INDEX devices_by_user ON devices (user_id);

-- The owner and the local device stay: the API refuses to remove them, and these refuse
-- a plain DELETE or UPDATE that tries. (INSERT OR REPLACE deletes without firing them;
-- no query here uses it.)
CREATE TRIGGER users_owner_is_not_removed BEFORE DELETE ON users WHEN OLD.owner = 1
BEGIN
    SELECT RAISE(ABORT, 'the library''s owner cannot be removed');
END;

CREATE TRIGGER users_owner_stays_owner BEFORE UPDATE OF owner ON users
WHEN OLD.owner = 1 AND NEW.owner = 0
BEGIN
    SELECT RAISE(ABORT, 'the library''s owner cannot stop being its owner');
END;

CREATE TRIGGER devices_local_is_not_revoked BEFORE DELETE ON devices WHEN OLD.local = 1
BEGIN
    SELECT RAISE(ABORT, 'the local device cannot be revoked');
END;

CREATE TRIGGER devices_local_stays_local BEFORE UPDATE OF local, user_id ON devices
WHEN OLD.local = 1 AND (NEW.local = 0 OR NEW.user_id IS NOT OLD.user_id)
BEGIN
    SELECT RAISE(ABORT, 'the local device stays the owner''s local device');
END;

INSERT INTO users (name, role, owner, created_at)
VALUES ('Owner', 'admin', 1, CAST(round(unixepoch('subsec') * 1000) AS INTEGER));

INSERT INTO devices (user_id, name, local, created_at)
SELECT id, 'This computer', 1, created_at FROM users WHERE owner = 1;
