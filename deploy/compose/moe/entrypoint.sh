#!/bin/sh
set -eu

# Keep credentials out of the Compose model and forward offline CLI arguments.
MOE_NEXT_GATEWAY_KEY=$(cat /run/identity/gateway-key)
MOE_NEXT_PROBE_PEM=$(cat /run/identity/probe.pem)
export MOE_NEXT_GATEWAY_KEY MOE_NEXT_PROBE_PEM
if [ -f /run/identity/database-url ]; then
    MOE_NEXT_DATABASE=$(cat /run/identity/database-url)
    export MOE_NEXT_DATABASE
fi
exec /usr/local/bin/moe-next "$@"
