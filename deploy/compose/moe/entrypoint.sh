#!/bin/sh
set -eu

# Explicit environment settings (including legacy ones) take priority over mounts.
if [ -z "${MOE_GATEWAY_KEY:-}${MOE_NEXT_GATEWAY_KEY:-}" ] && [ -f /run/identity/gateway-key ]; then
    MOE_GATEWAY_KEY=$(cat /run/identity/gateway-key)
    export MOE_GATEWAY_KEY
fi
if [ -z "${MOE_INGEST__ORIGIN_KEY:-}" ] && [ -f /run/identity/origin-key ]; then
    MOE_INGEST__ORIGIN_KEY=$(cat /run/identity/origin-key)
    export MOE_INGEST__ORIGIN_KEY
fi
if [ -z "${MOE_PROBE_PEM:-}${MOE_NEXT_PROBE_PEM:-}" ] && [ -f /run/identity/probe.pem ]; then
    MOE_PROBE_PEM=$(cat /run/identity/probe.pem)
    export MOE_PROBE_PEM
fi
if [ -z "${MOE_DATABASE:-}${MOE_NEXT_DATABASE:-}" ] && [ -f /run/identity/database-url ]; then
    MOE_DATABASE=$(cat /run/identity/database-url)
    export MOE_DATABASE
fi
if [ -z "${MOE_SECURITY__ALLOWED_CIDR:-}${MOE_NEXT_SECURITY__ALLOWED_CIDR:-}" ] && [ -n "${NODE_CIDR:-}" ]; then
    MOE_SECURITY__ALLOWED_CIDR=$NODE_CIDR
    export MOE_SECURITY__ALLOWED_CIDR
fi
exec /usr/local/bin/moe "$@"
