#!/usr/bin/env bash
# Development helpers for the Go server against the docker-compose Postgres. The installed
# launch agent (scripts/install-local.sh) uses its own database; these use `career_dev`.
#
#   scripts/dev-env.sh start          Postgres up, dev database migrated
#   scripts/dev-env.sh serve          run the server in the foreground on :8080 (fixture AI)
#   scripts/dev-env.sh token [email]  create a dev account and print its API token
#   scripts/dev-env.sh stop|status    Postgres down / state
#
# ENCRYPTION_KEY: exported by you, or generated once into .env.dev (gitignored).
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

compose=(docker compose -p easyply -f docker-compose.yml)
export DATABASE_URL="postgres://career:career@127.0.0.1:5433/career_dev"
key_file="$root/.env.dev"

key() {
  if [[ -z "${ENCRYPTION_KEY:-}" ]]; then
    if [[ ! -s "$key_file" ]]; then
      (umask 077 && head -c32 /dev/urandom | base64 >"$key_file")
    fi
    ENCRYPTION_KEY="$(cat "$key_file")"
  fi
  export ENCRYPTION_KEY
}

server() { (cd "$root/server" && go run ./cmd/career-server "$@"); }

case "${1:-start}" in
  start)
    "${compose[@]}" up -d db
    for _ in $(seq 1 30); do
      "${compose[@]}" exec -T db pg_isready -U career -d career >/dev/null 2>&1 && break
      sleep 1
    done
    "${compose[@]}" exec -T db psql -U career -d career -tAc \
      "SELECT 1 FROM pg_database WHERE datname = 'career_dev'" | grep -q 1 ||
      "${compose[@]}" exec -T db psql -q -U career -d career -c "CREATE DATABASE career_dev"
    server migrate
    echo "Postgres: $DATABASE_URL (migrated)"
    ;;
  serve)
    key
    "$root/scripts/build-pdftext.sh"
    PDFTEXT_PATH="$root/target/pdftext" AI_PROVIDER="${AI_PROVIDER:-fixture}" server serve
    ;;
  token)
    server create-user -email "${2:-dev@example.com}"
    ;;
  stop)
    "${compose[@]}" down
    ;;
  status)
    "${compose[@]}" ps
    ;;
  *)
    echo "usage: $0 [start|serve|token [email]|stop|status]" >&2
    exit 2
    ;;
esac
