# Deploy Moe and Hitokoto API 3.1.0

The new center template requires the image containing `/usr/local/bin/moe`.
Until the 2.2.0 release updates the pinned image, build this checkout's
Dockerfile and use that local image for testing. For production, use the
Compose files bundled with the deployed version.

Use the [center stack](../deploy/compose/moe/) on a dedicated Linux host
and one [node stack](../deploy/compose/node/) per independent API instance.
Use Docker Engine 28 or later and a current Docker Compose v2 or newer. Run
commands from the indicated directory. Keep the repository layout intact
so the relative Grafana and alert mounts resolve.

```text
Public HTTPS ── ingress ── Moe 127.0.0.1:8080 ── status page and read-only APIs
Operators ── browser gateway ── 127.0.0.1:8081 ── admin UI and API
Edge API :8000 ← application ingress          │
   └─ :9108/metrics → vmagent → mTLS gateway ─┴─ /internal/write → VM :8428
      :9108/snapshot ← private TLS :9443 ← Moe collector
      OTLP/HTTP → :4318 → optional collector → trace backend
Moe → SQLite or PostgreSQL → off-site restore → independent publication receipt
Moe / Grafana / vmalert → victoriametrics:8428 (private center bridge)
```

## 1. Establish the boundaries

Each project has its own [Compose bridge](https://docs.docker.com/compose/how-tos/networking/)
with **no `network_mode: host`** and **no Nginx containers inside Compose**.
External Nginx instances handle public HTTPS ingress, authenticated browser/machine
gateways, mTLS termination and route allowlists.

On an edge node, `hitokoto-api` owns the `edge` bridge namespace and publishes
only `127.0.0.1:${API_PORT:-8000}:8000`; `vmagent` and the optional
`otel-collector` share its loopback via `network_mode: "service:hitokoto-api"`.
At the center, `moe`, `victoriametrics`, `vmagent-infra`, `vmalert`,
`grafana` and optional `postgres` run directly on the isolated `center` bridge.
Only the three ports needed by external Nginx are published to host IPv4
loopback; `victoriametrics:8428`, `vmagent-infra:8429`, `vmalert:8880` and
`postgres:5432` have no host port mappings.

Inside the center container, `moe` binds `0.0.0.0:8080` and `0.0.0.0:8081`
(explicitly opted in via `internal.allow_non_loopback: true`, which still
rejects public IP literals) so Docker's loopback port publishing reaches the
container, and connects to VictoriaMetrics directly at `victoriametrics:8428`.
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

### Certificates, identity and secrets

1. Assign each node a unique registry ID, persisted data volume and
   independently reviewed source history. Issue its leaf with URI SAN
   `spiffe://moe/node/<node_id>`, its literal private IPv4 SAN, and both
   clientAuth and serverAuth EKUs. Use this same leaf for machine writes
   and snapshot TLS. The certificate fingerprint is the SHA-256 digest
   of the DER leaf, in lowercase hex.
2. Issue a separate Moe client certificate for snapshot probes. Allow only
   that identity at the snapshot proxy. Use a dedicated client CA or an
   explicit identity ACL, certificate expiry checks and revocation policy.
   Give Moe the node issuing CA and give the agent the private gateway CA.
3. Configure two independent gateway policies per the
   [identity contract](spec/service-discovery-protocol.md). On the machine
   listener verify the client certificate, URI SAN and revocation. Derive the
   role, subject and fingerprint from the verified peer. On the browser
   listener enforce authentication, session expiry and viewer/admin roles.
   Preserve Origin and bind a unique session ID to each login. Strip **all**
   inbound `X-Moe-*` fields before setting trusted headers, including the
   shared gateway key. Forward only the authorized route set to loopback
   8081. Preserve the remote write body, encoding, content type, protocol
   version and response status. Disable request body and credential logging.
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

The 2.2.0 image includes the [issuance API](spec/service-discovery-protocol.md#issue-a-node-certificate-once)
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
slash. Set `MOE_SECURITY__ALLOWED_CIDR` to the permitted RFC1918 range and configure
`ALERTMANAGER_URL` for a private Alertmanager reachable from the bridge.
A loopback URL there would point to the center container namespace. Edit
[moe.yml](../deploy/compose/moe/moe.yml) for additional CIDRs.
The example retains 90 days of raw samples. Size the disk for your traffic
and monitor free space before extending retention.

| File under the center directory | Provisioning |
| --- | --- |
| `private/moe/gateway-key` | 32 random bytes as 64 lowercase hex characters, shared only with trusted gateways |
| `private/moe/probe.pem` | Moe client PEM chain and its private key in one file |
| `private/moe/snapshot-ca.pem` | PEM CA for the node snapshot certificates |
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

### Launch and check

```sh
docker compose config --quiet
docker compose pull
docker compose run --rm --no-deps -T moe --check-config
docker compose up -d
docker compose ps
curl -fsS http://127.0.0.1:8080/healthz
curl -fsS http://127.0.0.1:8080/status/ >/dev/null
docker compose exec -T moe curl -fsS http://victoriametrics:8428/health
```

The first service startup applies the shared migrations. Confirm a request
to the raw admin API without the gateway is rejected. Visit
`https://<admin-origin>/admin/ui/` through the browser gateway. Use a
viewer account for inspection and a separate administrator for mutations.
A new center can serve health and the status shell while v1 reports code
`-1` and v2 returns 503 pending independent publication.

## 3. Prepare an edge node

The node uses `docker.io/hitokoto/api:3.1.0-telemetry` for metrics,
Sentry and optional OTLP tracing. The standard `3.1.0` image supports
metrics and Sentry only. Both images report errors to the built-in Sentry
project by default. OTLP tracing stays off until explicitly enabled.

From `deploy/compose/node`, copy `.env.example` to `.env`. **Before the first
start**, set `HITOKOTO_SENTRY__ENABLED=false` or `HITOKOTO_SENTRY__DSN=""`
if you want to disable error reporting. Set a stable
`HITOKOTO_SERVER_ID` and a private `MOE_WRITE_URL` ending in
`/internal/write`. Compose maps the ID to `HITOKOTO_API_NAME`, which
supplies the API's `server_id`. Install `private/node.crt` (leaf first),
`private/node.key` and `private/gateway-ca.pem`. Check the leaf and record
its fingerprint for enrollment.

```sh
openssl x509 -in private/node.crt -noout -dates -ext subjectAltName
openssl x509 -in private/node.crt -outform DER | openssl dgst -sha256
docker compose config --quiet
docker compose pull
docker compose up -d --wait hitokoto-api
docker compose exec -T hitokoto-api curl -fsS http://127.0.0.1:9108/metrics | grep '^hitokoto_http_requests_total' | head
docker compose exec -T hitokoto-api curl -fsS http://127.0.0.1:9108/snapshot | jq '{server_id, pending_import, instance: .sample.instance_id, generation: .sample.generation}'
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

### Protect the snapshot route with external Nginx

Nginx is provided externally rather than inside the node Compose stack.
On the host, route public API traffic separately to `127.0.0.1:8000`.
`hitokoto-api` binds management port `9108` strictly to loopback (`127.0.0.1:9108`)
inside its isolated container network namespace, so a host Nginx process
**cannot** reach container-internal `127.0.0.1:9108` directly.

To expose `GET /snapshot` to Moe's collector over mutual TLS:
1. Keep management port `9108` unexposed to public ingress.
2. Bridge only `GET /snapshot` from the node container's network namespace to a
   local loopback upstream (or run your external Nginx instance in a namespace
   with approved loopback access to the API container). Verify the local
   upstream first before enabling external access:
   ```sh
   curl -fsS http://127.0.0.1:<SNAPSHOT_LOCAL_UPSTREAM_PORT>/snapshot | jq '.sample.instance_id'
   ```
3. Terminate mTLS on the node's private IPv4 interface in your external Nginx
   with a dedicated probe CA that issues **only** the approved Moe client
   identity, allowing only `GET /snapshot` and restricting source IPs in both
   Nginx and the host firewall:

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
        # Replace with your verified local loopback forwarder/upstream for container 127.0.0.1:9108.
        proxy_pass http://127.0.0.1:<SNAPSHOT_LOCAL_UPSTREAM_PORT>/snapshot;
    }
    location / { return 404; }
}
```

From the center, verify the private IP SAN, CA chain and client authentication.
A request without the client certificate must fail.

```sh
curl -fsS --cacert private/moe/snapshot-ca.pem --cert private/moe/probe.pem \
  --key private/moe/probe.pem https://10.24.0.11:9443/snapshot | jq '.sample.instance_id'
```

### Optional zero-host-TUN EasyTier mesh across public networks

When edge nodes sit across different cloud providers or regions without a shared
VPC, use the standalone single-file EasyTier Compose templates instead of
host-level VPN daemons. Each `docker-compose.easytier.yml` is self-contained
(all services, networks and volumes included), so you can launch it directly
with `-f docker-compose.easytier.yml` or paste it straight into 1Panel without
combining it with `docker-compose.yml`. Both stacks avoid `network_mode: host`
so neither host gains a TUN device or altered host routing tables, and both set
`ET_PRIVATE_MODE=true` so the center's public `11010` listener never relays
traffic for unrelated EasyTier virtual networks. Pick an uncommon RFC1918 subnet
such as `10.219.48.0/24` to avoid colliding with cloud provider defaults.

1. **Standalone center stack** ([deploy/compose/moe/docker-compose.easytier.yml](../deploy/compose/moe/docker-compose.easytier.yml)):
   - `easytier` joins the `center` bridge with DNS aliases `moe` and `moe-next`,
     creates a container-scoped TUN device inside its own isolated network
     namespace (`10.219.48.1/24`), publishes `11010/udp` and `11010/tcp` for
     incoming edge peers, and owns `moe`'s host-loopback bindings
     (`127.0.0.1:8080`, `127.0.0.1:8081`).
   - `moe` uses `network_mode: "service:easytier"` (without its own `ports` or
     `networks`), so it can probe `https://10.219.48.x:9443/snapshot` over the
     mesh while still reaching `victoriametrics:8428` and `postgres:5432`
     through `center` bridge DNS.
   - **Reachability scope**: because `moe` shares `easytier`'s network namespace
     where `moe` binds `0.0.0.0:8080` and `0.0.0.0:8081`, any peer admitted to
     this EasyTier network can reach `10.219.48.1:8080` and `10.219.48.1:8081`
     directly over the mesh (not only via external Nginx). Keep
     `ET_PRIVATE_MODE=true`, generate a dedicated 32-byte random
     `EASYTIER_NETWORK_SECRET` (`openssl rand -hex 32`), admit only trusted Moe
     edge nodes to this mesh, and keep admin authentication enforced by the
     external gateway checks rather than relying on network isolation alone.
   - Set `MOE_SECURITY__ALLOWED_CIDR=10.219.48.0/24`, `EASYTIER_NETWORK_NAME`
     and `EASYTIER_NETWORK_SECRET` in `.env`, allow `11010/udp` and `11010/tcp`
     on the center firewall, then validate and start:
   ```sh
   docker compose -f docker-compose.easytier.yml config --quiet
   docker compose -f docker-compose.easytier.yml up -d
   ```
2. **Standalone edge node stack** ([deploy/compose/node/docker-compose.easytier.yml](../deploy/compose/node/docker-compose.easytier.yml)):
   - `easytier` runs in pure userspace `--no-tun --no-listener` mode on the
     `edge` bridge alongside `hitokoto-api`, `vmagent` and optional
     `otel-collector`, with `ET_PRIVATE_MODE=true`, **no `/dev/net/tun`**,
     **no `NET_ADMIN`**, **no `privileged`** and **no embedded Nginx**.
   - Inject the exact same `EASYTIER_NETWORK_NAME` and `EASYTIER_NETWORK_SECRET`
     as the center in `.env`, and set `EASYTIER_CENTER_PEER` (for example
     `udp://<center-public-ip>:11010`).
   - **Proxy reachability scope**: EasyTier's `-n <local_ip>/32-><virtual_ip>/32`
     maps the **entire IP address** across all ports, not only TCP `9443`.
     `EASYTIER_SNAPSHOT_LOCAL_IP` is required (Compose fails closed if unset)
     and must point to a dedicated mTLS `/snapshot` proxy container IP on `edge`
     that exposes **only** TCP `9443` (and rejects all other ports), never the
     Docker bridge gateway or a multi-service host IP. Assign each node a unique
     `EASYTIER_NODE_VIRTUAL_IP` (e.g. `10.219.48.11`).
   - Issue the node certificate with private IP SAN `10.219.48.11` and enroll
     its snapshot address as `10.219.48.11:9443`. Validate and start:
   ```sh
   docker compose -f docker-compose.easytier.yml config --quiet
   docker compose -f docker-compose.easytier.yml up -d
   ```

### Enroll, approve and start writing

In the admin console, create a pending node with the registered node ID,
server ID, unique source ID, snapshot instance ID, address, certificate
fingerprint, visibility, weight, region and change reason. Use
`edge_push`. Alternatively, create a short-lived grant and follow
[registration and heartbeat](spec/service-discovery-protocol.md). A
one-time registration Bearer token belongs only on the registration call.

Verify source ownership and absence of cloned counters before approving.
Moe probes the snapshot during approval. Keep the node pending if the
pin, IP SAN, instance or durable evidence differs. Once active, from the
node directory start the agent and inspect the target.

```sh
docker compose up -d vmagent
docker compose exec -T hitokoto-api curl -fsS http://127.0.0.1:8429/targets
```

The agent uses mTLS and Prometheus Remote Write 1.0. A gateway that also
requires a dedicated write Bearer can use a separate protected token file
and `-remoteWrite.bearerTokenFile=/run/identity/write-token` on vmagent.
Never reuse a grant or the center's gateway key. The 15-second scrape
passes only the ten accepted metric families through the write filter.
The persistent queue is bounded at 2 GiB per destination. Alert on drops
and backlog. Overflows and rejected writes can create permanent gaps.
Keep the queue volume and destination stable during recovery.

Install an external timer to POST a heartbeat every 30 seconds through the
mTLS machine gateway. Use the current revision, a fresh idempotency key
and the registered node and instance IDs as specified in the protocol.
Neither vmagent nor the API sends these heartbeats. Check inventory,
approval state and the latest heartbeat in the admin console.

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
  Tune the [seven alert rules](../deploy/grafana/README.md#enable-alerts).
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
