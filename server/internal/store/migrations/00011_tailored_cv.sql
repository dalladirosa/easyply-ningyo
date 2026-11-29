-- +goose Up
-- The tailored CV replaces resume_text, which nothing ever filled: the tailoring result
-- (job requirements, checked lines, removed lines) as JSON, or why tailoring failed.
ALTER TABLE packages
    DROP COLUMN IF EXISTS resume_text,
    ADD COLUMN IF NOT EXISTS cv JSONB,
    ADD COLUMN IF NOT EXISTS cv_error TEXT;
