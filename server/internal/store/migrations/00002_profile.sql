-- +goose Up
-- Ported unchanged from crates/server/migrations/0002_profile.sql.
-- M2 profile domain: facts, source documents, imports, preferences, policy.

-- Career facts: the small checkable statements a CV is built from.
CREATE TABLE IF NOT EXISTS career_facts (
    id          BIGSERIAL PRIMARY KEY,
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    section     TEXT NOT NULL,             -- contact|summary|experience|skills|education|told_user|extras
    kind        TEXT NOT NULL,             -- FactKind::name()
    text        TEXT NOT NULL,
    role_meta   JSONB NOT NULL DEFAULT '{}',
    source      TEXT NOT NULL DEFAULT 'user',
    user_owned  BOOLEAN NOT NULL DEFAULT FALSE,
    differs     BOOLEAN NOT NULL DEFAULT FALSE,
    answers     TEXT,                      -- for `told`: the requirement it answers
    match_key   TEXT NOT NULL,
    tombstone_key TEXT,
    deleted_at  TIMESTAMPTZ,               -- tombstone: soft delete so re-imports skip it
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, match_key)
);
CREATE INDEX IF NOT EXISTS career_facts_user_section ON career_facts(user_id, section) WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS career_facts_tombstones ON career_facts(user_id) WHERE deleted_at IS NOT NULL;

-- Encrypted source documents (CVs, bios) uploaded for extraction.
CREATE TABLE IF NOT EXISTS source_documents (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    filename    TEXT NOT NULL,
    content_type TEXT NOT NULL,            -- application/pdf | application/vnd...docx | text/plain
    blob        BYTEA NOT NULL,            -- AES-256-GCM sealed: nonce||ciphertext
    byte_len    INTEGER NOT NULL,          -- plaintext size
    sha256      TEXT NOT NULL,             -- plaintext digest: dedupe + integrity
    imported_at TIMESTAMPTZ,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, sha256)
);

-- One extraction run over one or more documents.
CREATE TABLE IF NOT EXISTS import_batches (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    status      TEXT NOT NULL DEFAULT 'pending',  -- pending|extracting|extracted|reviewed|applied|failed
    error       TEXT,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- A fact the extractor proposed, awaiting the user's review decision.
CREATE TABLE IF NOT EXISTS import_candidates (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    batch_id    UUID NOT NULL REFERENCES import_batches(id) ON DELETE CASCADE,
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    section     TEXT NOT NULL,
    kind        TEXT NOT NULL,
    text        TEXT NOT NULL,
    role_meta   JSONB NOT NULL DEFAULT '{}',
    match_key   TEXT NOT NULL,
    answers     TEXT,
    decision    TEXT NOT NULL DEFAULT 'pending',   -- pending|accept|reject
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS import_candidates_batch ON import_candidates(batch_id, decision);

-- Which source documents fed a batch (audit + re-import dedupe).
CREATE TABLE IF NOT EXISTS import_batch_documents (
    batch_id    UUID NOT NULL REFERENCES import_batches(id) ON DELETE CASCADE,
    document_id UUID NOT NULL REFERENCES source_documents(id) ON DELETE CASCADE,
    PRIMARY KEY (batch_id, document_id)
);

-- Search/preferences the agent works from (M2.5).
CREATE TABLE IF NOT EXISTS preferences (
    user_id         UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    roles           JSONB NOT NULL DEFAULT '[]',     -- free-text role titles
    seniority       TEXT,
    locations       JSONB NOT NULL DEFAULT '[]',     -- ["remote","nyc",...]
    remote          TEXT NOT NULL DEFAULT 'any',     -- any|remote|hybrid|onsite
    salary_min      INTEGER,
    salary_currency TEXT,
    visa_needed     BOOLEAN,
    exclusions      JSONB NOT NULL DEFAULT '[]',     -- companies/domains to skip
    policy          JSONB NOT NULL DEFAULT '{}',     -- autonomy limits etc. (M6)
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
