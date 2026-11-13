# Ningyo

A macOS menu bar app that tracks job applications: a tray icon whose state shows what the
agent is doing, and a hover popover with the pipeline and any question that needs you.
Rust, GPUI 0.2.2 and tray-icon. Early development: there is no agent yet, so the database starts empty unless seeded (see `NINGYO_SEED`).

## Build and run

```
cargo build --release -p ningyo-app
target/release/ningyo-app
```

Tests and lints: `cargo test --workspace`, `cargo clippy --workspace --all-targets`.
Only one instance runs at a time: a second launch logs a line and exits with status 1.

## Where the data lives

`~/Library/Application Support/ningyo/ningyo.sqlite3`, with `ningyo.lock` beside it (directory mode 0700, files 0600).
A file that is not a valid database (or fails `PRAGMA quick_check`) is renamed to
`ningyo.sqlite3.corrupt-<unix time>` (a `-1`, `-2`, ... suffix if that exists) and a fresh store is created.

## Dev environment variables

- `NINGYO_DB=<file>`: use this database (and put the lock next to it) instead of the real one.
  Always set it when experimenting. Set but empty is an error.
- `NINGYO_SEED=1`: fill an empty database with sample applications. Only works together with a
  non-empty `NINGYO_DB`; it is ignored (with a log line) for the real database.
- `NINGYO_ICON_STATE=idle|working|needs|good`: force the tray icon state.
- `NINGYO_AUTO_OPEN=1`: open the popover at start-up under a fixed icon position and keep it open
  (for Macs where the notch hides the icon).

## Dev scripts (`scripts/dev`)

Python helpers that drive the running app with synthetic input. Run them only against a
dev instance started with `NINGYO_DB`, and never aim them at other apps.

- `click_at.py X Y --within RX RY RW RH`: one click; refuses any point outside the given popover
  rectangle, so confirm the popover position with a screenshot first.
- `type_text.py PID TEXT [--return]`: types into the app via `CGEventPostToPid`; refuses any PID
  that is not `ningyo-app`.
- `glide.py`, `approach_icon.py`: move the pointer toward the icon (these post HID events and
  move the real pointer).

Stop a dev instance with `pkill -x ningyo-app`.

## Known limitations

- Main display only: the popover and hover zones assume the main display; a second display or
  mixed display scales are not handled yet.
- macOS can hide the menu bar icon behind the notch when the bar is crowded. Fallback: press Control+Option+P to open the popover at the right end of the menu bar. It stays for 6 seconds unless you move into it (then the normal hover rules apply); press the keys again to close it. If another app already owns that combination, the app logs a line and runs without the hotkey.
- Answers such as salary are stored unencrypted in the local SQLite file (0600 inside a 0700 directory).
- There is no Quit item yet. GPUI uses the Regular activation policy, so a Dock icon probably
  appears and is the way to quit (read from source, not verified on screen).
- `NINGYO_ICON_STATE`, `NINGYO_AUTO_OPEN` and `NINGYO_SEED` are for development.
