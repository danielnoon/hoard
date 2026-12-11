-- A stable key for the full-text table (docs/design/server.md, "Search"). `item_text`
-- was keyed on `items.rowid`, which `VACUUM` may renumber for a table with no integer
-- primary key; it is keyed now on `items.text_key`, which nothing renumbers. A new item's
-- key is the greatest plus one, set by the insert trigger below; SQLite's `ALTER TABLE`
-- cannot add a NOT NULL column without a default, so the trigger after it keeps the key
-- from being cleared or changed.
ALTER TABLE items ADD COLUMN text_key INTEGER;
UPDATE items SET text_key = rowid;
CREATE UNIQUE INDEX items_text_key ON items (text_key);

-- Once set, the key never changes: the full-text row is keyed on it. (Setting it from
-- null, as the insert trigger below does, is not a change.)
CREATE TRIGGER items_text_key_on_update AFTER UPDATE OF text_key ON items
WHEN OLD.text_key IS NOT NULL AND NEW.text_key IS NOT OLD.text_key
BEGIN
    SELECT RAISE(ABORT, 'items.text_key does not change');
END;

DROP TRIGGER item_text_on_insert;
DROP TRIGGER item_text_on_update;
DROP TRIGGER item_text_on_delete;
DROP TRIGGER item_text_on_field_insert;
DROP TRIGGER item_text_on_field_update;
DROP TRIGGER item_text_on_field_delete;
DROP TABLE item_text;

CREATE VIRTUAL TABLE item_text USING fts5(
    title, description, artist, fields,
    tokenize = 'unicode61 remove_diacritics 2'
);

INSERT INTO item_text (rowid, title, description, artist, fields)
SELECT items.text_key, items.title, items.description, items.artist,
       (SELECT group_concat(item_fields.text_value, ' ') FROM item_fields
        JOIN fields ON fields.id = item_fields.field_id
        WHERE item_fields.item_id = items.id AND fields.type = 'text')
FROM items;

-- The key is set first, then read back for the full-text row.
CREATE TRIGGER item_text_on_insert AFTER INSERT ON items
BEGIN
    UPDATE items SET text_key = (SELECT coalesce(max(text_key), 0) + 1 FROM items)
    WHERE rowid = NEW.rowid AND text_key IS NULL;
    INSERT INTO item_text (rowid, title, description, artist, fields)
    SELECT text_key, NEW.title, NEW.description, NEW.artist, NULL FROM items
    WHERE rowid = NEW.rowid;
END;

CREATE TRIGGER item_text_on_update AFTER UPDATE OF title, description, artist ON items
BEGIN
    UPDATE item_text SET title = NEW.title, description = NEW.description, artist = NEW.artist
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
