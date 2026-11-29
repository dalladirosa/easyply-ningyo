-- +goose Up
-- Feedback memory: what the user's own choices say about their taste, and the short
-- preference notes distilled from them. A signal is recorded where the choice happens
-- (a skip with a reason, an edited drafted answer, an employer's reply) and consumed once
-- by the distil task. Only notes the user approved reach the scoring and drafting prompts.

CREATE TABLE IF NOT EXISTS feedback_signals (
    id           BIGSERIAL PRIMARY KEY,
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind         TEXT NOT NULL CHECK (kind IN ('skip', 'answer_edit', 'email_outcome')),
    detail       JSONB NOT NULL,                -- untrusted text, each value capped when recorded
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    distilled_at TIMESTAMPTZ
);
CREATE INDEX IF NOT EXISTS feedback_signals_new ON feedback_signals(user_id, id) WHERE distilled_at IS NULL;

CREATE TABLE IF NOT EXISTS feedback_notes (
    id         UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    text       TEXT NOT NULL,
    state      TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'approved', 'rejected')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS feedback_notes_user ON feedback_notes(user_id, state);
