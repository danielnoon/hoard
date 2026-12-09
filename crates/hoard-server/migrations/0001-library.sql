-- The library's identity: one row, written once, when the library is created.
CREATE TABLE library (
    -- Always 1, so the table can hold no second row.
    only INTEGER PRIMARY KEY CHECK (only = 1),
    -- A random 128-bit ID as 32 lowercase hex characters.
    id TEXT NOT NULL CHECK (length(id) = 32 AND id NOT GLOB '*[^0-9a-f]*'),
    created_at INTEGER NOT NULL
) STRICT;

INSERT INTO library (only, id, created_at)
VALUES (1, lower(hex(randomblob(16))), CAST(round(unixepoch('subsec') * 1000) AS INTEGER));
