-- Tags, their names and aliases, and which items carry them (docs/design/data-model.md).

-- AUTOINCREMENT, so an ID is never given again: the children's snapshot relies on it.
CREATE TABLE tags (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    parent_id INTEGER REFERENCES tags (id) ON DELETE RESTRICT,
    created_at INTEGER NOT NULL
) STRICT;
CREATE INDEX tags_by_parent ON tags (parent_id);

-- Every name of a tag: its one name and its aliases, in one namespace.
CREATE TABLE tag_names (
    folded TEXT PRIMARY KEY,          -- the name in Rust's Unicode lowercase
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    tag_id INTEGER NOT NULL REFERENCES tags (id) ON DELETE CASCADE,
    alias INTEGER NOT NULL CHECK (alias IN (0, 1))
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX tag_names_one_name ON tag_names (tag_id) WHERE alias = 0;
CREATE INDEX tag_names_by_tag ON tag_names (tag_id);

-- Which items carry which tags, with who added each pair and when.
CREATE TABLE item_tags (
    tag_id INTEGER NOT NULL REFERENCES tags (id) ON DELETE CASCADE,
    item_id BLOB NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    added_at INTEGER NOT NULL,
    added_by INTEGER REFERENCES users (id) ON DELETE SET NULL,
    PRIMARY KEY (tag_id, item_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX item_tags_by_item ON item_tags (item_id);
CREATE INDEX item_tags_by_added_by ON item_tags (added_by);
