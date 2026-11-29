-- +goose Up
-- Ported unchanged from crates/server/migrations/0004_eval.sql.
-- M3.3/M3.4: extracted requirements on jobs; score + explanation on applications.

ALTER TABLE jobs
    ADD COLUMN IF NOT EXISTS requirements JSONB;

ALTER TABLE applications
    ADD COLUMN IF NOT EXISTS score_reasons JSONB NOT NULL DEFAULT '[]',
    ADD COLUMN IF NOT EXISTS evaluated_at TIMESTAMPTZ;
