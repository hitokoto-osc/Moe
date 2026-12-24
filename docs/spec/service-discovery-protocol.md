# Moe Next enrollment and HTTP service discovery v1

The words MUST, SHOULD and MAY are normative. All times use Unix seconds. Send UTF-8 application/json. Reject unknown request fields. Mutations are limited to 16 KiB. Use a deployment timer outside the serving process.

## Trust boundary

Terminate mutual TLS at a dedicated private gateway. Verify a constrained client CA, clientAuth, lifetime and revocation, then map exactly one URI SAN `spiffe://moe/node/{node_id}` to role `node` and subject node_id. For central scrapers require `spiffe://moe/central/{id}` plus an explicit gateway ACL for the central pool and configured collector certificate fingerprint. All central-mode nodes form one pool. Never map arbitrary CNs. Compute the lower-case SHA-256 fingerprint of the DER leaf. Forward only to the isolated loopback listener. Strip **all** inbound X-Moe-* fields, then inject:

| Header | Value |
| --- | --- |
| X-Moe-Gateway-Key | shared high-entropy gateway credential |
| X-Moe-Role | node, central, viewer or admin |
| X-Moe-Subject | verified stable machine or operator ID |
| X-Moe-Fingerprint | machine certificate digest, mandatory on machine routes |
| X-Moe-Session | unique opaque browser session ID, mandatory on browser routes |

Keep machine and browser routes separate. The gateway MUST authenticate browser users, expire sessions and use Secure, HttpOnly, SameSite=Strict cookies. Preserve Origin. Do not forward gateway credentials to clients. Disable caching and credential/body logging. Rate-limit by subject. The backend requires the shared key even on loopback. Browser mutations also require role admin, exact configured HTTPS Origin and X-CSRF-Token from GET `/admin/api/v1/session`, bound to the session and subject. No CORS. Rotate gateway credentials out of band.

## Mutation envelope

Include `If-Match: "0"` for a new object, otherwise a quoted decimal inventory revision. Include a fresh `Idempotency-Key` (8–96 ASCII alphanumerics, dot, underscore or hyphen). Keep both headers and the original body on retries. Successful commands under the same actor and key replay their receipt. A changed payload, credential or condition conflicts. Use a new key per heartbeat. After a 412 use the authenticated current revision in the error and retry after checking identity. Never automatically overwrite operator edits.

Identifiers are 1–64 ASCII letters, digits, dots, underscores or hyphens. Digests are 64 lower-case hex digits. Reason is 1–240 nonblank characters without controls. Name and region are 1–96 nonblank characters without controls. Version is an identifier. Instance is the persisted 32-character lower-case hex instance_id. Weight is 1–65535. Snapshot address MUST be a literal allowed RFC1918 IPv4 endpoint on port 9443 (loopback exclusively for isolated fixtures with an explicit /32). The allowlist combines `security.allowed_cidr` and the optional `security.additional_cidrs` list. The private address and port checks apply to every entry. Each loopback fixture address requires an individual /32. No DNS, proxy or redirects. Source ID identifies an independently verified history.

### POST /internal/registry/register

Generate a fresh random 32-byte bootstrap secret outside the service. Send its 64 lower-case ASCII hex representation as `Authorization: Bearer <secret>` only at registration. An operator pre-creates a grant storing SHA-256 of these **ASCII bytes**. Bind exact node ID, instance, source, leaf fingerprint, private endpoint and expiration. A failed transaction consumes nothing. Reusing the same grant under a new key fails. A repeated directory, historical source, fingerprint or node ID cannot create a second identity. Quarantine disputed data outside collection until resolved.

All fields below are required. Mode is `edge_push` or `central_scrape`. The node certificate supplies the fingerprint. The caller's subject must equal node_id.

```json
{
  "node_id":"n01", "name":"Taipei 01", "region":"TW",
  "server_id":"tw01", "source_id":"disk-01",
  "instance_id":"0123456789abcdef0123456789abcdef",
  "snapshot_addr":"10.24.0.1:9443", "mode":"edge_push",
  "weight":1, "public":true, "reason":"initial installation"
}
```

Response 202. The receipt has exactly node_id (identifier), revision (positive i64) and state (pending, active, draining or retired). The revision is also a quoted ETag.

```json
{"node_id":"n01","revision":1,"state":"pending"}
```

### POST /internal/registry/heartbeat

Send every 30 seconds with the enrolled certificate. No bootstrap header. Supply all fields. An offline warning starts after 90 seconds without renewal. Loss of contact MUST NOT remove targets. A retired node cannot renew.

```json
{"node_id":"n01","instance_id":"0123456789abcdef0123456789abcdef","version":"3.0.0","reason":"scheduled heartbeat"}
```

Response 200, same receipt schema. Heartbeats do not increment inventory revision. The service retains the last 32 successful heartbeat receipts per actor in insertion order. Retry only within this window. A replay does not extend the liveness deadline. After eviction a reused key is treated as a new heartbeat and must pass current authentication and revision checks. Registration and operator receipts remain permanent.

```json
{"node_id":"n01","revision":2,"state":"active"}
```

### Errors

JSON `{"code":"stale_revision","revision":2}`. Only authenticated stale requests receive the current revision. Other errors omit revision.

