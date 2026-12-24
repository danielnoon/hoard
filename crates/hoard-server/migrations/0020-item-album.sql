-- `album` is a built-in text field (docs/design/data-model.md, "Fields"). No item's
-- changed date moves.
ALTER TABLE items ADD COLUMN album TEXT;

-- A custom text field of the key `album` is the new field: its values move into the
-- column, and it is removed. Its rows are deleted by hand, as no foreign key cascades
-- while a migration runs.
UPDATE items SET album = item_fields.text_value
FROM item_fields JOIN fields ON fields.id = item_fields.field_id
WHERE item_fields.item_id = items.id AND fields.key_folded = 'album' AND fields.type = 'text';
DELETE FROM item_fields
WHERE field_id IN (SELECT id FROM fields WHERE key_folded = 'album' AND type = 'text');
DELETE FROM fields WHERE key_folded = 'album' AND type = 'text';

-- One of another type cannot be merged: it gives up the key.
UPDATE fields SET (key, key_folded) =
    (SELECT free.key, free.key FROM
        (SELECT CASE
             WHEN EXISTS (SELECT 1 FROM fields WHERE key_folded = 'album_custom')
             THEN 'album_custom_' || fields.id
             ELSE 'album_custom'
         END AS key) AS free)
WHERE key_folded = 'album';

-- The full-text table is made again with an `album` column, as 0014 made it.
DROP TRIGGER item_text_on_insert;
DROP TRIGGER item_text_on_update;
DROP TABLE item_text;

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
