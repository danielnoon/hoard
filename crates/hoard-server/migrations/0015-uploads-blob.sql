-- Records the blob an upload's file was adopted into so a failed commit can be retried
-- without re-uploading (docs/design/server.md).
ALTER TABLE uploads ADD COLUMN blob_id TEXT
    CHECK (blob_id IS NULL OR (
        length(blob_id) = 67 AND length(CAST(blob_id AS BLOB)) = 67
        AND substr(blob_id, 1, 3) = 'b3:'
        AND substr(blob_id, 4) NOT GLOB '*[^0-9a-f]*'
    ));

CREATE INDEX uploads_by_blob ON uploads (blob_id) WHERE blob_id IS NOT NULL;
