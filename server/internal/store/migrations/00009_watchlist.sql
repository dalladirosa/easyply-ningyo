-- +goose Up
-- Ported unchanged from crates/server/migrations/0009_watchlist.sql.
-- Watchlist: the last check of each watched board (so an unreachable board is shown, not
-- silently skipped) and which board each job came from (so a role that disappears from
-- its board can be marked closed).

CREATE TABLE IF NOT EXISTS source_checks (
    user_id        UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    ats            TEXT NOT NULL,
    token          TEXT NOT NULL,
    checked_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    ok             BOOLEAN NOT NULL,
    status_code    INT,                 -- HTTP status of a failed check
    error          TEXT,
    failing_since  TIMESTAMPTZ,         -- first failed check of the current failure run
    open_count     INT NOT NULL DEFAULT 0,
    matching_count INT NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, ats, token)
);

ALTER TABLE jobs ADD COLUMN IF NOT EXISTS board TEXT;
CREATE INDEX IF NOT EXISTS jobs_user_board ON jobs(user_id, source, board) WHERE closed_at IS NULL;
