# Deploy Moe Next 2.0.0 and Hitokoto API 3.1.0

Use the [center stack](../deploy/compose/moe/) on a dedicated Linux host
and one [node stack](../deploy/compose/node/) per independent API instance.
These examples use Docker Engine with the Compose v2 CLI or newer. Run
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
Moe → :9081 → raw VM export    Grafana / vmalert → :9082 / :9083 → VM queries
```

## 1. Establish the boundaries

The [host network](https://docs.docker.com/engine/network/drivers/host/)
lets the API sidecars share its loopback address. Moe requires loopback for
its control listener and both TSDB connections. Reserve these ports, isolate
each host from untrusted workloads and firewall all private interfaces.
A loopback port is accessible to other processes on the same host. The
PostgreSQL profile publishes only to host loopback. Do not expose the
Docker daemon, database, internal API or metrics to the Internet.

| Host | Local ports | Ingress to provision separately |
| --- | --- | --- |
| Center | 8080 public backend, 8081 control, 8428 VM, 8429 infrastructure agent, 8880 vmalert, 9081–9083 read proxies, 3000 Grafana, optional 5432 PostgreSQL | Public HTTPS on 443, authenticated operator gateway, private mTLS listener on a **specific private IP** at 8081, private Grafana access |
| Node | 8000 API, 9108 management, 8429 vmagent, optional 4318 tracing | Public application HTTPS, private node IP on 9443 for snapshots |
| External | Alertmanager, Sentry, OTLP backend, backup storage | Configure their authentication, availability and retention independently |

Use a supported Docker Compose release. Verify the release on a trusted
machine before use. The GitHub release includes native Linux x64, Linux
ARM64 and Windows x64 binaries, a configuration example, schema and checksums.
The Linux binaries come from the Debian trixie runtime. Run
`sha256sum --check SHA256SUMS` in a directory with all assets, then make
the selected Linux binary executable. For Compose, pull versioned images
after publication and record their digests for rollback. Log in to GHCR
with read-only package access if the package is private.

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

## 2. Start the center

From `deploy/compose/moe`, copy `.env.example` to `.env`. Set
`ADMIN_ORIGIN` to the exact HTTPS browser origin without a path or trailing
slash. Set `NODE_CIDR` to the permitted RFC1918 range and configure
`ALERTMANAGER_URL` for an existing private Alertmanager. Edit
[moe-next.yml](../deploy/compose/moe/moe-next.yml) for additional CIDRs.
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
in `private/moe/database-url` on one line, using host `127.0.0.1`, port
5432 and percent-encoded credentials. Keep that file absent for SQLite.
The profile starts the database. The URI selects it for Moe. Verify both
before proceeding. Changing the URI does not migrate existing data.
Use an isolated, tested database migration plan for a later switch.

### Launch and check

```sh
docker compose config --quiet
docker compose pull
docker compose run --rm --no-deps -T moe-next --check-config
docker compose up -d
docker compose ps
curl -fsS http://127.0.0.1:8080/healthz
curl -fsS http://127.0.0.1:8080/status/ >/dev/null
curl -fsS http://127.0.0.1:8428/health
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
docker compose up -d hitokoto-api
curl -fsS http://127.0.0.1:9108/metrics | grep '^hitokoto_http_requests_total' | head
curl -fsS http://127.0.0.1:9108/snapshot | jq '{server_id, pending_import, instance: .sample.instance_id, generation: .sample.generation}'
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

### Protect the snapshot route

The management endpoint on 9108 has no authentication. The following Nginx
server block assumes a dedicated probe CA that issues only the authorized
Moe client identity. Replace the example address, paths and network ACL.
Use a separate host proxy for public API traffic to 127.0.0.1:8000.

