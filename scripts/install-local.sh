#!/usr/bin/env bash
# Installs the Go server as a per-user launch agent, so it starts at login and keeps
# running when the island app is quit (discovery, Gmail checks and reminders continue).
#
#   scripts/install-local.sh            build, install, (re)start
#   scripts/install-local.sh uninstall  stop and remove the launch agent (data is kept)
#
# Postgres runs in Docker (`docker compose up -d db`; its restart policy brings it back
# after Docker starts, and the server waits for it instead of exiting). After a reboot this
# only works if Docker itself starts at login: the install checks that and warns. The server reads its encryption key and gives the island its API
# token through the login Keychain (LOCAL_BOOTSTRAP=1), so no secrets live in files here.
# Gmail's Google OAuth client is stored there too: `career-server google-client set`.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
label="com.career-island.server"
home_dir="$HOME/Library/Application Support/career-island/server"
plist="$HOME/Library/LaunchAgents/$label.plist"
logs="$HOME/Library/Logs/career-island"
domain="gui/$(id -u)"

# bootout returns before the old instance exits; bootstrapping meanwhile fails with
# "Bootstrap failed: 5", so wait (the server drains for at most ~10 s) until it is gone.
stop() {
  launchctl bootout "$domain/$label" 2>/dev/null || return 0
  for _ in $(seq 1 75); do
    launchctl print "$domain/$label" >/dev/null 2>&1 || return 0
    sleep 0.2
  done
  echo "career-server did not stop within 15 s" >&2
  return 1
}

database="careerisland"

# Warns (never changes anything) when a reboot would leave Postgres down: the container
# needs a restart policy, and the Docker engine needs to start at login. Read-only.
warn() { echo "warning: $*" >&2; }

json_key() { # file key...: first key present in a JSON file, else nothing
  local f="$1" k v; shift
  [[ -r "$f" ]] || return 0
  for k in "$@"; do
    v="$(plutil -extract "$k" raw -o - "$f" 2>/dev/null)" && { echo "$v"; return 0; }
  done
}

check_reboot_recovery() {
  local id policy engine autostart
  id="$("${compose[@]}" ps -q db 2>/dev/null | head -n1)"
  policy="$(docker inspect --format '{{.HostConfig.RestartPolicy.Name}}' "$id" 2>/dev/null || true)"
  case "$policy" in
    always|unless-stopped) ;;
    *) warn "the Postgres container has restart policy '${policy:-none}', so it stays down after a reboot.
  Fix: docker update --restart unless-stopped $(docker inspect --format '{{.Name}}' "$id" 2>/dev/null | tr -d /)
  (docker-compose.yml already sets it; 'docker compose up -d db' recreates the container with it)" ;;
  esac

  engine="$(docker info --format '{{.OperatingSystem}}' 2>/dev/null || true)"
  case "$engine" in
    *OrbStack*)
      autostart="$(orbctl config get app.start_at_login 2>/dev/null || true)"
      [[ "$autostart" == "true" ]] || warn "OrbStack does not start at login, so Postgres stays down after a reboot.
  Fix: orbctl config set app.start_at_login true   (or OrbStack > Settings > System > Start at login)" ;;
    *"Docker Desktop"*)
      autostart="$(json_key "$HOME/Library/Group Containers/group.com.docker/settings-store.json" AutoStart autoStart)"
      [[ -n "$autostart" ]] || autostart="$(json_key "$HOME/Library/Group Containers/group.com.docker/settings.json" autoStart AutoStart)"
      case "$autostart" in
        true) ;;
        false) warn "Docker Desktop does not start at login, so Postgres stays down after a reboot.
  Fix: Docker Desktop > Settings > General > tick 'Start Docker Desktop when you sign in to your computer'" ;;
        *) warn "could not read Docker Desktop's start-at-login setting.
  Check: Docker Desktop > Settings > General > 'Start Docker Desktop when you sign in to your computer' must be ticked" ;;
      esac ;;
    *) warn "cannot tell whether your Docker engine ('${engine:-not running}') starts at login.
  Make sure it does (Docker Desktop: Settings > General > 'Start Docker Desktop when you sign in'; OrbStack: orbctl config set app.start_at_login true), or Postgres stays down after a reboot." ;;
  esac
}

if [[ "${1:-}" == "uninstall" ]]; then
  stop
  rm -f "$plist"
  echo "removed $label (binaries and data kept in $home_dir and Postgres)"
  exit 0
fi

mkdir -p "$home_dir" "$logs" "$(dirname "$plist")"
chmod 700 "$home_dir"

# Postgres in Docker, with the server's own database (the Rust server's `career` database
# is left as it was).
compose=(docker compose -p easyply -f "$root/docker-compose.yml")
"${compose[@]}" up -d db >/dev/null
for _ in $(seq 1 30); do
  "${compose[@]}" exec -T db pg_isready -U career -d career >/dev/null 2>&1 && break
  sleep 1
done
check_reboot_recovery
if ! "${compose[@]}" exec -T db psql -U career -d career -tAc \
    "SELECT 1 FROM pg_database WHERE datname = '$database'" | grep -q 1; then
  "${compose[@]}" exec -T db psql -q -U career -d career -c "CREATE DATABASE $database"
fi

echo "building the server"
(cd "$root/server" && go build -trimpath -ldflags "-X github.com/dalladirosa/easyply-ningyo/server/internal/app.Version=$(git -C "$root" rev-parse --short HEAD 2>/dev/null || echo local)" \
  -o "$home_dir/career-server.new" ./cmd/career-server)
echo "building the PDF text helper"
"$root/scripts/build-pdftext.sh"
cp "$root/target/pdftext" "$home_dir/pdftext"

stop
mv "$home_dir/career-server.new" "$home_dir/career-server"

# Values are XML-escaped by construction: paths under $HOME and fixed strings.
cat >"$plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>$label</string>
  <key>ProgramArguments</key>
  <array><string>$home_dir/career-server</string><string>serve</string></array>
  <key>EnvironmentVariables</key>
  <dict>
    <key>LOCAL_BOOTSTRAP</key><string>1</string>
    <key>BIND_ADDR</key><string>127.0.0.1:8080</string>
    <key>DATABASE_URL</key><string>postgres://career:career@127.0.0.1:5433/$database</string>
    <key>AI_PROVIDER</key><string>none</string>
    <key>PDFTEXT_PATH</key><string>$home_dir/pdftext</string>
  </dict>
  <key>RunAtLoad</key><true/>
  <!-- Restart after a crash or when Postgres wasn't up yet; not after a clean exit. -->
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ThrottleInterval</key><integer>15</integer>
  <key>ProcessType</key><string>Background</string>
  <key>StandardOutPath</key><string>$logs/server.log</string>
  <key>StandardErrorPath</key><string>$logs/server.log</string>
</dict>
</plist>
EOF

launchctl bootstrap "$domain" "$plist"
for _ in $(seq 1 50); do
  if curl -sf http://127.0.0.1:8080/health >/dev/null; then
    echo "career-server is running on 127.0.0.1:8080 (logs: $logs/server.log)"
    "$home_dir/career-server" google-client status || true
    exit 0
  fi
  sleep 0.2
done
echo "career-server did not answer yet; see $logs/server.log" >&2
exit 1
