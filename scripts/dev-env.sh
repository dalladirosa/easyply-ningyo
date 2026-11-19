#!/usr/bin/env bash
# One-shot dev environment: starts Postgres, applies migrations, prints env + token.
# Usage: ./scripts/dev-env.sh [start|stop|status|token]
set -euo pipefail
cd "$(dirname "$0")/.."

COMPOSE=(docker compose -f docker-compose.yml)
SVC=db

case "${1:-start}" in
  start)
    "${COMPOSE[@]}" up -d "$SVC"
    for i in $(seq 1 30); do
      if "${COMPOSE[@]}" exec -T "$SVC" pg_isready -U career -d career >/dev/null 2>&1; then
        break
      fi
      sleep 1
    done
    export ENCRYPTION_KEY="${ENCRYPTION_KEY:-$(openssl rand -base64 32)}"
    echo "ENCRYPTION_KEY=$ENCRYPTION_KEY"
    DATABASE_URL=postgres://career:career@localhost:5433/career \
      ENCRYPTION_KEY="$ENCRYPTION_KEY" \
      cargo run -p career-server -- migrate
    cat <<'EOF'
---
Postgres: postgres://career:career@localhost:5433/career
ENCRYPTION_KEY saved above — export it before `cargo run -p career-server -- serve`
Token: ./scripts/dev-env.sh token
EOF
    ;;
  stop)
    "${COMPOSE[@]}" down
    ;;
  status)
    "${COMPOSE[@]}" ps
    ;;
  token)
    DATABASE_URL=postgres://career:career@localhost:5433/career \
      ENCRYPTION_KEY="${ENCRYPTION_KEY:?export it}" \
      cargo run -p career-server -- create-user --email "${2:-dev@example.com}"
    ;;
  *)
    echo "usage: $0 [start|stop|status|token <email>]" >&2
    exit 2
    ;;
esac
