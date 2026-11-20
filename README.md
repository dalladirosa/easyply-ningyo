# Ningyo

A macOS menu bar app that tracks job applications: a tray icon whose state shows what the
agent is doing, and a hover popover with the pipeline and any question that needs you.
Rust, GPUI 0.2.2 and tray-icon. Early development: job discovery runs in the app and through the CLI;
CV tailoring and submission are not built yet. The database starts empty unless seeded or populated by discovery.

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
- `NINGYO_DISCOVERY_EVERY=<secs>`: positive discovery interval in seconds (default 3600).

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

## Job discovery

`ningyo-discover` checks a company watch list using public Greenhouse and Lever feeds,
applies your rules deterministically, and saves matching jobs as **Found** applications.
These rows appear in the popover when it reads the same database. It never submits applications.
The app checks hourly while awake, remembering the last finished pass across restarts.
A fresh database is checked shortly after launch; a paused Pip does no fetching.
In-app discovery waits until at least one job filter is saved; the CLI can still run with empty rules.
The Rules tab shows the last result and offers **Check now**. Saving a board wakes discovery.
The CLI remains an explicit, one-shot pass.
The aggregator/LinkedIn source comes later (no LinkedIn scraping).

Use the macOS popover's **Rules** tab to save job filters and manage the company watch list.
Separate multiple role keywords, locations, or skipped companies with semicolons. Leave both
amount and currency blank to disable each salary filter. To add a company, choose Greenhouse or Lever and
enter the board slug (for example, `airbnb` in `https://job-boards.greenhouse.io/airbnb`).
These settings apply to the app and to `ningyo-discover run` using the same database.

```
cargo build -p ningyo-discovery
export NINGYO_DB="$HOME/ningyo-discovery-dev.sqlite3" # required, or pass --db <file>
target/debug/ningyo-discover rules set --role engineer --min-salary 20800000 --currency IDR --min-salary-abroad 100000 --abroad-currency USD --prefer-remote --prefer-relocation
target/debug/ningyo-discover rules show
target/debug/ningyo-discover watch add greenhouse airbnb --name Airbnb
target/debug/ningyo-discover watch add lever leverdemo --name "Lever demo"
target/debug/ningyo-discover watch list
target/debug/ningyo-discover run
target/debug/ningyo-discover watch remove lever leverdemo
```

`rules set` replaces all rules; repeat `--role`, `--location` and `--skip` for lists.
Empty rules accept all jobs. Unknown salary (including a different currency) passes but
is not positively confirmed in the match percentage. The Indonesia minimum (`--min-salary` /
`--currency`) is monthly; the separate outside-Indonesia minimum (`--min-salary-abroad` /
`--abroad-currency`) is annual. Indonesia or a major Indonesian city in the location, or an IDR
salary, selects the Indonesia minimum. Other locations (including countryless remote) use the
outside minimum. Lever pay is normalized to annual amounts (monthly ×12, hourly ×2080,
daily ×260, weekly ×52); missing or unknown intervals assume annual. Currencies are not converted.
Only structured Lever pay is read, not salary text. Remote jobs pass a location rule only in `any` or `remote` mode.
**Show first: Remote / Relocation** (`--prefer-remote`, `--prefer-relocation`) prioritizes new
matching applications in Jobs without narrowing results. Relocation is detected from mentions
of "relocation" or "relocate" in board descriptions, not visa sponsorship alone. The Jobs chips
identify these priorities. Saving filters refreshes these priorities for recorded jobs too.
Unspecified workplace types pass a specific work-mode rule but are not positively confirmed.
Each posting is recorded once per source/external ID, including nonmatches. Saving filters
in the app or running `rules set` transactionally re-evaluates all recorded postings without
fetching, even while Pip is paused. Newly matching jobs become Found applications; no-longer
matching, untouched Found applications are removed, but their postings stay for later rematching.
Status changes (even back to Found) and acknowledgements protect an application from removal;
legacy applications are conservatively protected too. Manual/seeded applications are never touched.
Match percentages and priorities refresh without changing status or recency.
Counts show fetched postings, newly recorded postings and
newly matched applications; one company's error does not stop the others.
Use the app's documented database path explicitly only when you want real Found rows.

Linux checks: `cargo test -p ningyo-core -p ningyo-discovery` and
`cargo clippy -p ningyo-core -p ningyo-discovery --all-targets -- -D warnings`.

## Known limitations

- Main display only: the popover and hover zones assume the main display; a second display or
  mixed display scales are not handled yet.
- macOS can hide the menu bar icon behind the notch when the bar is crowded; there is no fallback yet.
- Answers such as salary are stored unencrypted in the local SQLite file (0600 inside a 0700 directory).
- There is no Quit item yet. GPUI uses the Regular activation policy, so a Dock icon probably
  appears and is the way to quit (read from source, not verified on screen).
- `NINGYO_ICON_STATE`, `NINGYO_AUTO_OPEN` and `NINGYO_SEED` are for development.
