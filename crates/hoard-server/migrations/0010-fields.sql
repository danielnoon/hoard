-- A field an admin defined. AUTOINCREMENT, so an ID is never given again.
CREATE TABLE fields (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    key TEXT NOT NULL,
    key_folded TEXT NOT NULL UNIQUE,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    name_folded TEXT NOT NULL UNIQUE,
    type TEXT NOT NULL CHECK (type IN ('text', 'number', 'date', 'url', 'choice', 'yes_no')),
    created_at INTEGER NOT NULL
) STRICT;

-- The choices of a single-choice field, in the order given.
CREATE TABLE field_choices (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    field_id INTEGER NOT NULL REFERENCES fields (id) ON DELETE CASCADE,
    name TEXT NOT NULL CHECK (length(trim(name)) > 0),
    folded TEXT NOT NULL,
    position INTEGER NOT NULL,
    UNIQUE (field_id, folded)
) STRICT;

-- An item's value for a custom field; no row is an empty value. Exactly one of the
-- value columns is set, the one the field's type uses.
CREATE TABLE item_fields (
    item_id BLOB NOT NULL REFERENCES items (id) ON DELETE CASCADE,
    field_id INTEGER NOT NULL REFERENCES fields (id) ON DELETE CASCADE,
    text_value TEXT,                 -- text, url
    number_value REAL,               -- number
    integer_value INTEGER,           -- date (milliseconds), yes/no (0 or 1)
    -- A choice in use cannot be deleted: removing it is refused while items use it.
    choice_id INTEGER REFERENCES field_choices (id) ON DELETE RESTRICT,
    PRIMARY KEY (item_id, field_id),
    CHECK ((text_value IS NOT NULL) + (number_value IS NOT NULL)
           + (integer_value IS NOT NULL) + (choice_id IS NOT NULL) = 1)
) STRICT, WITHOUT ROWID;
CREATE INDEX item_fields_by_field ON item_fields (field_id);
CREATE INDEX item_fields_by_choice ON item_fields (choice_id);
