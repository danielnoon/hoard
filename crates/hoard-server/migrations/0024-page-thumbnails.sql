-- The `thumbnails` job makes those of every page now, not of the first alone
-- (docs/design/server.md, "Pages"): one is queued for each item of more than one page
-- already here, in the Trash or not. A processing item's own jobs are still to run.
INSERT INTO jobs (kind, payload, run_at, enqueued_at)
SELECT 'thumbnails',
       json_object(
           'item',
           lower(
               substr(hex(id), 1, 8) || '-' || substr(hex(id), 9, 4) || '-' ||
               substr(hex(id), 13, 4) || '-' || substr(hex(id), 17, 4) || '-' ||
               substr(hex(id), 21)
           ),
           'device', NULL
       ),
       CAST(unixepoch('subsec') * 1000 AS INTEGER),
       CAST(unixepoch('subsec') * 1000 AS INTEGER)
FROM items
WHERE processing = 0
  AND (SELECT count(*) FROM pages WHERE pages.item_id = items.id) > 1
ORDER BY added_at, id;
