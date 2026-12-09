-- Uploads in progress (docs/design/server.md): tus uploads, whose bytes are the file of
-- the same name in the library's `uploads/` directory. The offset is that file's length,
-- not a column, so that a crash cannot make the row and the file disagree.
CREATE TABLE uploads (
    -- 32 random lowercase hex characters, which is also the file's name.
    id TEXT PRIMARY KEY CHECK (length(id) = 32 AND id NOT GLOB '*[^0-9a-f]*'),
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    length INTEGER NOT NULL CHECK (length >= 0),
    -- The `Upload-Metadata` header exactly as received, possibly empty.
    metadata TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
) STRICT;

CREATE INDEX uploads_by_user ON uploads (user_id);
CREATE INDEX uploads_by_expiry ON uploads (expires_at);
