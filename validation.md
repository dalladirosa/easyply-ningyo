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
