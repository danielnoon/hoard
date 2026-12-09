-- The words a query's `text:` searches: each item's title, description and artist, and
-- its custom text values joined by spaces, in an FTS5 table whose rowid is the item's
-- rowid (docs/design/server.md, "Search"). Matching ignores case and accents.
CREATE VIRTUAL TABLE item_text USING fts5(
    title, description, artist, fields,
    tokenize = 'unicode61 remove_diacritics 2'
);

INSERT INTO item_text (rowid, title, description, artist, fields)
SELECT items.rowid, items.title, items.description, items.artist,
       (SELECT group_concat(item_fields.text_value, ' ') FROM item_fields
        JOIN fields ON fields.id = item_fields.field_id
        WHERE item_fields.item_id = items.id AND fields.type = 'text')
FROM items;

CREATE TRIGGER item_text_on_insert AFTER INSERT ON items
BEGIN
    INSERT INTO item_text (rowid, title, description, artist, fields)
    VALUES (NEW.rowid, NEW.title, NEW.description, NEW.artist, NULL);
END;

CREATE TRIGGER item_text_on_update AFTER UPDATE OF title, description, artist ON items
BEGIN
    UPDATE item_text SET title = NEW.title, description = NEW.description, artist = NEW.artist
    WHERE rowid = NEW.rowid;
END;

CREATE TRIGGER item_text_on_delete AFTER DELETE ON items
BEGIN
    DELETE FROM item_text WHERE rowid = OLD.rowid;
END;

-- An item's custom text values, rebuilt whenever one of its values changes.
CREATE TRIGGER item_text_on_field_insert AFTER INSERT ON item_fields
BEGIN
    UPDATE item_text SET fields =
        (SELECT group_concat(item_fields.text_value, ' ') FROM item_fields
         JOIN fields ON fields.id = item_fields.field_id
         WHERE item_fields.item_id = NEW.item_id AND fields.type = 'text')
    WHERE rowid = (SELECT rowid FROM items WHERE id = NEW.item_id);
END;

CREATE TRIGGER item_text_on_field_update AFTER UPDATE ON item_fields
BEGIN
    UPDATE item_text SET fields =
        (SELECT group_concat(item_fields.text_value, ' ') FROM item_fields
         JOIN fields ON fields.id = item_fields.field_id
         WHERE item_fields.item_id = OLD.item_id AND fields.type = 'text')
    WHERE rowid = (SELECT rowid FROM items WHERE id = OLD.item_id);
    UPDATE item_text SET fields =
        (SELECT group_concat(item_fields.text_value, ' ') FROM item_fields
         JOIN fields ON fields.id = item_fields.field_id
         WHERE item_fields.item_id = NEW.item_id AND fields.type = 'text')
    WHERE rowid = (SELECT rowid FROM items WHERE id = NEW.item_id);
END;

CREATE TRIGGER item_text_on_field_delete AFTER DELETE ON item_fields
BEGIN
    UPDATE item_text SET fields =
        (SELECT group_concat(item_fields.text_value, ' ') FROM item_fields
         JOIN fields ON fields.id = item_fields.field_id
         WHERE item_fields.item_id = OLD.item_id AND fields.type = 'text')
    WHERE rowid = (SELECT rowid FROM items WHERE id = OLD.item_id);
END;
