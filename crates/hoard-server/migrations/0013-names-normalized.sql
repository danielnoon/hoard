-- Names, keys and their folded columns in the form the code now keeps: NFC, without
-- invisible characters (docs/design/data-model.md, "Tags"), and blank text values cleared
-- (docs/design/data-model.md, "Fields"). The functions are Hoard's own, added to the
-- connection before migrating (`db::add_functions`): `hoard_name(text)` and
-- `hoard_key(text)` answer what `names::valid_name` and `fields::valid_key` would store,
-- or NULL when they would refuse the text, and then the row is left as it is. OR IGNORE:
-- a row whose new form collides with another keeps its old text, rather than failing
-- the server's start.
UPDATE OR IGNORE tag_names SET name = hoard_name(name), folded = hoard_fold(name)
    WHERE hoard_name(name) IS NOT NULL;
UPDATE OR IGNORE collections SET name = hoard_name(name), folded = hoard_fold(name)
    WHERE hoard_name(name) IS NOT NULL;
UPDATE OR IGNORE fields SET key = hoard_key(key), key_folded = hoard_fold(key)
    WHERE hoard_key(key) IS NOT NULL;
UPDATE OR IGNORE fields SET name = hoard_name(name), name_folded = hoard_fold(name)
    WHERE hoard_name(name) IS NOT NULL;
UPDATE OR IGNORE field_choices SET name = hoard_name(name), folded = hoard_fold(name)
    WHERE hoard_name(name) IS NOT NULL;

-- A text value that is blank once trimmed is no value.
UPDATE items SET title = NULL WHERE hoard_blank(title);
UPDATE items SET description = NULL WHERE hoard_blank(description);
UPDATE items SET artist = NULL WHERE hoard_blank(artist);
DELETE FROM item_fields
WHERE hoard_blank(text_value)
  AND field_id IN (SELECT id FROM fields WHERE type = 'text');
