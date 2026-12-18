-- Four kinds (docs/design/server.md, "Formats"; decision 0071). A version's kind is one
-- of the four media kinds. Each item that has a version of the fifth kind `other` is
-- deleted, with the `blobs` rows nothing else names; reconcile holds their files and
-- deletes them 30 days later (server.md, "No upgrade path").

CREATE TEMP TABLE other_items (id BLOB PRIMARY KEY) STRICT, WITHOUT ROWID;
INSERT INTO other_items (id)
SELECT DISTINCT pages.item_id FROM versions JOIN pages ON pages.id = versions.page_id
WHERE versions.kind = 'other';

CREATE TEMP TABLE other_blobs (id TEXT PRIMARY KEY) STRICT, WITHOUT ROWID;
INSERT OR IGNORE INTO other_blobs (id)
SELECT versions.blob_id FROM versions JOIN pages ON pages.id = versions.page_id
WHERE pages.item_id IN (SELECT id FROM other_items)
UNION SELECT blob_id FROM attachments WHERE item_id IN (SELECT id FROM other_items);

-- Foreign keys are not enforced while a migration runs, so nothing cascades: each table
-- that refers to an item loses its rows first. The triggers on `items` and
-- `item_fields` keep the full-text table as on any delete.
DELETE FROM versions WHERE page_id IN
    (SELECT id FROM pages WHERE item_id IN (SELECT id FROM other_items));
DELETE FROM pages WHERE item_id IN (SELECT id FROM other_items);
DELETE FROM attachments WHERE item_id IN (SELECT id FROM other_items);
DELETE FROM item_tags WHERE item_id IN (SELECT id FROM other_items);
DELETE FROM collection_items WHERE item_id IN (SELECT id FROM other_items);
DELETE FROM item_fields WHERE item_id IN (SELECT id FROM other_items);
DELETE FROM items WHERE id IN (SELECT id FROM other_items);

DELETE FROM blobs WHERE id IN (SELECT id FROM other_blobs)
    AND NOT EXISTS (SELECT 1 FROM versions WHERE versions.blob_id = blobs.id)
    AND NOT EXISTS (SELECT 1 FROM attachments WHERE attachments.blob_id = blobs.id)
    AND NOT EXISTS (SELECT 1 FROM uploads WHERE uploads.blob_id = blobs.id);

DROP TABLE other_blobs;
DROP TABLE other_items;

-- The rebuild that narrows the kind's CHECK.
CREATE TABLE versions_new (
    id INTEGER PRIMARY KEY,
    page_id INTEGER NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
    blob_id TEXT NOT NULL REFERENCES blobs (id) ON DELETE RESTRICT,
    is_default INTEGER NOT NULL CHECK (is_default IN (0, 1)),
    file_name TEXT,
    media_type TEXT,
    kind TEXT NOT NULL CHECK (kind IN ('image', 'animation', 'video', 'audio')),
    width INTEGER CHECK (width > 0),
    height INTEGER CHECK (height > 0),
    duration_ms INTEGER CHECK (duration_ms >= 0),
    added_at INTEGER NOT NULL
) STRICT;
INSERT INTO versions_new (id, page_id, blob_id, is_default, file_name, media_type, kind,
                          width, height, duration_ms, added_at)
SELECT id, page_id, blob_id, is_default, file_name, media_type, kind,
       width, height, duration_ms, added_at
FROM versions;
DROP TABLE versions;
ALTER TABLE versions_new RENAME TO versions;
CREATE UNIQUE INDEX versions_one_default ON versions (page_id) WHERE is_default = 1;
CREATE INDEX versions_by_page ON versions (page_id);
CREATE INDEX versions_by_blob ON versions (blob_id);
