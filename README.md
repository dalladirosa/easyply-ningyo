# Career Island

A macOS menu bar app that tracks job applications: a tray icon whose state shows what the
agent is doing, a hover card with the pipeline and a Quick Log form (⌘N), and a tracker
window (left-click the icon) listing every application. The window's Career Memory page
(tray menu → Career Memory, or the tracker's sidebar) shows the base CV, the career story and
the verified building blocks tailored CVs use. It is UI only for now: demo mode shows sample
content, otherwise it starts empty, and story edits are not saved.
Rust, GPUI 0.2.2 and tray-icon.

In Quick Log, enter annual pay separately from its currency. Choose a currency preset or
enter a three-letter code, and choose Remote, Hybrid, or On-site independently of location.

## Build and run

```
cargo build --release -p career-island
target/release/career-island
```

Tests and lints: `cargo test --workspace`, `cargo clippy --workspace --all-targets`.
Only one instance runs at a time: a second launch logs a line and exits with status 1.

## Where the data lives

`~/Library/Application Support/career-island/career-island.sqlite3`, with `career-island.lock`
beside it (directory mode 0700, files 0600). On first launch, if the new database does not exist
and a Ningyo database does, the old database is copied over once (the old files stay untouched).
A file that is not a valid database (or fails `PRAGMA quick_check`) is renamed to
`career-island.sqlite3.corrupt-<unix time>` (a `-1`, `-2`, ... suffix if that exists) and a fresh
store is created.

## Dev environment variables

- `CAREER_ISLAND_DB=<file>`: use this database (and put the lock next to it) instead of the real
  one. Always set it when experimenting. Set but empty is an error.
- `CAREER_ISLAND_TRAY_STATE=idle|working|needs|good|error`: force the tray icon state.
- `CAREER_ISLAND_AUTO_OPEN=1`: open the hover card at start-up under a fixed icon position and
  keep it open (for Macs where the notch hides the icon).
- `CAREER_ISLAND_OPEN_TRACKER=1`: open the tracker window at start-up.
- `CAREER_ISLAND_OPEN_MEMORY=1`: open the window on Career Memory at start-up.
- `CAREER_ISLAND_OPEN_QUICK_LOG=1`: open the Quick Log form at start-up.
- `CAREER_ISLAND_DEMO=1`: load the fictional demo snapshot (see `crates/app/assets/demo/`).

## Signing in

The app has no sign-in screen. It reads the API token from `CAREER_ISLAND_TOKEN`, else the login
keychain (service `career-island`, account `api-token`), else `~/.career-island/token`; the
server URL comes from `CAREER_ISLAND_API_URL`, else the saved `server_url` setting, else
`http://127.0.0.1:8080`.

## Dev scripts (`scripts/dev`)

Python helpers that drive the running app with synthetic input. Run them only against a
dev instance started with `CAREER_ISLAND_DB`, and never aim them at other apps.

- `click_at.py X Y --within RX RY RW RH`: one click; refuses any point outside the given panel
  rectangle, so confirm the panel position with a screenshot first.
- `type_text.py PID TEXT [--return]`: types into the app via `CGEventPostToPid`; refuses any PID
  that is not `career-island`.
- `glide.py`, `approach_icon.py`: move the pointer toward the icon (these post HID events and
  move the real pointer).

Stop a dev instance with `pkill -x career-island`.

## Known limitations

- Main display only: the panel and hover zones assume the main display; a second display or
  mixed display scales are not handled yet.
- macOS can hide the menu bar icon behind the notch when the bar is crowded. Fallback: press
  Control+Option+P to open the panel at the right end of the menu bar. It stays for 6 seconds
  unless you move into it (then the normal hover rules apply); press the keys again to close it.
  If another app already owns that combination, the app logs a line and runs without the hotkey.
- Answers such as salary are stored unencrypted in the local SQLite file (0600 inside a 0700
  directory).
- `CAREER_ISLAND_TRAY_STATE`, `CAREER_ISLAND_AUTO_OPEN`, `CAREER_ISLAND_OPEN_TRACKER`,
  `CAREER_ISLAND_OPEN_MEMORY` and `CAREER_ISLAND_OPEN_QUICK_LOG` are for development.

## Deploy (fly.io)

`Dockerfile` builds `career-server`; `fly.toml` runs it behind fly's TLS with a
`/health` check. One-time setup:

```sh
fly apps create career-island
fly postgres create --name career-island-db
fly postgres attach career-island-db   # sets DATABASE_URL
fly secrets set ENCRYPTION_KEY="$(openssl rand -base64 32)" AI_API_KEY="sk-…"
fly deploy
```

Create the first user from a shell: `fly ssh console -C "career-server create-user --email you@x.com"`.
`BIND_ADDR` defaults to `0.0.0.0:8080` in the image; `AI_PROVIDER=fixture` works for a
cost-free smoke deploy (deterministic extraction/scores).
