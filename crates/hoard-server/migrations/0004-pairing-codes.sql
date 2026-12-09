-- Pairing codes: an invite for a new user, or a code that adds a device to its maker
-- (docs/design/auth.md). Only the BLAKE3 hash of a code is kept.
CREATE TABLE pairing_codes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    code_hash BLOB NOT NULL UNIQUE CHECK (length(code_hash) = 32),
    kind TEXT NOT NULL CHECK (kind IN ('invite', 'device')),
    -- Who made it. An invite's maker is an admin; a device code's maker is the user the
    -- device joins. Removing the maker removes their codes.
    made_by INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- An invite carries the new user's name and role; a device code carries neither.
    name TEXT CHECK (name IS NULL OR length(trim(name)) > 0),
    role TEXT CHECK (role IS NULL OR role IN ('viewer', 'editor', 'admin')),
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    -- Set once, in the write that makes the device. The device's name is kept as text, so
    -- that the maker still learns it after the device is revoked.
    used_at INTEGER,
    used_by_name TEXT,
    CHECK ((kind = 'invite') = (name IS NOT NULL AND role IS NOT NULL)),
    CHECK ((kind = 'device') = (name IS NULL AND role IS NULL)),
    CHECK ((used_at IS NULL) = (used_by_name IS NULL))
) STRICT;

CREATE INDEX pairing_codes_by_maker ON pairing_codes (made_by);
