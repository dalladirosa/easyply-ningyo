# Validation

## M1 — island foundation

### Build + tests
- `cargo check -p career-island`: 0 errors, 0 warnings.
- `cargo test --workspace`: **264 passed, 0 failed** across core / agent / protocol / app / migrate / l10n / tray-art / island controller+geometry suites.

### Demo run (`CAREER_ISLAND_DEMO=1 CAREER_ISLAND_AUTO_OPEN=1`)
- Window opens at `(864, 39)` — top-center fallback anchor when the real tray icon is
  unobserved (hidden behind the notch). `shell: island window opened at (864.0, 39.0)`.
- Expanded panel renders: menu-bar title, five tabs (Overview · Applications · Approvals ·
  Activity · Agent), pin button, footer actions (Pause agent / Run discovery now).
- Menu bar title updates from snapshot (`DEMO ! 2 approvals` observed).
- Re-entrant GPUI entity bug fixed: `IslandView` bodies take `&Rc<Bus>` instead of
  re-reading the entity during `Render::render`.
- `CAREER_ISLAND_OPEN_PAGE` opens the dashboard straight to a page (dev only).
- `CAREER_ISLAND_AUTO_OPEN` opens the panel pinned under the fallback anchor (dev only).

### Screenshots
- `/tmp/ci-panel.png` — first render (empty state, before snapshot wiring).
- `/tmp/ci-full2.png`, `/tmp/ci-full3.png` — desktop captures (screen locked after first
  wake; lock screen does not expose app windows).

### Known dev environment caveats
- `Control+Option+P` hotkey registration fails when a stale earlier instance holds the
  registration (`HotKey already registered`). Not a code bug — second instance on the same
  host.
- `screencapture` cannot read windows while the screen is locked; the panel was verified
  before the screen locked.

## M2 — server + accounts + profile

### Server skeleton + domain
- `cargo check -p career-server` clean; `career-server migrate/create-user/serve` all run
  against docker-compose Postgres 16 (db `career` on `127.0.0.1:5433`).
- `POST /v1/tokens` issues a working token; unauthenticated requests get `{error}`.
- `GET /v1/events` SSE streams auth-scoped events.

### Profile domain (M2.3–M2.6)
- `POST /v1/documents` stores encrypted source docs; `POST /v1/imports` runs
  `profile_extract` → candidates → apply. Verified with the FixtureProvider end-to-end:
  batch extract → review → apply wrote `career_facts` rows.
- `PATCH /v1/profile/facts/{id}` accepts `text` and/or `role_meta`; `POST
  /v1/profile/tombstones` records deleted keys (`tombstone_key` set, `match_key` synthetic).
- `apply_import` skips candidates whose `tombstone_key` covers the row (incl. role prefix
  keys); `GET/PUT /v1/preferences` round-trips the flat prefs JSON.
- `seed-demo` is idempotent and fills demo@career-island.local with facts/preferences/an
  applied import.

### Client session + migration (M2.7, M2.9)
- `sync.rs` resolves a session from `CAREER_ISLAND_TOKEN` → keychain → file, fetches
  `/v1/snapshot`, writes the on-disk cache, and holds `/v1/events` open.
- Verified live: `CAREER_ISLAND_DB=/tmp/mig.sqlite3 CAREER_ISLAND_TOKEN=…` app run on a
  seeded legacy DB uploaded 2 facts + 1 tombstone, then dropped `facts`/`tombstones`/
  `answers` locally (`Moved 2 facts to your account.` in log).
- `cargo test -p career-island`: 96 passed, 0 failed.

## M3 — discovery + matching + realtime (partial: queue, eval, SSE)

- `POST /v1/agent/discovery` queues `discovery`; `task_queue` one-pending-per-kind upsert
  verified (second POST returns the same task id).
- `PATCH /v1/agent/paused` upserts `preferences.policy.paused` (jsonb bool); paused →
  `POST /v1/agent/discovery` returns 409 `conflict`.
- `POST /v1/applications` validates http(s) url, upserts `jobs` (url match_key), opens an
  application card, queues `fetch_job`. `GET /v1/applications` lists board cards.
- Workers claim via `FOR UPDATE SKIP LOCKED` + 5-min lease; a seeded
  `evaluate:{app}` task ran `evaluate::run`: score 72 → `shortlisted`,
  `application.evaluated` explain event emitted with reasons.
- SSE `Last-Event-ID`: reconnecting with `Last-Event-ID: 1` replayed events seq 2–5
  before live streaming (verified with curl -N).
- `GET /internal/metrics` returns queue/users/events counts.
- `cargo test -p career-server`: 6 passed (requirements/evaluate units).

## M2-M6 server + client pages

- `career-server` lib + thin `main.rs` (M6 journey test needs lib access): builds clean.
- `crates/server/tests/journey.rs`: 12-step E2E (signup -> prefs -> upsert -> prepare ->
  approvals -> apply-session -> evidence -> events) passes against real Postgres.
- Dashboard server pages (Overview, Applications, Approvals, Integrations, Agent,
  History) + M2.8 Onboarding page: verified live with seeded demo data.
- M5.1 ruling (wry-in-GPUI): **fallback taken** - the apply form opens in the default
  browser via `cx.open_url`; the assisted surface is `apply_window.rs` (answers with
  Copy buttons, evidence buttons) plus the M5.6 handoff kit endpoint
  `GET /v1/applications/{id}/handoff` and `POST /v1/apply-sessions/{id}/abandon`.
- `cargo test --workspace`: **276 passed, 0 failed**.
- `crates/server/tests/journey.rs`: 3 tests green - `journey_12_steps`, `queue_lease_and_idempotency`, `cross_user_isolation_and_cascade`.
- `evidence::classify` (M5): pure unit-tested decision fn - confirmation text wins, no-click = abandoned, click+no-match after grace = `submit_clicked_no_confirmation`.

### Unverified (needs credentials / live hardware)
- Real board smoke (`greenhouse:vercel`, `ashby:linear`, `lever:spotify`): discovery ran live earlier against real boards; per-board counts were observed but the deterministic fixture-tuned count table is not asserted.
- Real Gmail OAuth + sync: `GOOGLE_CLIENT_ID/SECRET` not provided in this environment.
- wry-in-GPUI embedded webview: never built (M5.1 ruling took the browser fallback).
- Real Greenhouse dry run with submit: no live posting submitted during development.
