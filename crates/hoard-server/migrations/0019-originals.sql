-- Originals (docs/design/server.md, "Converting"; data-model.md, "Items and their
-- files"). A page whose file was converted keeps that file as its original: a version
-- that is never the default, which the `convert` job's write keeps (a CHECK across rows
-- would need a rebuild). `convertible` is the probe's finding on a page's default
-- version, a picture or an animation outside the set, which the write that ends the
-- probe reads to enqueue its `convert`.
ALTER TABLE versions ADD COLUMN is_original INTEGER NOT NULL DEFAULT 0
    CHECK (is_original IN (0, 1));
ALTER TABLE versions ADD COLUMN convertible INTEGER NOT NULL DEFAULT 0
    CHECK (convertible IN (0, 1));
