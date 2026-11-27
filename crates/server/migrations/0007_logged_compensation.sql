-- Quick Log: pay the user typed for an application they sent themselves
-- (career_protocol::Compensation as JSON).

ALTER TABLE applications
    ADD COLUMN IF NOT EXISTS compensation JSONB;
