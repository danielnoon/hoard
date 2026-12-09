-- What the grids of All, the Inbox and the Trash read by position (docs/design/server.md).
-- Each is partial on its place's condition and holds the sort value, then the ID that
-- breaks ties, then `sensitive`, so that skipping to an offset, with or without the
-- sensitive filter, and counting, run on the index without reading the rows.
CREATE INDEX items_all_by_added ON items (added_at, id, sensitive)
    WHERE trashed_at IS NULL;
CREATE INDEX items_inbox_by_added ON items (added_at, id, sensitive)
    WHERE trashed_at IS NULL AND inbox = 1;
CREATE INDEX items_trash_by_trashed ON items (trashed_at, id, sensitive)
    WHERE trashed_at IS NOT NULL;
