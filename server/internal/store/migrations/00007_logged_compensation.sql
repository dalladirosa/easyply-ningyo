-- +goose Up
-- Ported unchanged from crates/server/migrations/0007_logged_compensation.sql.
-- Quick Log: pay the user typed for an application they sent themselves
-- (career_protocol::Compensation as JSON).

ALTER TABLE applications
    ADD COLUMN IF NOT EXISTS compensation JSONB;
