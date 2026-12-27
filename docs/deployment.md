# Deploy Moe and Hitokoto API

For edge push, use **Moe v2.3.1 or later** with **Hitokoto API v3.2.0 or later**.
The Compose files pin the center to `ghcr.io/hitokoto-osc/moe:2.3.1` and each
node to `docker.io/hitokoto/api:3.2.0-telemetry`. For production, use the
Compose files bundled with the deployed version.

Use the [center stack](../deploy/compose/moe/) on a dedicated Linux host
and one [node stack](../deploy/compose/node/) per independent API instance.
Use Docker Engine 28 or later and a current Docker Compose v2 or newer. Run
commands from the indicated directory. Keep the repository layout intact
so the relative Grafana and alert mounts resolve.

```text
Public HTTPS ── ingress ── Moe 127.0.0.1:8080 ── status page and read-only APIs
Operators ── browser gateway ── 127.0.0.1:8081 ── admin UI and API
Edge node (recommended edge_push, 2 containers):
   hitokoto-api :8000 ← application ingress
      ├─ native push (Bearer moe.token) ──┐
      └─ :9108/metrics → vmagent ─────────┴─ CDN / LAN / EasyTier :18082
                                               └─ Moe 127.0.0.1:8082 (/ingest/v1/snapshot, /ingest/v1/write) → VM :8428
      OTLP/HTTP → :4318 → optional collector → trace backend
Optional legacy central_scrape:
   Moe collector → private mTLS :9443 → node :9108/snapshot
Moe → SQLite or PostgreSQL → off-site restore → independent publication receipt
Moe / Grafana / vmalert → victoriametrics:8428 (private center bridge)
```

## 1. Establish the boundaries

