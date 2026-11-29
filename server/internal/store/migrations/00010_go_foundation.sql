-- +goose Up
-- Go server foundation.

-- The Rust server created this inside its `refresh_fx` handler; it belongs in a migration.
CREATE TABLE IF NOT EXISTS fx_rates (
    currency   TEXT PRIMARY KEY,
    rate       DOUBLE PRECISION NOT NULL,
    fetched_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- A claim hands out a fresh token; renew/finish/fail must present it, so a worker whose
-- lease expired can never overwrite the work of the worker that took the task over.
ALTER TABLE task_queue ADD COLUMN IF NOT EXISTS lease_token UUID;

-- When each periodic job is next due, per user. The scheduler enqueues a purpose once
-- when it is due and moves `next_due` forward in the same transaction, so a restart or a
-- sleeping Mac runs overdue work once instead of replaying every missed tick.
CREATE TABLE IF NOT EXISTS schedules (
    user_id  UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    purpose  TEXT NOT NULL,
    next_due TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (user_id, purpose)
);
