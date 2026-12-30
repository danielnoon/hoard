-- The items a `purge` job was asked to delete by name (docs/design/server.md, "Jobs"):
-- a row goes with its job when that succeeds, and with its item once it is deleted.
CREATE TABLE purge_items (
    job_id INTEGER NOT NULL REFERENCES jobs (id) ON DELETE CASCADE,
    item_id BLOB NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    PRIMARY KEY (job_id, item_id)
) STRICT, WITHOUT ROWID;

-- What the cascade from `items` reads.
CREATE INDEX purge_items_by_item ON purge_items (item_id);
