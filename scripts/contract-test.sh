#!/usr/bin/env bash
# Runs the black-box contract suite (server/tests/contract) against the Go server on a
# throwaway database with the canned `fixture` AI provider, then drops the database.
#
#   scripts/contract-test.sh                      # whole suite
#   scripts/contract-test.sh -v -run TestQuickLog  # args go to `go test`
#
# CONTRACT_PORT picks the port (default 18181), so several runs can share the machine.
# Locally it needs the docker-compose Postgres on 127.0.0.1:5433 (`docker compose up -d db`).
# In CI (or anywhere else) set CONTRACT_ADMIN_URL to a Postgres URL ending in an existing
# database, e.g. postgres://career:career@127.0.0.1:5432/career; the script then uses `psql`
# instead of docker to create and drop its throwaway database.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
port="${CONTRACT_PORT:-18181}"
db="career_contract_$$"
admin="${CONTRACT_ADMIN_URL:-postgres://career:career@127.0.0.1:5433/career}"
url="${admin%/*}/$db"
log="$(mktemp "${TMPDIR:-/tmp}/contract-server.XXXXXX")"
pid=""

# -p easyply: the compose project is named after the repo folder, which copies don't share.
psql_admin() {
  if [[ -n "${CONTRACT_ADMIN_URL:-}" ]]; then
    psql -q -v ON_ERROR_STOP=1 "$admin" -c "$1"
  else
    docker compose -p easyply -f "$root/docker-compose.yml" exec -T db psql -q -U career -d career -c "$1"
  fi
}

cleanup() {
  [[ -n "$pid" ]] && kill "$pid" 2>/dev/null && wait "$pid" 2>/dev/null || true
  psql_admin "DROP DATABASE IF EXISTS $db WITH (FORCE)" >/dev/null || true
  rm -f "$log"
}
trap cleanup EXIT

psql_admin "CREATE DATABASE $db" >/dev/null

export DATABASE_URL="$url" BIND_ADDR="127.0.0.1:$port" AI_PROVIDER=fixture
export ENCRYPTION_KEY="$(head -c32 /dev/urandom | base64)"

bin="$root/target/career-server-contract-$port"
(cd "$root/server" && go build -o "$bin" ./cmd/career-server)
server=("$bin")

"${server[@]}" migrate >"$log" 2>&1
"${server[@]}" serve >>"$log" 2>&1 &
pid=$!
for _ in $(seq 1 100); do
  curl -sf "http://127.0.0.1:$port/health" >/dev/null && break
  kill -0 "$pid" 2>/dev/null || { cat "$log"; echo "server exited during start-up" >&2; exit 1; }
  sleep 0.2
done

echo "contract: Go server on :$port, database $db"
status=0
(cd "$root/server" && CONTRACT_BASE_URL="http://127.0.0.1:$port" CONTRACT_DATABASE_URL="$url" \
  go test ./tests/contract -count=1 "$@") || status=$?
if [[ $status -ne 0 ]]; then
  echo "--- server log (last 60 lines) ---"
  tail -60 "$log"
fi
exit $status
