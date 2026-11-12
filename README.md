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
  Always set it when experimenting.
- `NINGYO_SEED=1`: fill an empty database with sample applications.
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

Stop a dev instance with `pkill -f ningyo-app`.
