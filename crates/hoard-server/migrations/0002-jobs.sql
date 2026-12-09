-- Background work (docs/design/server.md, "Jobs"). A row is enqueued in the same
-- transaction as the change that needs it. A job that succeeds is deleted; one that runs
-- out of attempts, or fails for good, stays as 'failed'.
CREATE TABLE jobs (
    -- Never reused, so an ID a subscriber has seen names one job only.
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    -- The job's kind, `Job::KIND`.
    kind TEXT NOT NULL,
    -- The job itself, as its kind serialises it.
    payload TEXT NOT NULL CHECK (json_valid(payload)),
    state TEXT NOT NULL DEFAULT 'queued' CHECK (state IN ('queued', 'running', 'failed')),
    -- Attempts begun, the one running included.
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    -- A queued job runs no earlier than this.
    run_at INTEGER NOT NULL,
    enqueued_at INTEGER NOT NULL,
    -- Set when the job failed for good, as is its last error.
    failed_at INTEGER,
    -- The last failure's message, kept while the job is retried.
    last_error TEXT,
    CHECK ((state = 'failed') = (failed_at IS NOT NULL))
) STRICT;

-- Each kind's queued jobs in the order they are taken: due first, then oldest.
CREATE INDEX jobs_queued ON jobs (kind, run_at, id) WHERE state = 'queued';
