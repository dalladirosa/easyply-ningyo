# Career Island

A macOS menu bar app that tracks job applications: a tray icon whose state shows what the
agent is doing, a hover card with the pipeline and a Quick Log form (⌘N), and a tracker
window (left-click the icon) listing every application. The window's Career Memory page
(tray menu → Career Memory, or the tracker's sidebar) shows the base CV, the career story and
the verified building blocks tailored CVs use, all from the server: Update CV uploads a PDF,
.docx or text file and lists what the agent extracts from it so you can accept or reject each
item (roles with their bullets, skills, education…) before Apply adds the accepted ones,
Remove drops a wrong block for good,
and the story saves itself a moment after you stop typing. Demo mode shows sample content.
Rust, GPUI 0.2.2 and tray-icon.

Goal, plan and status of the work: [BACKLOG.md](BACKLOG.md).

In Quick Log, enter annual pay separately from its currency. Choose a currency preset or
enter a three-letter code, and choose Remote, Hybrid, or On-site independently of location.

## Build and run

```
cargo build --release -p career-island
target/release/career-island
```

Tests and lints: `cargo test --workspace`, `cargo clippy --workspace --all-targets`.
Only one instance runs at a time: a second launch logs a line and exits with status 1.

## The server

Everything runs locally. The server (`server/`, Go) holds applications, the profile and the
agent's work in Postgres (Docker), runs discovery, scoring, application drafts and Gmail checks
in the background, and serves the app over HTTP and an event stream on `127.0.0.1:8080`.

```
docker compose up -d db
scripts/install-local.sh            # build, install as a launch agent, start
scripts/install-local.sh uninstall  # stop and remove the launch agent (data kept)
```

The launch agent (`com.career-island.server`) starts at login and keeps running when the app
is quit. It uses the `careerisland` database, keeps its encryption key in the login keychain
(`career-island` / `encryption-key`) and logs to `~/Library/Logs/career-island/server.log`.

After a reboot nothing needs doing, provided Docker starts at login. The container
(`restart: unless-stopped`) comes back with Docker; the launch agent starts at login, and if
Postgres isn't up yet the server doesn't exit: it logs `waiting for Postgres` and then
`Postgres is not answering yet; retrying` (probes back off from 1 s to 30 s), runs migrations
once the database answers, and serves. `/health` returns 200 only while Postgres answers
(503 `{"ok":false}` otherwise). A wrong password or missing database is not waited out: it
exits with the error. `scripts/install-local.sh` warns, without changing anything, when Docker
(Docker Desktop's *Start Docker Desktop when you sign in*, or OrbStack's `orbctl config set
app.start_at_login true`) or the container's restart policy wouldn't bring Postgres back. To
check after a reboot:

```
launchctl print gui/$(id -u)/com.career-island.server | grep -E 'state|pid|last exit'
curl -s http://127.0.0.1:8080/health          # {"ok":true}
docker compose -p easyply ps db               # db ... Up (healthy)
tail -n 20 ~/Library/Logs/career-island/server.log
```
Connect a model provider in Agent Settings (⌘,) before importing a CV: the server has no
default model, so nothing is extracted or scored until you do. Besides API-key gateways
(Command Code, any OpenAI-compatible endpoint), it can use the plans you already pay for:
Claude Bridge runs your signed-in Claude Code (`claude -p`) and ChatGPT runs your signed-in
Codex (`codex exec`). Both run with every tool, plugin and MCP server off, in an empty
temporary folder with a scrubbed environment, so text from job postings and emails can't
make them read files or run commands; each run's event stream is checked, and a run that
offered or used a tool is discarded. The agent pauses when a Claude usage window passes 80%.
`AI_CLI_LIVE=1 go test ./internal/ai -run TestLiveLockdown -v` re-checks the lockdown
against the real CLIs (a few requests on each plan).

The agent also learns your taste. "Not for me" asks why (optional); an answer you rewrite before
approving it and an employer's rejection or interview reply are noted too. After five new
choices (or "Learn now" on Career Memory) the Primary model proposes at most three one-line
notes, which wait under "What WorkCat learned" until you approve, edit, reject or delete them.
Only approved notes are added to the scoring and answer-drafting prompts, as preferences that
the prompt tells the model are never skills or facts; they never reach tailoring, so no CV
line can come from them. Skip reasons and replies are treated as untrusted text: capped,
flattened to one line and quoted as data. Answers to identity, link, pay, sponsorship and work
authorization questions are never recorded.

### Connecting Gmail

Gmail checks need a Google Cloud OAuth client that you create once. Without it, connecting
Gmail answers "Gmail is not set up: store a Google OAuth client with `career-server
google-client set` ..." instead of opening Google. The server only ever asks for read-only
access (`openid email https://www.googleapis.com/auth/gmail.readonly`).

1. In the [Google Cloud console](https://console.cloud.google.com/) create or pick a project
   and enable the **Gmail API** (APIs & Services > Library).
2. APIs & Services > **OAuth consent screen** (Google Auth platform > Branding/Audience):
   user type **External**, any app name, your address as support and developer contact.
   Under Data access add the scopes `openid`, `email` and `.../auth/gmail.readonly`.
   Under Audience add **your own Gmail address as a test user**.
3. APIs & Services > Credentials > **Create credentials > OAuth client ID**, application type
   **Web application**. Under *Authorized redirect URIs* add exactly
   `http://localhost:8080/v1/integrations/gmail/callback` (the server's `PUBLIC_URL`
   defaults to `http://localhost:8080`; if you change it, the redirect URI changes with it).
   Copy the client ID (`...apps.googleusercontent.com`) and the client secret.
4. Store them in the login keychain and restart the server. The secret is read from stdin
   (hidden prompt), never from an argument, and is never logged or written to the launch
   agent's plist:

   ```
   ~/Library/Application\ Support/career-island/server/career-server google-client set
   launchctl kickstart -k gui/$(id -u)/com.career-island.server
   ```

   `career-server google-client status` shows whether both items are stored (it prints the
   client ID, never the secret). The items are `career-island` / `google-client-id` and
   `google-client-secret`. `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET` in the server's
   environment take precedence; the keychain is read only at start-up under
   `LOCAL_BOOTSTRAP=1` (the launch agent) and only when both variables are empty.
5. Connect Gmail from the app. Google shows "Google hasn't verified this app" for an
   unverified client: choose Advanced > continue (you are the test user).

While the consent screen's publishing status is **Testing**, Google expires the refresh
token after 7 days and Gmail disconnects until you connect again. Setting the status to
*In production* (without verification, for personal use) avoids that.

Development: `scripts/dev-env.sh start|serve|token` runs a second server against
`career_dev` with canned AI answers. Settings are environment variables (`.env.example`).
Server tests: `cd server && go test ./internal/...` (storage tests need
`TEST_DATABASE_URL=postgres://career:career@127.0.0.1:5433/career`), and the black-box API
suite, which also checks every request and response against `api/openapi.yaml`:
`scripts/contract-test.sh`. After changing the spec, regenerate the Go models with
`cd server && go generate ./internal/apigen`.

CI (`.github/workflows/ci.yml`) runs on pull requests to and pushes on `career-island`: a Linux
job with a Postgres service (gofmt, `go vet`, `go test ./internal/... ./cmd/...`, and the contract suite, which
uses `psql` through `CONTRACT_ADMIN_URL` instead of docker), and a macOS job (`cargo check
--workspace --all-targets`, `cargo test --workspace`). Tests that need the Swift PDF helper skip
on Linux. Superseded runs on the same branch are cancelled.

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
- `CAREER_ISLAND_OPEN_AGENT=1`: open the window on Agent Settings at start-up.
- `CAREER_ISLAND_OPEN_QUICK_LOG=1`: open the Quick Log form at start-up.
- `CAREER_ISLAND_DEMO=1`: load the fictional demo snapshot (see `crates/app/assets/demo/`).

## Signing in

The app has no sign-in screen. The installed server writes a token for the local account to
`~/.career-island/token` (0600) on start-up and replaces it if it stops working. The app reads
the token from `CAREER_ISLAND_TOKEN`, else the login keychain (service `career-island`, account
`api-token`), else that file; the server URL comes from `CAREER_ISLAND_API_URL`, else the saved
`server_url` setting, else `http://127.0.0.1:8080`.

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
  `CAREER_ISLAND_OPEN_MEMORY`, `CAREER_ISLAND_OPEN_AGENT` and `CAREER_ISLAND_OPEN_QUICK_LOG`
  are for development.
