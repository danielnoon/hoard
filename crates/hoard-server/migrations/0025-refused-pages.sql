-- Refused pages (docs/design/server.md, "Pages"): the write that refuses a page of a
-- processing item, by itself or with its item, keeps its ID, the reason and when, so that
-- a device that missed the notice reads the reason from `GET
-- /api/items/{id}/pages/{page}`. `reconcile` deletes the rows older than 30 days, through
-- the index on when.
CREATE TABLE refused_pages (
    item_id BLOB NOT NULL CHECK (length(item_id) = 16),
    page_id INTEGER NOT NULL,
    reason TEXT NOT NULL CHECK (reason IN ('not_media', 'not_convertible')),
    refused_at INTEGER NOT NULL,
    PRIMARY KEY (item_id, page_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX refused_pages_by_time ON refused_pages (refused_at);

-- The rebuild that makes a page's ID one never given again: a refused page's stays its own.
CREATE TABLE pages_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    item_id BLOB NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    position INTEGER NOT NULL CHECK (position >= 0),
    UNIQUE (item_id, position)
) STRICT;
INSERT INTO pages_new (id, item_id, position) SELECT id, item_id, position FROM pages;
DROP TABLE pages;
ALTER TABLE pages_new RENAME TO pages;
