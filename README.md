# Moe Next

**[Production deployment guide](docs/deployment.md)** · [Edge Compose](deploy/compose/node/) · [Moe Compose](deploy/compose/moe/)

Moe Next is the Rust service behind Hitokoto's public status page and
statistics APIs. It combines live node snapshots with a durable request
ledger. The live count can fall when a node goes offline. For a permanent
total, use the decimal string returned by `GET /v2/statistic` after a
backup-confirmed publication.

Development targets `main`. The original Go service is archived on
`legacy/v1`. The Rust service retains the [v1 JSON contract](docs/spec/v1-compatibility.md)
and its [recorded regression fixtures](tests/fixtures/fc4e981/).

## How it works

| Component | Responsibility |
| --- | --- |
| [Moe Next](crates/moe-next/) | Rust 2024 and Axum serve two listeners. A collector polls private HTTPS snapshots every six seconds and publishes an immutable view of public nodes. |
| [Registry and storage](docs/spec/storage.md) | SeaORM 2 supports SQLite and PostgreSQL through shared [entities](entity/) and [migrations](migration/). Run one writer per database. |
| [Metrics and ledger](docs/spec/v2-api-and-ledger.md) | vmagent sends filtered samples through the private remote write proxy to VictoriaMetrics. The ledger reconciles raw counters and preserves settled totals across raw data retention windows. |
| [Grafana and vmalert](deploy/grafana/README.md) | Provision the API and pipeline dashboards and [alert rules](deploy/vmalert/rules.yml). Infrastructure metrics use separate private scrapes. |

### Default listeners

| Address | Routes |
| --- | --- |
| `127.0.0.1:8080` | [Public status page](status-ui/) at `/status/`, `/healthz`, legacy JSON at `/`, `/v1/ping`, `/v1/statistic` and `/v2/statistic` |
| `127.0.0.1:8081` | [Admin console](webui/) at `/admin/ui/`, `/admin/api/v1/*`, machine enrollment, discovery and `/internal/write` |

Keep the control listener private behind the [identity gateway](docs/spec/service-discovery-protocol.md).
The [public OpenAPI document](crates/moe-next/public.openapi.json) and
[admin OpenAPI document](crates/moe-next/admin.openapi.json) drive separate
TypeScript clients.

## Build and run locally

Use rustup with the [pinned toolchain](rust-toolchain.toml), Node.js 24,
pnpm 10.34.10 and Python 3.13 to match CI. Run the commands from the
repository root. Build both frontends first so Cargo can embed their HTML
and hashed assets. A Rust-only build returns HTTP 503 for a missing UI
while its API remains available.

```sh
pnpm --dir webui install --frozen-lockfile
pnpm --dir webui run codegen
pnpm --dir webui run build
pnpm --dir webui run typecheck

pnpm --dir status-ui install --frozen-lockfile
pnpm --dir status-ui run codegen
pnpm --dir status-ui run build
pnpm --dir status-ui run typecheck

cargo build --workspace --bins --examples --locked
```

For a local instance, copy [the example](crates/moe-next/config.example.yml)
to `config.yml` in the working directory. It defaults to SQLite in `moe.db`.
Supply `MOE_NEXT_GATEWAY_KEY` through your secret manager as 32 random bytes
encoded in lowercase hexadecimal. Validate the configuration before starting the service.

```sh
cargo run --locked -p moe-next -- --check-config
cargo run --locked -p moe-next
```

Open [the status page](http://127.0.0.1:8080/status/) or check
[service liveness](http://127.0.0.1:8080/healthz). A fresh database has no
published statistics. See [deployment and enrollment](docs/spec/architecture.md)
before adding nodes and [settlement and recovery](docs/spec/v2-api-and-ledger.md)
before publishing totals.

## Verification

After building, use a Python virtual environment for the observability
dependencies. The process tests use temporary databases and require an
available loopback port 9443. Run them serially.

```sh
git diff --exit-code -- webui/src/generated/admin status-ui/src/generated/public
pnpm --dir webui run format:check
pnpm --dir status-ui run format:check
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python -m pip install --only-binary=:all: -r tools/requirements-observability.txt
python tools/test-observability.py
python tools/test-compose.py
python tools/test-schema.py
python -m unittest discover -s tests -v
```

[CI](.github/workflows/rust.yml) runs on Ubuntu and Windows. Ubuntu also
runs `python tools/test-postgres.py` against a disposable PostgreSQL cluster.
See the [development guide](docs/development/rust.md) for prerequisites and
the [specifications](docs/spec/) for protocol details.

## Acknowledgements and license

Thanks to the 萌创 team, the Hitokoto project and JetBrains for supporting
development.

[<img src=".github/jetbrains-variant-3.png" alt="JetBrains" width="200">](https://www.jetbrains.com/?from=hitokoto-osc)

Moe is distributed under the [GNU General Public License v3.0](LICENSE).
The project does not issue separate commercial licenses.
