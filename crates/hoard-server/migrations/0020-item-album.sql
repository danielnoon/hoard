-- `album` is a built-in text field (docs/design/data-model.md, "Fields"). No item's
-- changed date moves.
ALTER TABLE items ADD COLUMN album TEXT;

-- The full-text table and its triggers go before any value moves, so that no value is
-- indexed twice; all are made again below.
DROP TRIGGER item_text_on_insert;
DROP TRIGGER item_text_on_update;
DROP TRIGGER item_text_on_delete;
DROP TRIGGER item_text_on_field_insert;
DROP TRIGGER item_text_on_field_update;
DROP TRIGGER item_text_on_field_delete;
DROP TABLE item_text;

-- A custom text field of the key `album` is the new field: its values move into the
-- column, and it is removed. Its rows are deleted by hand, as no foreign key cascades
-- while a migration runs.
UPDATE items SET album = item_fields.text_value
FROM item_fields JOIN fields ON fields.id = item_fields.field_id
WHERE item_fields.item_id = items.id AND fields.key_folded = 'album' AND fields.type = 'text';
DELETE FROM item_fields
WHERE field_id IN (SELECT id FROM fields WHERE key_folded = 'album' AND type = 'text');
DELETE FROM fields WHERE key_folded = 'album' AND type = 'text';

-- One of another type cannot be merged: it gives up the key for the first free one of
-- `album_custom`, `album_custom_2`, `album_custom_3`, ...
CREATE TEMP TABLE album_renamed AS
WITH RECURSIVE candidate (n, key) AS (
    SELECT 1, 'album_custom'
    UNION ALL
    SELECT n + 1, 'album_custom_' || (n + 1) FROM candidate
    WHERE EXISTS (SELECT 1 FROM fields WHERE key_folded = candidate.key)
)
SELECT fields.id, candidate.key FROM fields, candidate
WHERE fields.key_folded = 'album'
  AND NOT EXISTS (SELECT 1 FROM fields AS other WHERE other.key_folded = candidate.key);

-- A smart collection's saved sort follows the field, as it does when a key is changed
-- (`collections::rename_sort_key`).
UPDATE collections SET sort = album_renamed.key || substr(sort, instr(sort, ':'))
FROM album_renamed
WHERE smart = 1 AND hoard_fold(substr(sort, 1, instr(sort, ':') - 1)) = 'album';

UPDATE fields SET key = album_renamed.key, key_folded = album_renamed.key
FROM album_renamed WHERE fields.id = album_renamed.id;
DROP TABLE album_renamed;

-- The full-text table is made again with an `album` column, as 0014 made it.
CREATE VIRTUAL TABLE item_text USING fts5(
    title, description, artist, album, fields,
    tokenize = 'unicode61 remove_diacritics 2'
);

INSERT INTO item_text (rowid, title, description, artist, album, fields)
SELECT items.text_key, items.title, items.description, items.artist, items.album,
       (SELECT group_concat(item_fields.text_value, ' ') FROM item_fields
        JOIN fields ON fields.id = item_fields.field_id
        WHERE item_fields.item_id = items.id AND fields.type = 'text')
FROM items;

-- The key is set first, then read back for the full-text row.
CREATE TRIGGER item_text_on_insert AFTER INSERT ON items
BEGIN
    UPDATE items SET text_key = (SELECT coalesce(max(text_key), 0) + 1 FROM items)
    WHERE rowid = NEW.rowid AND text_key IS NULL;
    INSERT INTO item_text (rowid, title, description, artist, album, fields)
    SELECT text_key, NEW.title, NEW.description, NEW.artist, NEW.album, NULL FROM items
    WHERE rowid = NEW.rowid;
END;

CREATE TRIGGER item_text_on_update AFTER UPDATE OF title, description, artist, album ON items
BEGIN
    UPDATE item_text
    SET title = NEW.title, description = NEW.description, artist = NEW.artist, album = NEW.album
    WHERE rowid = NEW.text_key;
END;

CREATE TRIGGER item_text_on_delete AFTER DELETE ON items
BEGIN
    DELETE FROM item_text WHERE rowid = OLD.text_key;
END;

-- An item's custom text values, rebuilt whenever one of its values changes.
CREATE TRIGGER item_text_on_field_insert AFTER INSERT ON item_fields
BEGIN
    UPDATE item_text SET fields =
        (SELECT group_concat(item_fields.text_value, ' ') FROM item_fields
         JOIN fields ON fields.id = item_fields.field_id
         WHERE item_fields.item_id = NEW.item_id AND fields.type = 'text')
    WHERE rowid = (SELECT text_key FROM items WHERE id = NEW.item_id);
END;

CREATE TRIGGER item_text_on_field_update AFTER UPDATE ON item_fields
BEGIN
    UPDATE item_text SET fields =
        (SELECT group_concat(item_fields.text_value, ' ') FROM item_fields
         JOIN fields ON fields.id = item_fields.field_id
         WHERE item_fields.item_id = OLD.item_id AND fields.type = 'text')
    WHERE rowid = (SELECT text_key FROM items WHERE id = OLD.item_id);
    UPDATE item_text SET fields =
        (SELECT group_concat(item_fields.text_value, ' ') FROM item_fields
         JOIN fields ON fields.id = item_fields.field_id
         WHERE item_fields.item_id = NEW.item_id AND fields.type = 'text')
    WHERE rowid = (SELECT text_key FROM items WHERE id = NEW.item_id);
END;

CREATE TRIGGER item_text_on_field_delete AFTER DELETE ON item_fields
BEGIN
    UPDATE item_text SET fields =
        (SELECT group_concat(item_fields.text_value, ' ') FROM item_fields
         JOIN fields ON fields.id = item_fields.field_id
         WHERE item_fields.item_id = OLD.item_id AND fields.type = 'text')
    WHERE rowid = (SELECT text_key FROM items WHERE id = OLD.item_id);
END;
