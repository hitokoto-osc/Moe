#!/usr/bin/env bash
# Linux integration test against the center Compose stack without host networking or embedded Nginx.
# Use a fresh Compose project, disposable identities and a copy of tracked configuration without operator data.
set -euo pipefail
root=$(git rev-parse --show-toplevel)
tmp=$(mktemp -d)
project="moe-ci-$(openssl rand -hex 8)"
git -C "$root" archive HEAD deploy/compose/moe deploy/grafana deploy/vmalert | tar -x -C "$tmp"
cd "$tmp/deploy/compose/moe"
compose() {
  docker compose -p "$project" --env-file .env.example -f docker-compose.yml -f test.yml --profile postgres "$@"
}
cleanup() {
  compose down --volumes --remove-orphans
  rm -rf -- "$tmp"
}
trap cleanup EXIT

# Verify no host networking or embedded nginx services exist in the stack.
if grep -Eq 'network_mode:\s*host|image:\s*nginx' docker-compose.yml; then
  echo 'Unexpected host networking or embedded nginx service in center Compose' >&2
  exit 1
fi

# There is no real probe CA or node registry in CI. Bypass only the credential
# loader and pass ephemeral credentials in memory, never through the checkout.
sed -i '/^  probe_ca:/d' moe-next.yml
export MOE_NEXT_GATEWAY_KEY POSTGRES_PASSWORD GF_SECURITY_ADMIN_PASSWORD
MOE_NEXT_GATEWAY_KEY=$(openssl rand -hex 32)
POSTGRES_PASSWORD=$(openssl rand -hex 32)
GF_SECURITY_ADMIN_PASSWORD=$(openssl rand -hex 32)
export MOE_NEXT_DATABASE=sqlite://moe.db

moe_bin_mount=""
if [ -x "$root/target/debug/moe-next" ]; then
  moe_bin_mount="    volumes:
      - $root/target/debug/moe-next:/usr/local/bin/moe-next:ro"
fi

cat >test.yml <<YAML
services:
  moe-next:
    entrypoint: ["/usr/local/bin/moe-next"]
$moe_bin_mount
    environment:
      MOE_NEXT_GATEWAY_KEY:
      MOE_NEXT_DATABASE:
  postgres:
    environment:
      POSTGRES_PASSWORD_FILE: !reset null
      POSTGRES_PASSWORD:
  grafana:
    environment:
      GF_SECURITY_ADMIN_PASSWORD__FILE: !reset null
      GF_SECURITY_ADMIN_PASSWORD:
YAML

check_routes() {
  curl --retry 15 --retry-delay 1 --retry-all-errors -fsS http://127.0.0.1:8080/healthz
  curl -fsS http://127.0.0.1:8080/status/ >/dev/null
  test "$(curl -sS -o /dev/null -w '%{http_code}' http://127.0.0.1:8081/admin/ui)" = 401
  curl --retry 30 --retry-delay 1 --retry-all-errors -fsS http://127.0.0.1:3000/api/health
  compose exec -T moe-next curl -fsS http://victoriametrics:8428/health
  ! curl -fsS --max-time 1 http://127.0.0.1:8428/health >/dev/null 2>&1
  compose run --rm --no-deps -T moe-next --check-config
}

compose up -d --wait --wait-timeout 120 moe-next grafana
check_routes
compose exec -T moe-next test -s /data/moe.db
echo 'SQLite and direct bridge routing for public, control, Grafana and VictoriaMetrics passed'

compose up -d --wait --wait-timeout 120 postgres
export MOE_NEXT_DATABASE="postgres://moe:$POSTGRES_PASSWORD@postgres:5432/moe"
compose up -d --wait --wait-timeout 120 --no-deps --force-recreate moe-next
check_routes
compose exec -T moe-next getent hosts postgres
compose exec -T postgres psql -U moe -d moe -c 'SELECT count(*) FROM node_registry'
echo 'PostgreSQL bridge DNS, migrations and routes passed'
