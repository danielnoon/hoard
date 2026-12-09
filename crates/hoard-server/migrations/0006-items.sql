-- Items, their pages and versions, their attachments, and the stored bytes they refer to
-- (docs/design/data-model.md).

-- Stored bytes the items refer to; the files themselves are the blob store's.
CREATE TABLE blobs (
    id TEXT PRIMARY KEY
        CHECK (length(id) = 67 AND length(CAST(id AS BLOB)) = 67 AND substr(id, 1, 3) = 'b3:'
               AND substr(id, 4) NOT GLOB '*[^0-9a-f]*'),
    size INTEGER NOT NULL CHECK (size >= 0)
) STRICT, WITHOUT ROWID;

-- What the library keeps: one or more pages, with the built-in fields and the state
-- (Inbox, sensitive, Trash) on the item itself. Every editable field may be empty.
CREATE TABLE items (
    -- A version-7 UUID's 16 bytes: byte order is time order.
    id BLOB NOT NULL UNIQUE CHECK (length(id) = 16),
    title TEXT,
    description TEXT,
    artist TEXT,
    source_url TEXT,
    rating INTEGER CHECK (rating BETWEEN 1 AND 5),
    content_at INTEGER,
    inbox INTEGER NOT NULL DEFAULT 1 CHECK (inbox IN (0, 1)),
    sensitive INTEGER NOT NULL DEFAULT 0 CHECK (sensitive IN (0, 1)),
    -- When the item went to the Trash; null if it is not there.
    trashed_at INTEGER,
    added_at INTEGER NOT NULL,
    -- Who, until that user is removed.
    added_by INTEGER REFERENCES users (id) ON DELETE SET NULL,
    changed_at INTEGER NOT NULL,
    changed_by INTEGER REFERENCES users (id) ON DELETE SET NULL
) STRICT;
-- A rowid table, not WITHOUT ROWID: a description makes rows too wide for one.

-- One page of an item, in order from position 0.
CREATE TABLE pages (
    id INTEGER PRIMARY KEY,
    item_id BLOB NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    UNIQUE (item_id, position)
) STRICT;

-- One file of a page; exactly one per page is its default.
CREATE TABLE versions (
    id INTEGER PRIMARY KEY,
    page_id INTEGER NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
    blob_id TEXT NOT NULL REFERENCES blobs (id) ON DELETE RESTRICT,
    is_default INTEGER NOT NULL CHECK (is_default IN (0, 1)),
    file_name TEXT,
    media_type TEXT,
    kind TEXT NOT NULL CHECK (kind IN ('image', 'animation', 'video', 'audio', 'other')),
    width INTEGER CHECK (width > 0),
    height INTEGER CHECK (height > 0),
    duration_ms INTEGER CHECK (duration_ms >= 0),
    added_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX versions_one_default ON versions (page_id) WHERE is_default = 1;
CREATE INDEX versions_by_page ON versions (page_id);
CREATE INDEX versions_by_blob ON versions (blob_id);

-- A file that goes with the item as a whole rather than with a page.
CREATE TABLE attachments (
    id INTEGER PRIMARY KEY,
    item_id BLOB NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('subtitles', 'cover', 'lyrics', 'notes', 'other')),
    blob_id TEXT NOT NULL REFERENCES blobs (id) ON DELETE RESTRICT,
    file_name TEXT,
    media_type TEXT,
    added_at INTEGER NOT NULL
) STRICT;
CREATE INDEX attachments_by_item ON attachments (item_id);
CREATE INDEX attachments_by_blob ON attachments (blob_id);

-- So that removing a user does not scan every item.
CREATE INDEX items_by_added_by ON items (added_by);
CREATE INDEX items_by_changed_by ON items (changed_by);
