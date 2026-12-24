# Moe Next architecture

## Four surfaces on two listeners

| Listener | Surface | Ownership |
| --- | --- | --- |
| 127.0.0.1:8080 | `/status/`, `/healthz`, `/`, `/v1/ping` and `/v1/statistic` | Public status page, health and the [public compatibility API](v1-compatibility.md). The router receives only a read-only view. |
| same public listener | `/v2/statistic` | Read-only [confirmed totals and trends](v2-api-and-ledger.md), unavailable until a verified publication exists. |
| 127.0.0.1:8081 | `/internal/registry/*` and `/internal/sd/targets` | Private verified machine identities. The `/internal/write` proxy uses a committed registry snapshot. Reserve `/metrics` for private monitoring. |
| same loopback control listener | `/admin/api/v1/*` and `/admin/ui/` | Private browser gateway, separate viewer and admin roles. No counter editor. |

Bind both sockets before serving. A failed listener cancels its sibling. On SIGINT or SIGTERM stop accepting, drain HTTP work with a deadline, then drain the bounded write channel and drop logging last. Run exactly one writer process per registry database. Both SQLite and PostgreSQL use the same [SeaORM migration history](storage.md). A command receives a reply only after commit. A disconnected client can retry the same key. Discovery and admin previews read a consistent committed revision set per query. Downstream schedulers must consume this same set, including draining nodes through tail confirmation. Connectivity never mutates membership.

## Deployment

Build [both frontends](../../README.md#build-and-run-locally), then run `cargo build --locked --release`. Copy `crates/moe-next/config.example.yml` to `config.yml` in the working directory. Overrides use double underscores, e.g. `MOE_NEXT_PUBLIC__PORT`. Use a dedicated service account, local persistent volume and private network namespace shared only with the trusted gateway. Provision `MOE_NEXT_GATEWAY_KEY` as 32 random bytes encoded in lower-case hex via a secret manager. Supply the probe client certificate chain and private key together as PEM in `MOE_NEXT_PROBE_PEM` and configure the private CA file and allowed private CIDR before approval. Without probe credentials enrollment stays pending. Never expose the raw control socket. Follow the [identity contract](service-discovery-protocol.md) before opening gateway routes.

## Embedded admin application

The independent `webui/` project uses [TanStack Start SPA mode](https://tanstack.com/start/latest/docs/framework/react/guide/spa-mode), React, strict TypeScript, Tailwind CSS and shadcn/ui. Build the route tree and static shell before checking types. The two frontend projects use Node.js 24 and independent pnpm lockfiles.

The Rust build script embeds `webui/dist/client/_shell.html` and its hashed assets under `/admin/ui/`. The slashless entry redirects there. No Node server is needed. The authenticated asset handler serves only compiled files. Script hashes in CSP are computed from the generated shell. Radix uses runtime styles for dialogs. An offline Rust-only build without the shell returns 503 on the UI route and keeps the API available.

The same-origin client validates responses with Zod. It loads session, inventory, watermark and gap views from `/admin/api/v1` every 30 seconds. Previews use the same discovery filter as the selected collector. Each dialog keeps the revision it opened with and sends its reason, CSRF header and a stable key for retries of the same request. On 412 refresh and review before resubmitting. The [protocol](service-discovery-protocol.md) defines privileges, grant provisioning and endpoint schemas.

## Embedded public status page

The `status-ui/` project consumes the [public API](../../crates/moe-next/public.openapi.json). Its `dist/index.html` and assets are embedded separately and served only on the public listener. `/status` redirects to `/status/` while `/` retains the v1 JSON response. The page can show live statistics before a confirmed v2 publication exists.

## Collection and settlement

Phase B polls private HTTPS `:9443/snapshot` every 6 s with bounded concurrency and archives UTC anchors immediately. Publish an immutable, node-ID ordered view of public nodes. Keep children and child_status aligned, merge all six allowed hosts from the first sample, compare semver, clear recovered failures and stamp merge completion in milliseconds. Preserve legacy CORS, the 30 minute cache, HTTP 200 code -1 on miss and code 200 with the [recorded nulls and zero values](v1-compatibility.md) for a completed all-down round.

Phase C verifies remote-write labels against registry identities. Read raw counters via a VictoriaMetrics export gateway. GreptimeDB SQL is reserved for a future reader. Serve summary or at most 744 points over 12 months for all, other or six known sites. UTC hours and Asia/Taipei days and months are half-open. Decimal strings carry totals. Cache normalized reads by generation for 60 s, coalesce misses and reject arbitrary expressions. Return 400 for invalid ranges, 429 for excess load and 503 until published. Only the background ledger writer may advance [settlement](storage.md).
