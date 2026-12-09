-- Collections, regular and smart, and the items of the regular ones in their order
-- (docs/design/data-model.md).

-- AUTOINCREMENT, so an ID is never given again: the children's snapshot relies on it.
CREATE TABLE collections (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- Deleting a collection deletes everything beneath it.
    parent_id INTEGER REFERENCES collections (id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    folded TEXT NOT NULL,                     -- names::fold(name)
    -- Its place among its siblings; with gaps, ties broken by ID.
    position INTEGER NOT NULL,
    smart INTEGER NOT NULL CHECK (smart IN (0, 1)),
    query TEXT,                               -- a smart collection's query, as given
    sort TEXT,                                -- a smart collection's sort, as given; null for the default
    created_at INTEGER NOT NULL,
    CHECK ((smart = 1) = (query IS NOT NULL)),
    CHECK (smart = 1 OR sort IS NULL)
) STRICT;
-- One name per parent; the top level is parent 0, which no collection has.
CREATE UNIQUE INDEX collections_one_name ON collections (coalesce(parent_id, 0), folded);
CREATE INDEX collections_by_parent ON collections (parent_id, position);

-- The items of a regular collection, in its order.
CREATE TABLE collection_items (
    collection_id INTEGER NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
    item_id BLOB NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    added_at INTEGER NOT NULL,
    added_by INTEGER REFERENCES users (id) ON DELETE SET NULL,
    PRIMARY KEY (collection_id, item_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX collection_items_in_order ON collection_items (collection_id, position);
CREATE INDEX collection_items_by_item ON collection_items (item_id);
CREATE INDEX collection_items_by_added_by ON collection_items (added_by);