Each project has its own [Compose bridge](https://docs.docker.com/compose/how-tos/networking/)
with **no `network_mode: host`** and **no Nginx containers inside Compose**.
External Nginx instances (and optionally a CDN in front of `:8082`) handle
public HTTPS ingress, authenticated browser gateways, origin-key protection,
and route allowlists.

On an edge node, `hitokoto-api` owns the `edge` bridge namespace and publishes
only `127.0.0.1:${API_PORT:-8000}:8000`; `vmagent`, optional `easytier`
(`--port-forward`), and optional `otel-collector` share its loopback via
`network_mode: "service:hitokoto-api"`.
At the center, `moe`, `victoriametrics`, `vmagent-infra`, `vmalert`,
`grafana` and optional `postgres` run directly on the isolated `center` bridge.
Only the four ports needed by external ingress are published to host IPv4
loopback; `victoriametrics:8428`, `vmagent-infra:8429`, `vmalert:8880` and
`postgres:5432` have no host port mappings.

Inside the center container, `moe` binds `0.0.0.0:8080`, `0.0.0.0:8081`
(explicitly opted in via `internal.allow_non_loopback: true`, which still
rejects public IP literals), and `0.0.0.0:8082` (`ingest.listen` for edge-push
Bearer ingestion) so Docker's loopback port publishing reaches the container,
and connects to VictoriaMetrics directly at `victoriametrics:8428`.
Use `allow_non_loopback: true` with wildcard listeners **only** inside an
isolated, controlled container bridge whose host bindings remain strictly
loopback (`127.0.0.1:...`), and point `tsdb.host` only at loopback, private IPs
or trusted internal DNS names (such as Docker Compose bridge DNS). Adjust host
ports in `.env` and update the corresponding external Nginx upstreams and check
commands.

| Host endpoint | Bridge destination | Container listener |
| --- | --- | --- |
| Center `127.0.0.1:8080` | `moe:8080` | Moe public `0.0.0.0:8080` |
| Center `127.0.0.1:8081` | `moe:8081` | Moe control `0.0.0.0:8081` |
| Center `127.0.0.1:8082` | `moe:8082` | Moe edge-push ingest `0.0.0.0:8082` |
| Center `127.0.0.1:3000` | `grafana:3000` | Grafana `0.0.0.0:3000` |
| Node `127.0.0.1:8000` | `hitokoto-api:8000` | Business listener `0.0.0.0:8000` |

Only attach trusted services to either bridge. Other bridge peers can
reach its listeners directly, and local host processes can reach published
ports. Keep Docker direct routing off and firewall private interfaces.
Use separate external Nginx virtual hosts for public HTTPS, authenticated
browser access, Grafana and the private machine gateway. Provision Alertmanager,
Sentry, OTLP and backup storage separately. The unauthenticated management port
9108, collector 4318, VM 8428, agents 8429, vmalert 8880 and PostgreSQL 5432
have no host mappings.

When upgrading from earlier host-network or embedded-Nginx templates, preserve
project names, data volumes and existing credentials. Stop the old project with
`docker compose down` using its original files before changing networks, then
recreate the stack with the updated files. Never remove the data volumes during
a networking change.

Verify the release on a trusted
machine before use. The GitHub release includes native Linux x64, Linux
ARM64 and Windows x64 binaries, a configuration example, schema and checksums.
The Linux binaries come from the Debian trixie runtime. Run
`sha256sum --check SHA256SUMS` in a directory with all assets, then make
the selected Linux binary executable. For Compose, pull versioned images
after publication and record their digests for rollback. Log in to GHCR
with read-only package access if the package is private.

### Upgrading existing installations

The binary and Compose service are now `moe`. Existing 1Panel deployments
can keep `/usr/local/bin/moe-next` as their entrypoint. It is a symlink in
the new image. When adopting the new template, move your center configuration
from `moe-next.yml` to `moe.yml` and update local service overrides.
Stop the old service first so only one writer uses the data volume. The old
service name remains a network alias. New daily logs use `moe.log`.

Each `MOE_*` override takes precedence over the matching `MOE_NEXT_*`
variable. Missing or empty values after trimming and removing outer quotes
fall back to the old name. An invalid nonempty value fails validation.
Diagnostics always use the new name. This includes credentials, ordinary
overrides and the migration CLI's database URL. The template also accepts
the previous `ADMIN_ORIGIN` and `NODE_CIDR` inputs.

Daily and monthly statistics use `Asia/Shanghai`. Hour boundaries remain
in UTC. Grafana links keep their dashboard UIDs in the new **Moe** folder.

### Collection modes, identity and secrets

Moe supports two mutually exclusive node collection modes:

- **`edge_push` (recommended default)**: Each edge node pushes both
  snapshots (`POST /ingest/v1/snapshot`) and Prometheus Remote Write metrics
  (`POST /ingest/v1/write`) directly to Moe's `:8082` ingest listener using a
  per-node Bearer token (`moe.token`, issued once in `/admin/ui/`). Edge nodes
  require **no node mTLS certificates, no external node Nginx for `/snapshot`,
  and no host heartbeat timer**. Reachability to `:8082` can be provided over a
  single-domain HTTPS CDN (EdgeOne / Cloudflare with `X-Moe-Origin-Key`), a
  private LAN/VPC, or zero-TUN EasyTier `--port-forward`.
- **`central_scrape` (optional private-network pull mode)**: Moe actively
  probes `https://<private-ip>:9443/snapshot` over mTLS and receives metrics
  through the mTLS machine gateway on `:8081`. Pure `edge_push` centers do
  **not** need `MOE_PROBE_PEM`, `MOE_PROBE_CA_PEM`, `security.probe_ca`, or
  `MOE_SECURITY__ALLOWED_CIDR`.

1. **Browser admin gateway (`:8081`)**: Enforce authentication, session expiry
   and viewer/admin roles per the
   [identity contract](spec/service-discovery-protocol.md). Preserve `Origin`
   and bind a unique session ID to each login. Strip **all** inbound `X-Moe-*`
   fields before setting trusted headers, including the shared gateway key.
   Forward only the authorized route set to loopback `8081`. Disable request
   body and credential logging.
2. **Edge-push ingest listener (`:8082`)**: Accepts only `POST /ingest/v1/snapshot`
   and `POST /ingest/v1/write` authenticated with each node's per-node Bearer
   token (`Authorization: Bearer <token>`). When fronted by a public CDN, set
   `MOE_INGEST__ORIGIN_KEY` (32–256 visible ASCII chars, or mount
   `private/moe/origin-key`) and configure the CDN to inject the matching
   `X-Moe-Origin-Key` header on every origin request.
3. **Only when using `central_scrape`**:
   - Assign each node a unique registry ID, persisted data volume and
     independently reviewed source history. Issue its leaf with URI SAN
     `spiffe://moe/node/<node_id>`, its literal private IPv4 SAN, and both
     clientAuth and serverAuth EKUs. The certificate fingerprint is the SHA-256
     digest of the DER leaf, in lowercase hex.
   - Issue a separate Moe client certificate for snapshot probes (`MOE_PROBE_PEM`
     / `private/moe/probe.pem`) and give Moe the node issuing CA
     (`MOE_PROBE_CA_PEM` / `security.probe_ca`). On the mTLS machine listener,
     verify the client certificate, URI SAN and revocation, derive role/subject/
     fingerprint from the verified peer, and preserve the remote write body,
     encoding, content type, protocol version and response status.
4. Manage secrets outside Git. Restrict files to the relevant container UID,
   allow traversal of their parent directories and install only the required
   files under each mount. Never paste rendered Compose output into tickets.
   The checked-in examples contain no usable credentials.

### Startup checks and single-line PEM values

For `MOE_PROBE_CA_PEM`, `MOE_PROBE_PEM` and `MOE_ISSUER_CA_PEM`, inject the
original multiline PEM whenever possible. For single-line inputs, replace
each line break with literal `\n` or `\r\n`, or use standard Base64 of
the entire original PEM bundle including its line breaks, without wrapping.
All forms undergo the same certificate and key checks. Keep encoded values
in the secret manager too.

Moe trims surrounding whitespace from each `MOE_*` environment value
and removes one matching pair of outer single or double quotes. This covers
quotes preserved by some panels and `env_file` readers. Unmatched outer
quotes fail validation. YAML file values follow the usual YAML rules.

For deployments without certificate mounts, set `MOE_PROBE_CA_PEM`
to the trusted snapshot CA certificates only. A nonempty value takes
precedence over `security.probe_ca`, even if the file is missing. Invalid
inline certificates fail validation. An unset or empty value keeps the file
setting. Supply the client chain and private key separately in
`MOE_PROBE_PEM`.

The example Compose entrypoint uses mounted credentials when the
corresponding environment values are absent. For an environment-only
setup in 1Panel, inject `MOE_GATEWAY_KEY`,
`MOE_PROBE_PEM` and `MOE_PROBE_CA_PEM` into the container.
Pass `MOE_DATABASE` too if you previously used the database URL file.
Keep the configuration mount. Restrict access to container inspection
and rendered Compose output because both can expose credentials.

Run `moe --check-config` with the same environment and mounts as the
service. This validates supplied credentials and also accepts templates
that omit them. At startup, `MOE_GATEWAY_KEY` is required and must
contain 64 lowercase hexadecimal characters. Configure the probe CA
and client identity together. On failure, check stderr for the field
or override name and expected format. Invalid YAML and unknown keys get a
generic diagnostic to avoid exposing input.

### Service logs and writable directories

The center Compose example sends Moe tracing events to stdout only.
Use `docker compose logs -f moe` or the container log viewer in
1Panel. Startup diagnostics still go to stderr. For existing configurations
without a `logging` section, Moe keeps daily files and also enables stdout.

| Setting | Environment override | Default and accepted values |
| --- | --- | --- |
| `logging.level` | `MOE_LOGGING__LEVEL` | `info`. Choose `trace`, `debug`, `info`, `warn` or `error` |
| `logging.format` | `MOE_LOGGING__FORMAT` | `text` or `json`, default `text` |
| `logging.stdout` | `MOE_LOGGING__STDOUT` | `true` or `false`, default `true` |
| `logging.file.enabled` | `MOE_LOGGING__FILE__ENABLED` | `true` by default, `false` in Compose |
| `logging.file.dir` | `MOE_LOGGING__FILE__DIR` | `log` relative to the working directory, or an absolute path |
| `logging.file.max_files` | `MOE_LOGGING__FILE__MAX_FILES` | `7` daily files including the current one, range 1–65535 |

Both outputs share the level and format. To enable persistent logs in the
center stack, set `logging.file.enabled` to `true` in `moe.yml`.
The default directory is then `/data/log` on the data volume. Moe creates
missing directories for enabled file logs and for writable SQLite files
before opening them. The container user needs permission to create and
write those directories. `--check-config` does not create them.

### Optional node signing with a dedicated intermediate CA

The Moe image includes the [issuance API](spec/service-discovery-protocol.md#issue-a-node-certificate-once)
and the one-time issuance modal in `/admin/ui/`. Leave `MOE_ISSUER_CA_PEM`
unset for manual operation. This signing key is independent of the probe
client identity and the gateway key. Those credentials are still required.

1. Keep the root CA offline. In your protected issuance environment, generate
   a dedicated P-256 key and a CSR with a unique subject for this intermediate.
   Arrange for your secret manager to supply the unencrypted PKCS#8 key only
   to the Moe process at runtime. Transfer only the CSR to the offline signer.
2. Review the CSR and sign it with the offline root. Restrict the intermediate
   to signing end entities. For example, use the following public extension
   file `issuer.ext` and an OpenSSL provider configured for your root key.
   Choose a lifetime within the root's validity and enforce your serial policy.

   ```ini
   [node_issuer]
   basicConstraints = critical,CA:TRUE,pathlen:0
   keyUsage = critical,keyCertSign,cRLSign
   subjectKeyIdentifier = hash
   authorityKeyIdentifier = keyid:always
   ```

   ```sh
   openssl req -in issuer.csr -noout -verify -subject
   openssl x509 -req -in issuer.csr -CA root.crt -CAkey "$ROOT_KEY_URI" \
     -days 1095 -sha256 -extfile issuer.ext -extensions node_issuer -out issuer.crt
   openssl verify -CAfile root.crt issuer.crt
   ```

3. Verify the trust chain out of band. Configure the machine gateway and
   Moe's snapshot verifier to trust the node PKI. Keep the probe client CA
   separate. Never give Moe the root private key. Assemble a multiline PEM
   secret containing the signing intermediate first, optional parent
   certificates in order and exactly one matching PKCS#8 private key.
   Prefer omitting the public root from the served chain.
4. Have the deployment secret manager inject the bundle as
   `MOE_ISSUER_CA_PEM`. For Compose, a private override can pass through
   a variable that the deployment runner already holds in its environment.

   ```yaml
   services:
     moe:
       environment:
         MOE_ISSUER_CA_PEM:
   ```

   Restrict access to the process environment and Docker daemon. Container
   inspection and rendered Compose output can expose environment values.
   Keep the bundle out of YAML values, shell history, Git, tickets and logs.
   Use the same override when checking configuration and starting the service.
   Startup and `--check-config` reject an invalid CA, expired chain, incorrect
   parent link, self-issued signer or mismatched key. An absent variable
   disables issuance. Confirm `ca_issuer_enabled` through the authenticated
   session endpoint after restart.
5. For a new node register the pending identity first. If it has no existing
   certificate, reserve a unique unused fingerprint using the SHA-256 digest
   of a fresh random nonce. Keep the node pending until issuance and installation
   are complete. Sign against the current revision with a recorded reason.
   Keep the requested lifetime within the remaining CA validity.
6. Transfer the one-time result over a protected channel. Install the leaf
   followed by its intermediate chain as `node.crt` and protect `node.key`
   for the agent and snapshot TLS terminator. Disable response logging,
   disk buffering and caching for the issuance route at every proxy.
   Reload both peers, compare the leaf fingerprint and test the snapshot
   before approval. Existing inbound credentials overlap for five minutes.
   The snapshot pin changes on commit. If delivery fails, refresh the
   revision and issue a new key. The previous key cannot be retrieved.

To disable signing, remove the injected variable and recreate Moe. Handle
compromise by revoking the issuer at the trust boundary and replacing
affected credentials. Disabling the endpoint alone leaves existing
certificates valid.

## 2. Start the center

From `deploy/compose/moe`, copy `.env.example` to `.env`. Set
`MOE_SECURITY__ORIGIN` to the exact HTTPS browser origin without a path or trailing
slash, and configure `ALERTMANAGER_URL` for a private Alertmanager reachable
from the bridge (a loopback URL there would point to the center container
namespace). For a pure `edge_push` deployment, leave `MOE_PROBE_PEM`,
`MOE_PROBE_CA_PEM` and `MOE_SECURITY__ALLOWED_CIDR` unset; set
`MOE_INGEST__ORIGIN_KEY` when exposing `:8082` behind a public CDN. Only
configure `MOE_SECURITY__ALLOWED_CIDR` (or additional CIDRs in
[moe.yml](../deploy/compose/moe/moe.yml)) and probe certificates when also
managing `central_scrape` nodes.
The example retains 90 days of raw samples. Size the disk for your traffic
and monitor free space before extending retention.

| File under the center directory | Provisioning |
| --- | --- |
| `private/moe/gateway-key` | 32 random bytes as 64 lowercase hex characters, shared only with trusted gateways (or `MOE_GATEWAY_KEY`) |
| `private/moe/origin-key` | Optional. 32–256 visible ASCII chars matching CDN `X-Moe-Origin-Key` (or `MOE_INGEST__ORIGIN_KEY`) |
| `private/moe/probe.pem` | Optional (`central_scrape` only). Moe client PEM chain and private key in one file |
| `private/moe/snapshot-ca.pem` | Optional (`central_scrape` only; uncomment `security.probe_ca` in `moe.yml` or set `MOE_PROBE_CA_PEM`) |
| `private/grafana/admin-password` | Unique initial Grafana password from the secret manager |
| `publication/confirmed.json` | Initially absent. Only the independent backup authority writes this file. |

Moe runs as UID/GID 10001. Grant Grafana's container user read access to
its own password file. Keep `publication/` read-only to the application and
mount the directory so atomic file replacements are visible. The entrypoint
reads credentials at startup. Recreate the affected containers after rotation.

### Choose storage before the first start

SQLite is the default. `moe.db` and its WAL live in the named volume at
`/data`. Keep one writer. For PostgreSQL instead, set
`COMPOSE_PROFILES=postgres` in the center's `.env`, provide
`private/postgres/password` for the initial PostgreSQL role and start it first.

```sh
docker compose --profile postgres up -d --wait postgres
```

Provision a dedicated application login with ownership of the application
schema and migration privileges on the `moe` database. Put its connection URI
in `private/moe/database-url` on one line, using DNS name `postgres`,
port 5432 and percent-encoded credentials. Compose DNS resolves `postgres`
directly on the `center` bridge. Host loopback and the container's own
loopback cannot reach this database. Keep that file absent for SQLite.
The profile starts the database. The URI selects it for Moe. Verify both
before proceeding. Changing the URI does not migrate existing data.
Use an isolated, tested database migration plan for a later switch.

For an existing PostgreSQL database, back it up before upgrading. Start a
single Moe writer against the primary with a role that owns the existing
tables. The ingest migration relaxes three endpoint columns in place. It
preserves their indexes and dependent views. Older `edge_push` history still
requires an explicit migration plan. Never delete migration records or
registry history to force an upgrade.

On startup failure, check the stage and SQLSTATE in Moe's diagnostic.
`connect` and `connect_reader` identify connection setup, while `migrate`
covers the schema and migration history. For `42501`, verify schema access
and table ownership. For `42P05` or `26000`, check whether a transaction
pooler supports protocol-level prepared statements. Try the direct primary
endpoint or set the SQLx URI parameter `statement-cache-capacity=0`
(append `&statement-cache-capacity=0` to an existing query string). Keep
the existing TLS settings. A port number alone does not identify a pooler.

### Launch and check

```sh
docker compose config --quiet
docker compose pull
docker compose run --rm --no-deps -T moe --check-config
docker compose up -d
docker compose ps
curl -fsS http://127.0.0.1:8080/healthz
curl -fsS http://127.0.0.1:8080/status/ >/dev/null
test "$(curl -sS -o /dev/null -w '%{http_code}' -X POST http://127.0.0.1:8082/ingest/v1/snapshot)" = 401
docker compose exec -T moe curl -fsS http://victoriametrics:8428/health
```

The first service startup applies the shared migrations. Confirm a request
to the raw admin API without the gateway is rejected (`401`) and an
unauthenticated `POST /ingest/v1/snapshot` on `127.0.0.1:8082` returns `401`.
Visit `https://<admin-origin>/admin/ui/` through the browser gateway. Use a
viewer account for inspection and a separate administrator for mutations.
A new center can serve health and the status shell while v1 reports code
`-1` and v2 returns 503 pending independent publication.

### Expose `:8082` ingest over CDN, LAN, or EasyTier

Choose one transport for edge nodes to reach center `:8082`:

1. **Single-domain HTTPS CDN (EdgeOne / Cloudflare, recommended for public edge nodes)**:
   - Provision a dedicated domain (e.g., `ingest.example.org`) on EdgeOne or
     Cloudflare pointing to an external TLS reverse proxy on the center host
     that forwards only `/ingest/v1/snapshot` and `/ingest/v1/write` to
     `http://127.0.0.1:8082`.
   - Generate a random 32–256 character secret (`openssl rand -hex 32`) and set
     it in center `MOE_INGEST__ORIGIN_KEY` (or `private/moe/origin-key`).
   - Configure the CDN origin rule to **inject `X-Moe-Origin-Key: <secret>`**
     on every request to your origin (and restrict origin firewall rules to CDN
     edge IPs where available). Direct requests missing the matching header are
     rejected by Moe before token verification.
   - Configure mandatory CDN rules for `/ingest/v1/*`:
     - **Cache Bypass / No Cache** (never cache `POST` responses or retry payloads).
     - **Forward `Authorization` header verbatim** (carries the per-node Bearer token).
     - **Preserve `Content-Encoding: snappy` and `Content-Type` verbatim** — do
       not decompress, re-compress, or rewrite request bodies.
     - **Bypass WAF body inspection / Managed Rules** on `/ingest/v1/write` so
       binary Snappy Prometheus Remote Write payloads are never false-positived.
   - Example external Nginx origin block for `ingest.example.org`:

   ```nginx
   server {
       listen 443 ssl;
       http2 on;
       server_name ingest.example.org;

       # Keep TLS certs and CDN IP allowlists outside Compose.
       client_max_body_size 4m;

       location ~ ^/ingest/v1/(?:snapshot|write)$ {
           limit_except POST { deny all; }
           proxy_http_version 1.1;
           proxy_request_buffering off;
           proxy_set_header Host $host;
           proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
           proxy_pass http://127.0.0.1:8082;
       }
       location / { return 404; }
   }
   ```

2. **Private LAN / VPC push**:
   - Leave `MOE_INGEST__ORIGIN_KEY` unset (or set it if forwarding through an
     internal proxy). Bind an internal reverse proxy (or private interface
     forwarder) to center `:8082` reachable only on your private subnet, and
     set `MOE_PUSH_URL=http://<center-private-ip>:8082` (or HTTPS) on each node.
3. **Zero-TUN EasyTier `--port-forward` push** (for cross-cloud nodes without
   CDN or shared VPC): see the EasyTier section below.

## 3. Prepare an edge node

The default edge stack runs **only two containers** (`hitokoto-api` + `vmagent`,
plus optional `otel-collector` with `--profile tracing`) with zero node mTLS
certificates, zero external node Nginx for `/snapshot`, and zero host heartbeat
scripts.

Native snapshot push requires Hitokoto API v3.2.0 or later. Both standard and
`-telemetry` images report errors to the built-in Sentry project by default.
The node templates use the `-telemetry` image for optional OTLP tracing,
which stays off until explicitly enabled.

### Register the node and issue a push token

1. In the admin console (`https://<admin-origin>/admin/ui/`), click **New Node**
   and keep the default **`edge_push`** mode. Enter the node ID, server ID,
   unique source ID, region, visibility, weight and change reason. You do
   **not** need `snapshot_addr`, `instance_id` or `auth_fp`.
2. On the newly created `Pending` node, click **Issue Push Token**
   (`POST /admin/api/v1/nodes/{id}/issue-token`). Copy or download the one-time
   token immediately — Moe stores only its SHA-256 hash and never displays the
   plaintext again.
   - For a **`Pending`** node, re-issuing a token immediately invalidates the
     previous candidate token and clears any earlier preflight report.
   - For an **`Active`** or **`Draining`** node, rotating a token keeps the
     previous token valid for a **300-second dual-token overlap window** so you
     can atomically replace `private/moe.token` on the edge node without
     dropping pushes (`hitokoto-api` and `vmagent` re-read the token file
     dynamically).
3. From `deploy/compose/node`, copy `.env.example` to `.env`. **Before the first
   start**, set `HITOKOTO_SENTRY__ENABLED=false` or `HITOKOTO_SENTRY__DSN=""`
   if you want to disable error reporting. Set `HITOKOTO_SERVER_ID` (must match
   the registered server ID) and `MOE_PUSH_URL` (e.g.
   `https://ingest.example.org` for CDN push or `http://10.24.0.5:8082` for LAN
   push). Keep the plaintext token out of `.env`.
4. Provision `./private/moe.token` with ownership **`10001:10001`** (`private/`
   mode `0750`, `private/moe.token` mode `0600`): `hitokoto-api` runs as
   non-root **`USER 10001:10001`** and `vmagent` runs as `0:0` by default, so
   owning the directory and token file as `10001:10001` ensures **both**
   containers can traverse `./private` and read `/run/identity/moe.token` while
   blocking unrelated host users (never leave `./private` as `root:root 0700`
   or `hitokoto-api` will fail with `EACCES`). Use atomic replacement with the
   same ownership during rotation:

```sh
# Initial installation (run as root or with sudo)
install -d -o 10001 -g 10001 -m 0750 private
printf '%s\n' '<one-time-token-from-admin-ui>' | \
  install -o 10001 -g 10001 -m 0600 /dev/stdin private/moe.token.tmp
mv -f private/moe.token.tmp private/moe.token

# During 300s zero-downtime token rotation (preserves 10001:10001 ownership)
printf '%s\n' '<new-one-time-token>' | \
  install -o 10001 -g 10001 -m 0600 /dev/stdin private/moe.token.tmp
mv -f private/moe.token.tmp private/moe.token

docker compose config --quiet
docker compose pull
docker compose up -d
docker compose exec -T hitokoto-api curl -fsS http://127.0.0.1:9108/metrics | grep '^hitokoto_http_requests_total' | head
docker compose exec -T hitokoto-api curl -fsS http://127.0.0.1:8429/targets
```

Preserve the `/data` volume, the sentence bundle configuration and the
original request database. On an existing node, bind its validated data
directory or use the existing external volume before startup. Stop the old
writer first. Starting with an empty directory creates a different history.
Check [the API migration guide](https://github.com/hitokoto-osc/hitokoto-api/blob/main/docs/migration-rust.md)
before importing historical counters. Set the allowed request hosts in its
configuration so the six public sites and the accounting bucket `other`
remain consistent. Wait for bundle readiness, a non-null lifetime sample,
completed import and durable progress.

### Inspect preflight and approve

Within a few seconds of startup, `hitokoto-api` pushes its first snapshot
preflight to `POST /ingest/v1/snapshot`. In the admin console, expand the
`Pending` node (or open **Approve**) and verify the live **Preflight** panel:

- `instance_id` (derived from the node's persistent redb history),
- `server_id` (matches the registered server ID),
- `pending_import` (must be `false` before approving),
- `lifetime_all` (matches expected historical counters), and
- `seen_at` (fresh within 30 seconds).

Click **Approve** once verified. Moe binds the node's `instance_id` directly
from the fresh preflight, switches the node to `Active`, and begins accepting
both snapshots and `vmagent` Prometheus Remote Write series immediately.

The agent starts as soon as `hitokoto-api` starts (`condition: service_started`)
and pushes using Bearer authentication (`-remoteWrite.bearerTokenFile=/run/identity/moe.token`)
and Prometheus Remote Write 1.0. The 15-second scrape renames `up` to
`hitokoto_node_scrape_up` and passes only the eleven accepted metric families
through the write filter:

- **Scrape failure (`hitokoto_node_scrape_up == 0` → `HitokotoNodeScrapeFailed`)**:
  fires while the `hitokoto-api` container is running (sharing its network
  namespace with `vmagent`) whenever `127.0.0.1:9108/metrics` fails or never
  becomes reachable during cold start.
- **Series disappearance (`HitokotoNodeOffline` / `HitokotoFleetMissing`)**:
  because `vmagent` shares `hitokoto-api`'s network namespace, stopping or
  recreating the `hitokoto-api` container stops `vmagent` too, so metrics stop
  arriving rather than emitting `0`; container-down and remote-write outages are
  therefore caught by series-absence alerts and Moe's node report timeout.

The persistent queue is bounded at 2 GiB per destination. Alert on drops and
backlog. Overflows and rejected writes can create permanent gaps. Keep the queue
volume and destination stable during recovery.

### Optional zero-host-TUN EasyTier push mesh

When edge nodes sit across different cloud providers or regions without a
public CDN or shared VPC, use the standalone single-file EasyTier Compose
templates instead of host-level VPN daemons. Each `docker-compose.easytier.yml`
is self-contained (all services, networks and volumes included), so you can
launch it directly with `-f docker-compose.easytier.yml` or paste it straight
into 1Panel without combining it with `docker-compose.yml`. Both stacks avoid
`network_mode: host` so neither host gains a TUN device or altered host routing
tables, and both set `ET_PRIVATE_MODE=true` and `ET_LATENCY_FIRST=true` so the
center's public `11010` listener never relays traffic for unrelated EasyTier
virtual networks. Pick an uncommon RFC1918 subnet such as `10.219.48.0/24` to
avoid colliding with cloud provider defaults.

1. **Standalone center stack** ([deploy/compose/moe/docker-compose.easytier.yml](../deploy/compose/moe/docker-compose.easytier.yml)):
   - `easytier` joins the `center` bridge with DNS aliases `moe` and `moe-next`,
     creates a container-scoped TUN device inside its own isolated network
     namespace (`10.219.48.1/24`), publishes `11010/udp` and `11010/tcp` for
     incoming edge peers, and owns `moe`'s host-loopback bindings
     (`127.0.0.1:8080`, `127.0.0.1:8081`, `127.0.0.1:8082`).
   - `moe` uses `network_mode: "service:easytier"`, so its `:8082` ingest
     listener is reachable over the encrypted mesh at `10.219.48.1:8082` while
     still resolving `victoriametrics:8428` and `postgres:5432` through
     `center` bridge DNS.
   - **Reachability scope**: because `moe` shares `easytier`'s network namespace
     (`0.0.0.0:8080`, `0.0.0.0:8081`, `0.0.0.0:8082`), keep
     `ET_PRIVATE_MODE=true`, generate a dedicated 32-byte random
     `EASYTIER_NETWORK_SECRET` (`openssl rand -hex 32`), admit only trusted Moe
     edge nodes to this mesh, and keep admin authentication enforced by the
     external browser gateway rather than relying on network isolation alone.
   - Set `EASYTIER_NETWORK_NAME` and `EASYTIER_NETWORK_SECRET` in `.env` (and
     optional comma-separated `ET_PEERS` if the center is behind NAT), allow
     `11010/udp` and `11010/tcp` on the center firewall, then validate and start:
   ```sh
   docker compose -f docker-compose.easytier.yml config --quiet
   docker compose -f docker-compose.easytier.yml up -d
   ```
2. **Standalone edge node stack** ([deploy/compose/node/docker-compose.easytier.yml](../deploy/compose/node/docker-compose.easytier.yml)):
   - `easytier` shares `hitokoto-api`'s private loopback via
     `network_mode: "service:hitokoto-api"` in pure userspace
     `--no-tun --no-listener --dhcp` mode, with **no `/dev/net/tun`**,
     **no `NET_ADMIN`**, **no `privileged`**, **no `-n` subnet proxy**, and
     **zero inbound ports** on the edge node. `--dhcp` allocates a unique
     virtual IPv4 from the center's mesh subnet so EasyTier v2.7.2 initializes
     the userspace TCP data plane (`SmoltcpPlane`) required by `--port-forward`
     (operators who prefer static addressing may replace `--dhcp` with
     `-i <unique-ip>/24`).
   - EasyTier forwards `tcp://127.0.0.1:18082/<EASYTIER_CENTER_IP>:8082` over
     the encrypted mesh (`ET_PRIVATE_MODE=true`, `ET_LATENCY_FIRST=true`). Both
     `hitokoto-api` (`HITOKOTO_MANAGEMENT__PUSH_URL=http://127.0.0.1:18082`)
     and `vmagent` (`http://127.0.0.1:18082/ingest/v1/write`) push locally to
     `127.0.0.1:18082` with `./private/moe.token`.
   - Set the same `EASYTIER_NETWORK_NAME` and `EASYTIER_NETWORK_SECRET` as the
     center in `.env`, plus `EASYTIER_PEERS` with one or more comma-separated
     center/relay peers (for example
     `tcp://<center-public-ip>:11010,udp://<relay-ip>:11010`). Uncomment
     `ET_DISABLE_P2P: "true"` in strict NAT environments if direct P2P hole
     punching is undesirable. Validate and start:
   ```sh
   docker compose -f docker-compose.easytier.yml config --quiet
   docker compose -f docker-compose.easytier.yml up -d
   ```

### Optional legacy `central_scrape` mode (private mTLS pull)

If an environment cannot use `edge_push` and prefers center-initiated probing
over a private RFC1918 network:

1. On the center, configure `MOE_SECURITY__ALLOWED_CIDR` (e.g. `10.24.0.0/16`),
   `MOE_PROBE_PEM` (or `private/moe/probe.pem`) and `MOE_PROBE_CA_PEM` (or
   uncomment `security.probe_ca` in `moe.yml`).
2. On the node, keep management port `9108` unexposed to public ingress, bridge
   only `GET /snapshot` from the API container's loopback to a local upstream,
   and terminate mTLS on `<private-ip>:9443` in external Nginx with a dedicated
   probe CA allowing only the Moe client identity:

```nginx
server {
    listen 10.24.0.11:9443 ssl;
    allow 10.24.0.5;
    deny all;

    ssl_certificate        /etc/nginx/certs/node.crt;
    ssl_certificate_key    /etc/nginx/certs/node.key;
    ssl_client_certificate /etc/nginx/certs/probe-ca.pem;
    ssl_verify_client      on;

    location = /snapshot {
        limit_except GET { deny all; }
        proxy_pass http://127.0.0.1:<SNAPSHOT_LOCAL_UPSTREAM_PORT>/snapshot;
    }
    location / { return 404; }
}
```

3. From the center, verify the private IP SAN, CA chain and client
   authentication before enrolling the node as **`central_scrape`** in Admin UI
   (supplying `snapshot_addr`, `instance_id`, and `auth_fp`), configure `vmagent`
   with `-remoteWrite.url=https://<machine-gateway>/internal/write` plus mTLS
   flags (`-remoteWrite.tlsCAFile`, `-remoteWrite.tlsCertFile`,
   `-remoteWrite.tlsKeyFile`), and install a 30-second external heartbeat timer
   per the [service discovery protocol](spec/service-discovery-protocol.md):

```sh
curl -fsS --cacert private/moe/snapshot-ca.pem --cert private/moe/probe.pem \
  --key private/moe/probe.pem https://10.24.0.11:9443/snapshot | jq '.sample.instance_id'
```

### Configure Sentry and OTLP tracing

The template sets `HITOKOTO_SENTRY__ENVIRONMENT=production`. Leaving
`HITOKOTO_SENTRY__DSN` unset selects the built-in project. An explicitly
empty value disables reporting. To use your own project, inject its
HTTPS DSN, remove any `HITOKOTO_SENTRY__ENABLED=false` override and check
that `HITOKOTO_SENTRY__SAMPLE_RATE` is nonzero. Recreate the API with
`docker compose up -d --force-recreate` with all active profiles after
changing these settings on an enrolled node.

Tracing is off by default. To enable it, set
`HITOKOTO_TELEMETRY__EXPORTER=otlp`, choose a sample rate such as
`HITOKOTO_TELEMETRY__SAMPLE_RATE=0.01` and point `OTLP_ENDPOINT` at the
trusted HTTPS OTLP/HTTP backend base URL. Configure exporter authentication
in the collector if required. Keep upstream credentials out of API headers.

```sh
docker compose --profile tracing config --quiet
docker compose --profile tracing up -d --force-recreate
docker compose --profile tracing ps
```

The API sends only to `http://127.0.0.1:4318/v1/traces`. The exporter
setting controls enablement. `HITOKOTO_TELEMETRY__ENABLED` and an API
endpoint override are not consumed by this build. Verify a sampled request
in the trace backend and an approved staging event in Sentry. Review the
[API observability guide](https://github.com/hitokoto-osc/hitokoto-api/blob/main/docs/observability.md)
for data handling, sampling and release symbols.

## 4. Freeze existing totals and verify publication

Run from `deploy/compose/moe`. Protect migration files outside the checkout.
Review the [freeze contract and input shape](spec/v2-api-and-ledger.md#freezing-a-baseline)
before scheduling an hour. The old live sum alone cannot prove the baseline.

1. Back up the registry and all independent node histories. Record the
   previous public high-water totals, including each site. Identify forks,
   shared disks, retired sources and imported Redis histories. Resolve
   ambiguous ownership or missing attribution before proceeding.
2. Choose one UTC hour boundary T. Keep the collector running until the
   registry archive has a durable anchor at T for **every** active or
   draining source. Check each instance, generation, sample sequence,
   process and lifetime vector, pending import flag and receipt. Confirm
   that disjoint site counts sum to the total. An observed anchor is
   required even if a later snapshot looks healthy.
3. Prepare `freeze.json` in a protected evidence directory with the migration
   ID, cutover Unix second, exact node-to-source mapping, approved fork
   deductions, approver and digest of the audited evidence. Deduct inherited
   history once per excess copy. Never reuse the example digest. Record the
   independently computed expected totals and the cutover roster.
4. Stop the single daemon writer during offline mutations. Keep VictoriaMetrics
   running. Confirm that the private gateway returns a retryable failure during
   this interval and that agents have queue space.

```sh
umask 077
EVIDENCE=/srv/moe-cutover
docker compose up -d victoriametrics
docker compose stop moe
docker compose run --rm --no-deps -T moe --freeze \
  < "$EVIDENCE/freeze.json" > "$EVIDENCE/frozen.json"
docker compose run --rm --no-deps -T moe --inspect-ledger \
  > "$EVIDENCE/inspected.json"
diff -u "$EVIDENCE/frozen.json" "$EVIDENCE/inspected.json"
jq '{generation, sealed_before, totals}' "$EVIDENCE/inspected.json"
```

Require generation zero on a new freeze, the correct boundary, all eight
balances and the reviewed manifest. A repeated identical freeze is
idempotent. Stop on a conflict. Never lower a previously published total
or hand-edit database rows to force acceptance.

Restart with `docker compose up -d moe`, let agents drain and obtain
an independently verified backup. The authority must restore the backup,
compare `--inspect-ledger` to the frozen evidence and publication history,
verify the drain boundary, persist the decision outside this host, then
atomically replace `publication/confirmed.json` with the
[confirmation record](spec/v2-api-and-ledger.md#reconciliation-and-independent-publication).
It contains the exact restored `state`, `backup_hash`, `drained_through`
and `confirmed_at`. An upload success alone is insufficient. Keep this
process running for later generations.

```sh
docker compose run --rm --no-deps -T moe --verify-recovery
curl -fsS http://127.0.0.1:8080/v1/statistic | jq '.code'
curl -fsS 'http://127.0.0.1:8080/v2/statistic?site=all' | jq '{generation,total,sealed_before,gaps}'
```

Compare `total` as a decimal string for all scopes. Use an arbitrary-precision
integer tool for arithmetic. Check the admin watermarks and gaps, clock
offsets and delayed writes. Reconciliation runs on startup and hourly at
ten minutes past. For a supervised catch-up stop the writer, run
`docker compose run --rm --no-deps -T moe --reconcile` and restart it.
Keep the previous service available for comparison for at least seven days.
Switch public traffic only after all confirmed totals have reached their
previous high-water marks and unexplained differences are resolved.

## 5. Route public traffic and check monitoring

On the center's public HTTPS virtual host, forward only the status page,
health endpoint and read-only API routes. For example, inside a TLS-enabled
Nginx server block use the following allowlist. Preserve paths, response
headers and query strings. Route `/` to legacy JSON even for browsers.

```nginx
location ~ ^/(?:healthz|v1/(?:ping|statistic)|v2/statistic|status/?|status/assets/[A-Za-z0-9._-]+)?$ {
    limit_except GET OPTIONS { deny all; }
    proxy_pass http://127.0.0.1:8080;
}
location / { return 404; }
```

- [ ] Confirm `/status` redirects to `/status/`, both JS and CSS load, and
  `/admin/ui/` and `/internal/write` are unreachable through public ingress.
  Check a published v2 trend using paired Unix hour boundaries, at most
  744 points and no more than 12 calendar months. Review coverage gaps.
- [ ] Restrict VictoriaMetrics `:8428` strictly to the private `center` bridge
  (no host port mapping). `moe`, `grafana`, `vmalert` and `vmagent-infra`
  connect directly to `http://victoriametrics:8428` over Compose DNS. If an
  external reader ever needs access, place it behind an external Nginx proxy
  with route allowlists (`/api/v1/export` vs PromQL read endpoints) and
  concurrency limits.
- [ ] Open Grafana through your external authenticated Nginx gateway to
  `127.0.0.1:3000`. Confirm both dashboards
  in **Moe** and check `up{job=~"vmagent|victoriametrics"}` and
  `count by (node_id) (process_start_time_seconds{job="hitokoto"})`.
  Compare live QPS, header P99, sites and bundle timestamps with the nodes.
- [ ] The infrastructure agent initially monitors itself and local VM.
  To include **edge queue health**, expose each agent's loopback 8429
  `/metrics` through your external private mTLS-only proxy and add those
  targets to `vmagent-infra.yml` with `scheme: https`, distinct `instance`
  labels and `tls_config` pointing at read-only CA, client certificate and
  key mounts. Use a distinct scrape job with a target label
  `job: vmagent` for remote HTTPS targets. Recreate the infrastructure
  agent and verify each expected instance. Never route infrastructure
  series through Moe's application write endpoint.
- [ ] Verify alert rules in `vmalert` (`docker compose logs vmalert`) and confirm notification
  delivery to the real Alertmanager receiver with an approved test.
  Tune the [eight alert rules](../deploy/grafana/README.md#enable-alerts).
  Monitor evaluator and database availability from outside this stack.

## 6. Back up and rehearse recovery

For SQLite, run [Litestream 0.5](https://litestream.io/reference/config/)
as a dedicated companion with the same local Moe data volume mounted at
`/data`, access to the database and WAL, and credentials limited to one
backup prefix. Use a separate restore identity. A minimal
[S3-compatible replica](https://litestream.io/guides/s3-compatible/) for
Cloudflare R2 looks like this.

```yaml
dbs:
  - path: /data/moe.db
    replica:
      type: s3
      bucket: moe-backups
      path: production/moe
      endpoint: https://ACCOUNT_ID.r2.cloudflarestorage.com
      region: auto
```

Replace the account and bucket. For AWS S3 omit the custom endpoint and
set the bucket region. Inject access credentials through the backup
service's secret store. Keep an immutable recovery point outside the
replicator's deletion permissions. Run `litestream replicate -config /etc/litestream.yml`
and monitor replication lag. Never copy a live SQLite file in isolation.
For PostgreSQL use database-native base backups plus WAL archiving and
point-in-time recovery. Also protect VM snapshots, unsealed raw samples,
node redb volumes, queue volumes, gateway policy and certificate material.

1. Restore to a clean, isolated host with no ingress and no active writer.
   Use a separate Compose project and fresh volumes. In the backup tooling
   environment run
   `litestream restore -config /etc/litestream.yml -o /restore/moe.db /data/moe.db`
   with a new output path, or restore the selected PostgreSQL recovery
   point. Record the backup ID, digest, elapsed time and data loss window.
2. Stage the restored SQLite database in the new Moe volume with ownership
   10001:10001 or point the isolated database URI at the restored PostgreSQL
   cluster. Mount the independently retained receipt and matching identity
   files. Run the read-only `--inspect-ledger` and `--verify-recovery`
   commands above with `docker compose run --rm --no-deps -T moe`. Compare the manifest, generation, all balances and
   watermarks against the last external publication. Reject stale or
   unverifiable restores.
3. Restore VM and confirm the export query window, deduplicate shared
   histories and account for each edge backlog. Test a cold start and
   compare every published total with the external high-water record.
   Keep traffic fenced while replaying eligible writes. Investigate any
   missing anchors or rejected batches before authorizing settlement.
4. For a real failover, fence the former writer and its gateways first.
   Admit one recovered writer, verify authenticated probes, discovery,
   heartbeats, dashboards and alert delivery, then reopen public ingress.
   Keep the old recovery media until the new backup has been restored and
   verified. Avoid `docker compose down -v` on a live installation.
