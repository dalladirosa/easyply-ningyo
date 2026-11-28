-- +goose Up
-- Ported unchanged from crates/server/migrations/0006_packages.sql.
-- M5: application packages (resume + answers), approvals, apply sessions.

-- The deterministic preparation output: which answers go into which fields,
-- with provenance. One row per application, superseded on re-prepare.
CREATE TABLE IF NOT EXISTS packages (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    application_id UUID NOT NULL REFERENCES applications(id) ON DELETE CASCADE,
    version      INTEGER NOT NULL DEFAULT 1,
    resume_text  TEXT NOT NULL DEFAULT '',
    cover_letter TEXT NOT NULL DEFAULT '',
    answers      JSONB NOT NULL DEFAULT '[]',   -- [{field,label,required,category,value,source}]
    warnings     JSONB NOT NULL DEFAULT '[]',
    adapter      TEXT NOT NULL DEFAULT 'manual', -- assisted_greenhouse|manual
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (application_id, version)
);

-- A question the agent cannot answer on its own (or a submit gate).
CREATE TABLE IF NOT EXISTS approvals (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    application_id UUID REFERENCES applications(id) ON DELETE CASCADE,
    kind         TEXT NOT NULL,                  -- screening_answer|submit_application|email_review
    field        TEXT NOT NULL DEFAULT '',       -- form field name for screening answers
    question     TEXT NOT NULL DEFAULT '',
    category     TEXT NOT NULL DEFAULT 'other',
    risk         TEXT NOT NULL DEFAULT 'low',    -- low|sensitive|legal
    proposed     TEXT,
    answer_source TEXT NOT NULL DEFAULT 'none',
    explanation  TEXT NOT NULL DEFAULT '',
    state        TEXT NOT NULL DEFAULT 'pending',-- pending|approved|skipped|expired|superseded
    answer       TEXT,                           -- approved/edited answer
    expires_at   TIMESTAMPTZ,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    resolved_at  TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS idx_approvals_pending
    ON approvals(user_id, state, created_at) WHERE state = 'pending';

-- Saved answers reusable across applications ("never re-ask").
CREATE TABLE IF NOT EXISTS saved_answers (
    id       UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id  UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    category TEXT NOT NULL,
    answer   TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, category)
);

-- An assisted-apply or manual-handoff attempt's evidence trail lives on the
-- application row itself (submitted_at, evidence) — no separate table needed
-- for M5. `apply_sessions` tracks the live window's lease so a crash never
-- leaves a phantom "submitting".
CREATE TABLE IF NOT EXISTS apply_sessions (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    application_id UUID NOT NULL REFERENCES applications(id) ON DELETE CASCADE,
    state        TEXT NOT NULL DEFAULT 'open',  -- open|evidence|abandoned|expired
    url          TEXT NOT NULL DEFAULT '',
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at   TIMESTAMPTZ NOT NULL DEFAULT now() + interval '30 minutes',
    closed_at    TIMESTAMPTZ
);

ALTER TABLE applications
    ADD COLUMN IF NOT EXISTS package JSONB,
    ADD COLUMN IF NOT EXISTS evidence JSONB,
    ADD COLUMN IF NOT EXISTS submitted_at TIMESTAMPTZ;
