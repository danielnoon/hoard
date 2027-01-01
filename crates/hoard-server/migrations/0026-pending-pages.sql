-- Pages added to an item that exists (docs/design/server.md, "Pages"): a page is pending
-- until its file is read, converted and thumbnailed, and then joins the item. It has its
-- position from the start, after every page of the item. Who added it, and with which
-- device, is kept until it joins: the item's changed by and the notice name them.
ALTER TABLE pages ADD COLUMN pending INTEGER NOT NULL DEFAULT 0 CHECK (pending IN (0, 1));
ALTER TABLE pages ADD COLUMN pending_by INTEGER REFERENCES users (id) ON DELETE SET NULL;
ALTER TABLE pages ADD COLUMN pending_device INTEGER;

-- The pending pages, few at any time: what the write that ends a job, and the ready sweep,
-- read.
CREATE INDEX pages_pending ON pages (item_id) WHERE pending = 1;
-- For the removal of a user, which clears the column.
CREATE INDEX pages_by_pending_by ON pages (pending_by) WHERE pending_by IS NOT NULL;
