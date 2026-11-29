-- +goose Up
-- Ported unchanged from crates/server/migrations/0008_agent_settings.sql.
-- Agent Settings: each user's own model providers (keys sealed with ENCRYPTION_KEY) and
-- which model the agent uses for drafting (primary) and background scans (scout).

CREATE TABLE IF NOT EXISTS agent_providers (
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    provider    TEXT NOT NULL,              -- commandcode | custom
    base_url    TEXT NOT NULL,
    api_key_enc BYTEA NOT NULL,
    key_hint    TEXT NOT NULL DEFAULT '',   -- last 4 characters, for display
    models      JSONB NOT NULL DEFAULT '[]',-- model ids pinned in the picker
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, provider)
);

CREATE TABLE IF NOT EXISTS agent_settings (
    user_id       UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    primary_model TEXT,                     -- "provider/model"
    scout_model   TEXT,                     -- "provider/model"; NULL = primary
    voice_name    TEXT NOT NULL DEFAULT '',
    voice_guide   TEXT NOT NULL DEFAULT '',
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);
