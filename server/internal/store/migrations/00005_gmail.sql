-- +goose Up
-- Ported unchanged from crates/server/migrations/0005_gmail.sql.
-- M4: email integrations (Gmail OAuth), synced emails, interviews, notifications.

CREATE TABLE IF NOT EXISTS email_connections (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    provider    TEXT NOT NULL DEFAULT 'gmail',
    address     TEXT NOT NULL,                      -- the connected mailbox address
    access      BYTEA NOT NULL,                     -- sealed access token
    refresh     BYTEA NOT NULL,                     -- sealed refresh token
    expires_at  TIMESTAMPTZ NOT NULL,               -- access token expiry (UTC)
    history_id  TEXT,                               -- last gmail history cursor
    sync_cursor TEXT NOT NULL DEFAULT '',           -- resume point for incremental sync
    enabled     BOOLEAN NOT NULL DEFAULT true,
    status      TEXT NOT NULL DEFAULT 'connected',  -- connected|reconnect_required|revoked|error
    last_synced_at TIMESTAMPTZ,
    last_error  TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, provider, address)
);

-- OAuth state tickets: one-time, 10 min TTL, consumed by the callback.
CREATE TABLE IF NOT EXISTS oauth_states (
    state       TEXT PRIMARY KEY,
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    verifier    BYTEA NOT NULL,                 -- sealed PKCE code_verifier
    expires_at  TIMESTAMPTZ NOT NULL,
    used_at     TIMESTAMPTZ
);

-- One row per fetched message; gmail's stable message id is the dedupe key.
CREATE TABLE IF NOT EXISTS emails (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    connection_id UUID NOT NULL REFERENCES email_connections(id) ON DELETE CASCADE,
    external_id  TEXT NOT NULL,
    thread_id    TEXT NOT NULL DEFAULT '',
    sender       TEXT NOT NULL DEFAULT '',
    subject      TEXT NOT NULL DEFAULT '',
    snippet      TEXT NOT NULL DEFAULT '',
    body         TEXT NOT NULL DEFAULT '',
    received_at  TIMESTAMPTZ,
    kind         TEXT NOT NULL DEFAULT 'other',     -- recruiter|interview|rejection|newsletter|other
    match_score  INTEGER,                           -- 0-100 when kind=recruiter
    match_reasons JSONB NOT NULL DEFAULT '{}',
    classified_at TIMESTAMPTZ,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (connection_id, external_id)
);
CREATE INDEX IF NOT EXISTS idx_emails_conn ON emails(connection_id, kind, received_at DESC);

-- Interviews parsed/detected from classified mail (and later, manual adds).
CREATE TABLE IF NOT EXISTS interviews (
    id           UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    email_id     UUID REFERENCES emails(id) ON DELETE SET NULL,
    company      TEXT NOT NULL DEFAULT '',
    role         TEXT NOT NULL DEFAULT '',
    scheduled_at TIMESTAMPTZ,                       -- NULL = unscheduled/confirmed date unknown
    location     TEXT NOT NULL DEFAULT '',
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- In-app notifications: SSE fans out `notification` events from these rows.
CREATE TABLE IF NOT EXISTS notifications (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind        TEXT NOT NULL,                      -- job_opportunity|email_review|approval_due|interview|system
    title       TEXT NOT NULL DEFAULT '',
    body        TEXT NOT NULL DEFAULT '',
    priority    INTEGER NOT NULL DEFAULT 1,         -- 0 low, 1 normal, 2 high
    entity_kind TEXT,
    entity_id   TEXT,
    delivered_at TIMESTAMPTZ,
    read_at     TIMESTAMPTZ,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS idx_notifications_pending
    ON notifications(user_id, created_at DESC)
    WHERE read_at IS NULL;