| HTTP | code | Recovery |
| --- | --- | --- |
| 400 | invalid_request | correct headers, JSON or field bounds |
| 401 | unauthorized | restore verified gateway identity |
| 403 | forbidden | check audience, SAN, fingerprint, grant, Origin or CSRF |
| 404 | not_found | check identity and provisioning |
| 409 | conflict | inspect reused key, clone, state, proof or preflight |
| 412 | stale_revision | reconcile revision |
| 428 | precondition_required | supply If-Match |
| 503 | unavailable | preserve last good discovery set, back off and retry |

## GET /internal/sd/targets

Follow [Prometheus HTTP SD](https://prometheus.io/docs/prometheus/latest/http_sd/). Return 200 application/json, a complete UTF-8 array in node_id order, never an envelope or delta. Edge certificates see only their own active or draining loopback target. Authorized central collectors see only active or draining central_scrape private endpoints, using HTTPS and separate scrape mTLS. Return `[]` only on successful authoritative absence, including a known retired edge. An unknown, unverified or wrong audience fails closed. Return **503** on an unreadable or invalid inventory. Never translate a failure into `[]`.

```json
[{"targets":["127.0.0.1:9108"],"labels":{"__meta_moe_node_id":"n01","__meta_moe_mode":"edge_push"}}]
```

Set vmagent `-promscrape.httpSDCheckInterval=30s`. Use a separate central job with `scheme: https` and a job-level TLS config for the scrape itself.

```yaml
scrape_configs:
  - job_name: hitokoto
    scrape_interval: 15s
    scrape_timeout: 3s
    http_sd_configs:
      - url: https://control.example.invalid/internal/sd/targets
        tls_config:
          ca_file: /run/identity/ca.pem
          cert_file: /run/identity/node.pem
          key_file: /run/identity/node.key
    relabel_configs:
      - source_labels: [__meta_moe_node_id]
        target_label: node_id
      - source_labels: [__meta_moe_node_id]
        target_label: instance
```

## Browser API under /admin/api/v1

GET nodes, nodes/{id}, targets?node_id={id} (edge view), targets (central view), watermarks and gaps are read-only. GET session returns subject, role, csrf_token and ca_issuer_enabled. Supply the common mutation envelope.

- POST grants takes node_id, instance_id, source_id, snapshot_addr, auth_fp, token_hash, expires_at (future, at most one hour) and reason. It returns a pending receipt at revision 0 for the grant. No inventory row exists yet.
- POST nodes takes registration fields plus auth_fp for manual enrollment. PATCH nodes/{id} replaces name, region, public and weight together with reason.
- POST nodes/{id}/approve requires reason and source_verified=true after operator review. A fresh HTTPS GET /snapshot must validate the IP SAN against the private CA, pinned leaf, server_id, instance, schema 1, completed import and same-generation durable progress. Require the same proof for resume. Pending records never enter discovery. Phase A requires human approval.
- POST nodes/{id}/drain or /resume takes reason. POST nodes/{id}/retire additionally requires traffic_stopped=true and tail_confirmed=true. DELETE nodes/{id} with reason archives pending applications only.
- POST nodes/{id}/rotate takes reason and auth_fp. The previous leaf remains accepted for at most five minutes. Never reuse a fingerprint across identities. Use the same leaf for node mTLS and snapshot TLS with both relevant EKUs and the endpoint IP SAN.

### Issue a node certificate once

`POST /admin/api/v1/nodes/{id}/issue` requires an admin session, exact Origin,
`X-CSRF-Token`, a new `Idempotency-Key` and a strong `If-Match` for the
current revision. The session capability indicates whether the administrator
configured an issuer. Viewers cannot sign. An authenticated, valid command
returns 503 when issuance is disabled.

```json
{"reason":"replace the expiring node certificate","validity_days":365}
```

The reason is required. The optional lifetime is an integer from 1 to 825 days
and defaults to 365. A request extending beyond the supplied CA chain's
validity returns 503. Only registered pending, active or draining nodes are
eligible. The server takes the CN and SPIFFE URI from the registered node ID
and the IP SAN from the allowed private IPv4 snapshot endpoint. It rejects
loopback fixtures and the dot segments `.` and `..`. Callers cannot supply a
subject, key, SAN, fingerprint or arbitrary extension. Each leaf has a new
P-256 key and both serverAuth and clientAuth extended key usages.

The writer locks and rechecks the revision, then applies the same rotation
as `/rotate`. A single transaction records the SHA-256 fingerprint of the DER
leaf, the prior credential's five-minute expiry, a new registry revision,
the operator's reason and the rotation receipt. Issuance leaves approval
state unchanged. Incoming machine credentials overlap for five minutes.
The outbound snapshot probe pins the current registry fingerprint immediately.
Install the new leaf on the snapshot listener promptly.

HTTP 200 includes the new ETag and `Cache-Control: no-store`. The JSON body
contains `certificate_pem`, `private_key_pem` (unencrypted PKCS#8),
`ca_chain_pem` (public certificates only), `fingerprint`, `not_before`,
`not_after` (UTC Unix seconds) and `receipt`. Only the ordinary receipt
is persisted. Keep this response out of logs, telemetry, persistent client
caches and retry queues. Clear it when the operator dismisses the dialog.

**Single-use delivery is an exception to normal receipt replay.** A stale
revision returns 412. Reusing a committed key against a current revision
returns 409 because the newly generated fingerprint changes the command
digest. A competing command may receive either conflict response. No retry
can recover the previous private key. On an interrupted response, reload
the node and issue a replacement with a fresh command key and revision.
