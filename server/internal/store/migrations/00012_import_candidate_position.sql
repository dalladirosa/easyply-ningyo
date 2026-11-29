-- +goose Up
-- Candidates keep the order the extractor listed them in (a role followed by its bullets), so
-- the review step reads like the CV and applied facts are created in that order.
ALTER TABLE import_candidates ADD COLUMN IF NOT EXISTS position BIGINT GENERATED ALWAYS AS IDENTITY;
