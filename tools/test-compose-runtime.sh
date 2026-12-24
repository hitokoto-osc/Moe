#!/usr/bin/env bash
# Linux integration test against an image built from this checkout's Dockerfile.
# Use a fresh Compose project, disposable identities and a copy of tracked configuration without operator data.
set -euo pipefail
root=$(git rev-parse --show-toplevel)
tmp=$(mktemp -d)
project="moe-ci-$(openssl rand -hex 8)"
git -C "$root" archive HEAD deploy/compose/moe deploy/compose/node deploy/grafana deploy/vmalert | tar -x -C "$tmp"
cd "$tmp/deploy/compose/moe"
compose() {
  docker compose -p "$project" --env-file .env.example -f docker-compose.yml -f test.yml --profile postgres "$@"
}
cleanup() {
  compose down --volumes --remove-orphans
  rm -rf -- "$tmp"
}
trap cleanup EXIT

# Verify no host networking or embedded nginx services exist in either Compose stack.
for stack in "$tmp/deploy/compose/moe/docker-compose.yml" "$tmp/deploy/compose/node/docker-compose.yml"; do
  if grep -Eq 'network_mode:\s*host|image:\s*nginx' "$stack"; then
    echo "Unexpected host networking or embedded nginx service in $stack" >&2
    exit 1
  fi
done

image=$(awk '/ghcr\.io\/hitokoto-osc\/moe:/ {print $2; exit}' docker-compose.yml)
if [ -z "$image" ]; then
  echo 'Could not determine moe-next image tag from docker-compose.yml' >&2
  exit 1
fi
docker build -t "$image" "$root"

# There is no real probe CA or node registry in CI. Bypass only the credential
# loader and pass ephemeral credentials in memory, never through the checkout.
sed -i '/^  probe_ca:/d' moe-next.yml
export MOE_NEXT_GATEWAY_KEY POSTGRES_PASSWORD GF_SECURITY_ADMIN_PASSWORD ALERTMANAGER_URL
MOE_NEXT_GATEWAY_KEY=$(openssl rand -hex 32)
POSTGRES_PASSWORD=$(openssl rand -hex 32)
GF_SECURITY_ADMIN_PASSWORD=$(openssl rand -hex 32)
ALERTMANAGER_URL=http://moe-next:8080/healthz
export MOE_NEXT_DATABASE=sqlite://moe.db

cat >test.yml <<'YAML'
services:
  moe-next:
    entrypoint: ["/usr/local/bin/moe-next"]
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
  for internal_svc in victoriametrics vmagent-infra vmalert; do
    bindings=$(docker inspect --format '{{len .HostConfig.PortBindings}}' "$(compose ps -q "$internal_svc")")
    if [ "$bindings" != "0" ]; then
      echo "Internal service $internal_svc must not publish host ports (got $bindings bindings)" >&2
      exit 1
    fi
  done
  if curl -fsS --max-time 1 http://127.0.0.1:8428/health >/dev/null 2>&1; then
    echo 'VictoriaMetrics unexpectedly reachable on host loopback 8428' >&2
    exit 1
  fi
  running=$(compose ps --status running --services)
  for svc in moe-next victoriametrics vmagent-infra vmalert grafana; do
    if ! printf '%s\n' "$running" | grep -qx "$svc"; then
      echo "Expected center service $svc to be running" >&2
      compose logs --tail=50 "$svc" >&2 || true
      exit 1
    fi
  done
  compose run --rm --no-deps -T moe-next --check-config
}

compose up -d --wait --wait-timeout 120 moe-next victoriametrics vmagent-infra vmalert grafana
check_routes
compose exec -T moe-next test -s /data/moe.db
echo 'SQLite and full center bridge stack (public, control, Grafana, VictoriaMetrics, vmagent-infra, vmalert) passed'

compose up -d --wait --wait-timeout 120 postgres
export MOE_NEXT_DATABASE="postgres://moe:$POSTGRES_PASSWORD@postgres:5432/moe"
compose up -d --wait --wait-timeout 120 --no-deps --force-recreate moe-next
check_routes
compose exec -T moe-next getent hosts postgres
compose exec -T postgres psql -U moe -d moe -c 'SELECT count(*) FROM node_registry'
echo 'PostgreSQL bridge DNS, migrations and routes passed'