```nginx
server {
    listen 10.24.0.11:9443 ssl;
    ssl_certificate     /etc/hitokoto/node.crt;
    ssl_certificate_key /etc/hitokoto/node.key;
    ssl_client_certificate /etc/hitokoto/probe-ca.pem;
    ssl_verify_client on;
    allow 10.24.0.5;
    deny all;
    location = /snapshot {
        limit_except GET { deny all; }
        proxy_pass http://127.0.0.1:9108/snapshot;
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
curl -fsS http://127.0.0.1:8429/targets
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
`docker compose up -d hitokoto-api` after changing these settings.

Tracing is off by default. To enable it, set
`HITOKOTO_TELEMETRY__EXPORTER=otlp`, choose a sample rate such as
`HITOKOTO_TELEMETRY__SAMPLE_RATE=0.01` and point `OTLP_ENDPOINT` at the
trusted HTTPS OTLP/HTTP backend base URL. Configure exporter authentication
in the collector if required. Keep upstream credentials out of API headers.

```sh
docker compose --profile tracing config --quiet
docker compose --profile tracing up -d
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
   and its read proxy running. Confirm that the private gateway returns a
   retryable failure during this interval and that agents have queue space.

```sh
umask 077
EVIDENCE=/srv/moe-cutover
docker compose stop moe-next
docker compose run --rm --no-deps -T moe-next --freeze \
  < "$EVIDENCE/freeze.json" > "$EVIDENCE/frozen.json"
docker compose run --rm --no-deps -T moe-next --inspect-ledger \
  > "$EVIDENCE/inspected.json"
diff -u "$EVIDENCE/frozen.json" "$EVIDENCE/inspected.json"
jq '{generation, sealed_before, totals}' "$EVIDENCE/inspected.json"
```

Require generation zero on a new freeze, the correct boundary, all eight
balances and the reviewed manifest. A repeated identical freeze is
idempotent. Stop on a conflict. Never lower a previously published total
or hand-edit database rows to force acceptance.

Restart with `docker compose up -d moe-next`, let agents drain and obtain
an independently verified backup. The authority must restore the backup,
compare `--inspect-ledger` to the frozen evidence and publication history,
verify the drain boundary, persist the decision outside this host, then
atomically replace `publication/confirmed.json` with the
[confirmation record](spec/v2-api-and-ledger.md#reconciliation-and-independent-publication).
It contains the exact restored `state`, `backup_hash`, `drained_through`
and `confirmed_at`. An upload success alone is insufficient. Keep this
process running for later generations.

```sh
docker compose run --rm --no-deps -T moe-next --verify-recovery
curl -fsS http://127.0.0.1:8080/v1/statistic | jq '.code'
curl -fsS 'http://127.0.0.1:8080/v2/statistic?site=all' | jq '{generation,total,sealed_before,gaps}'
```

Compare `total` as a decimal string for all scopes. Use an arbitrary-precision
integer tool for arithmetic. Check the admin watermarks and gaps, clock
offsets and delayed writes. Reconciliation runs on startup and hourly at
ten minutes past. For a supervised catch-up stop the writer, run
`docker compose run --rm --no-deps -T moe-next --reconcile` and restart it.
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
- [ ] Restrict VM 8428 to trusted workloads. The supplied Nginx proxy
  separates raw export on 9081 from Grafana and vmalert query ports on
  9082 and 9083. These are local route and concurrency limits. Enforce
  per-process access with host policy or a dedicated authenticated proxy
  if other workloads share the machine.
- [ ] Open Grafana through a private gateway to 3000. Confirm both dashboards
  in **Moe Next** and check `up{job=~"vmagent|victoriametrics"}` and
  `count by (node_id) (process_start_time_seconds{job="hitokoto"})`.
  Compare live QPS, header P99, sites and bundle timestamps with the nodes.
- [ ] The infrastructure agent initially monitors itself and local VM.
  To include **edge queue health**, expose each agent's loopback 8429
  `/metrics` through a separate private mTLS-only metrics proxy. Add those
  targets to `vmagent-infra.yml` with `scheme: https`, distinct `instance`
  labels and `tls_config` pointing at read-only CA, client certificate and
  key mounts. Use a distinct scrape job with a target label
  `job: vmagent` for remote HTTPS targets. Recreate the infrastructure
  agent and verify each expected instance. Never route infrastructure
  series through Moe's application write endpoint.
- [ ] Inspect `http://127.0.0.1:8880/api/v1/rules` and verify notification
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
   commands above. Compare the manifest, generation, all balances and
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
