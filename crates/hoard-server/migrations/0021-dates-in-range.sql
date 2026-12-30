-- A date is from 0001-01-02 to 9999-12-30, UTC (docs/design/data-model.md, Fields;
-- decision 0189). The ones stored outside it are emptied, in milliseconds since the
-- epoch. No item's changed date moves.
UPDATE items SET content_at = NULL
WHERE content_at NOT BETWEEN -62135510400000 AND 253402214399999;

DELETE FROM item_fields
WHERE integer_value NOT BETWEEN -62135510400000 AND 253402214399999
  AND field_id IN (SELECT id FROM fields WHERE type = 'date');
