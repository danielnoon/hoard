-- Refused items (docs/design/server.md, "Refusing"): the write that refuses an item keeps
-- its ID, the reason, whether it was sensitive or trashed and when, so that a device that missed the
-- `item_refused` notice reads the reason from `GET /api/items/{id}`. `reconcile` deletes
-- the rows older than 30 days, through the index on when.
CREATE TABLE refused_items (
    item_id BLOB PRIMARY KEY CHECK (length(item_id) = 16),
    reason TEXT NOT NULL CHECK (reason IN ('not_media', 'not_convertible')),
    sensitive INTEGER NOT NULL CHECK (sensitive IN (0, 1)),
    trashed INTEGER NOT NULL CHECK (trashed IN (0, 1)),
    refused_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

CREATE INDEX refused_items_by_time ON refused_items (refused_at);
