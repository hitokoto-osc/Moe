# Moe Next architecture

## Four surfaces on two listeners

| Listener | Surface | Ownership |
| --- | --- | --- |
| 127.0.0.1:8080 | `/healthz`, `/`, `/v1/ping` and `/v1/statistic` | No write handle. Phase A exposes health and explicit unavailable placeholders. Phase B owns v1. |
| same public listener | `/v2/statistic` | Reserved for phase C, unavailable until a verified publication exists. |
| 127.0.0.1:8081 | `/internal/registry/*` and `/internal/sd/targets` | Private verified machine identities. Future `/internal/write` and `/metrics` require independent authorization. |
| same loopback control listener | `/admin/api/v1/*` and `/admin/ui` | Private browser gateway, separate viewer and admin roles. No counter editor. |

Bind both sockets before serving. A failed listener cancels its sibling. On SIGINT or SIGTERM stop accepting, drain HTTP work with a deadline, then drain the bounded write channel and drop logging last. Run exactly one process per local SQLite file. A command receives a reply only after commit. A disconnected client can retry the same key. Discovery and admin previews read a consistent committed revision set per query. Downstream schedulers must consume this same set, including draining nodes through tail confirmation. Connectivity never mutates membership.

## Deployment

Build `cargo build --locked --release`. Copy `crates/moe-next/config.example.yml` to `config.yml` in the working directory. Overrides use double underscores, e.g. `MOE_NEXT_PUBLIC__PORT`. Use a dedicated service account, local persistent volume and private network namespace shared only with the trusted gateway. Provision `MOE_NEXT_GATEWAY_KEY` as 32 random bytes encoded in lower-case hex via a secret manager. Supply the probe client certificate chain and private key together as PEM in `MOE_NEXT_PROBE_PEM` and configure the private CA file and allowed private CIDR before approval. Without probe credentials enrollment stays pending. Never expose the raw control socket. Follow the [identity contract](service-discovery-protocol.md) before opening gateway routes. The existing Go container build remains independent.

## Subsequent contracts

Phase B polls private HTTPS `:9443/snapshot` every 6 s with bounded concurrency and archives UTC anchors immediately. Publish an immutable, node-ID ordered view of public nodes. Keep children and child_status aligned, merge all six allowed hosts from the first sample, compare semver, clear recovered failures and stamp merge completion in milliseconds. Preserve legacy CORS, the 30 minute cache, HTTP 200 code -1 on miss and code 200 with zeroes and empty lists for a completed all-down round.

Phase C verifies remote-write labels against registry identities. Read 30 days of raw counters via VictoriaMetrics export or GreptimeDB SQL. Serve summary or at most 744 points over 12 months for all, other or six known sites. UTC hours and Asia/Taipei days and months are half-open. Decimal strings carry totals. Cache normalized reads by generation for 60 s, coalesce misses and reject arbitrary expressions. Return 400 for invalid ranges, 429 for excess load and 503 until published. Only the background ledger writer may advance [settlement](storage.md).
