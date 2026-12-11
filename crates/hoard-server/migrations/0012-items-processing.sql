-- Whether an item is still being processed: made by a commit, its `probe` and
-- `thumbnails` jobs not both ended yet (decision 0057). A processing item is in no grid,
-- search or count. Every item already here is ready.
ALTER TABLE items ADD COLUMN processing INTEGER NOT NULL DEFAULT 0
    CHECK (processing IN (0, 1));

-- The grids of All, the Inbox and the Trash leave processing items out, so the partial
-- indexes of 0007 take the condition into theirs: a grid's range and count stay on an
-- index without reading the rows.
DROP INDEX items_all_by_added;
DROP INDEX items_inbox_by_added;
DROP INDEX items_trash_by_trashed;
CREATE INDEX items_all_by_added ON items (added_at, id, sensitive)
    WHERE trashed_at IS NULL AND processing = 0;
CREATE INDEX items_inbox_by_added ON items (added_at, id, sensitive)
    WHERE trashed_at IS NULL AND inbox = 1 AND processing = 0;
CREATE INDEX items_trash_by_trashed ON items (trashed_at, id, sensitive)
    WHERE trashed_at IS NOT NULL AND processing = 0;
