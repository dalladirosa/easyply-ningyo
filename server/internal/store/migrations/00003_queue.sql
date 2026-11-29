-- +goose Up
-- Ported unchanged from crates/server/migrations/0003_queue.sql.
-- M3.1: agent task queue + discovered jobs + applications board.

-- Lease-based work queue. One pending row per (user, kind) so re-triggering a
-- task just nudges run_after instead of stacking duplicates.
CREATE TABLE IF NOT EXISTS task_queue (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind        TEXT NOT NULL,               -- 'discovery', 'evaluate:{app}', 'email_sync', ...
    payload     JSONB NOT NULL DEFAULT '{}',
    status      TEXT NOT NULL DEFAULT 'pending',  -- pending|running|done|failed|dead
    attempts    INT NOT NULL DEFAULT 0,
    max_attempts INT NOT NULL DEFAULT 5,
    run_after   TIMESTAMPTZ NOT NULL DEFAULT now(),
    lease_until TIMESTAMPTZ,
    error       TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX IF NOT EXISTS task_queue_one_pending
    ON task_queue(user_id, kind) WHERE status = 'pending';
CREATE INDEX IF NOT EXISTS task_queue_claim
    ON task_queue(status, run_after);

-- A posting a source adapter found. `source`+`external_id` dedupes across runs;
-- `match_key` is the fallback for URL-added jobs with no stable id.
CREATE TABLE IF NOT EXISTS jobs (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    source      TEXT NOT NULL,               -- greenhouse|lever|ashby|url|email|demo
    external_id TEXT,
    title       TEXT NOT NULL,
    company     TEXT NOT NULL,
    location    TEXT,
    url         TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    match_key   TEXT NOT NULL,
    closed_at   TIMESTAMPTZ,
    seen_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, match_key),
    UNIQUE (user_id, source, external_id)
);
CREATE INDEX IF NOT EXISTS jobs_user_seen ON jobs(user_id, seen_at DESC);

-- The board card: one application per job the agent or user picks up.
CREATE TABLE IF NOT EXISTS applications (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    job_id      UUID NOT NULL REFERENCES jobs(id) ON DELETE CASCADE,
    status      TEXT NOT NULL DEFAULT 'discovered',   -- snake_case pipeline state
    score       SMALLINT,
    score_detail JSONB NOT NULL DEFAULT '{}',
    notes       TEXT NOT NULL DEFAULT '',
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, job_id)
);
CREATE INDEX IF NOT EXISTS applications_user ON applications(user_id, status);
