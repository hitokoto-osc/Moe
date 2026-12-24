# Moe Next v2 statistics and settlement

## Public reads

`GET /v2/statistic` on the public listener reads a confirmed generation. It never performs a scrape, invokes a time-series query, schedules a repair or holds a registry command sender. A cold process without an independently verified publication returns 503. With a confirmed generation it can keep serving during a time-series outage.

| Parameter | Meaning |
| --- | --- |
| site | Defaults to `all`. Accepts `other` or one of the [six named sites](v1-compatibility.md#four-intentional-corrections). |
| from, to | Supply both or neither. Use nonnegative Unix seconds on whole UTC hours in a half-open interval. At most 12 calendar months. |
| grain | `hour` (default), `day` or `month`. Days and months use Asia/Taipei. First and last buckets are clipped to the requested range. |

Invalid parameters, duplicate fields, arbitrary query expressions and more than 744 points return 400. A full concurrency budget returns 429. The process caches normalized queries for 60 seconds per generation, coalesces concurrent misses and bounds the number of entries. A new publication replaces the cache.

Example request

```http
GET /v2/statistic?site=all&from=1797984000&to=1797987600&grain=hour
```

Example response

```json
{
  "site": "all",
  "generation": 1,
  "total": "1014",
  "sealed_before": 1797987600,
  "estimated_total": "1020",
  "as_of": 1798161000,
  "gaps": [],
  "grain": "hour",
  "points": [
    {"from": 1797984000, "to": 1797987600, "delta": "14", "observed_s": 7200, "expected_s": 7200, "sealed": true}
  ]
}
```

Counts are decimal strings. Only `total` is permanent. The estimate adds complete node increments at or after the published watermark and can change on replay. Times are integer seconds. Coverage sums node seconds, counting each node once for `all`. Incomplete buckets carry a null delta and an explicit missing-evidence or incomplete-coverage interval. The same read transaction checks every node-hour against the committed registry intervals. A missing node or stale denominator invalidates the entire point. The expected seconds still include every eligible node. Summary and trend gaps use the same coverage test. Missing measurements are never presented as zero traffic. Summary requests omit grain and points. A historical correction affects permanent totals without rewriting old points.

## Private data plane

Use separate private gateway identities and [the registry protocol](service-discovery-protocol.md). Route authenticated machine writes to `POST /internal/write` on the internal listener. Set vmagent to `-remoteWrite.forcePromProto`, scrape every 15 seconds and retain a persistent local retry queue. Filter generated agent metrics and unrelated labels before forwarding. The proxy accepts the [Prometheus Remote Write 1.0](https://prometheus.io/docs/specs/prw/remote_write_spec/) protobuf media type, Snappy block encoding and version 0.1.0.

- Edge credentials authorize only their own active or draining node. A central agent must supply the selected central-scrape node ID. The trusted gateway verifies mTLS and replaces incoming identity headers. Each timestamp must match an eligible registry interval. The current credential must still be valid. Rotation overlap expires independently of history.
- A committed in-memory registry snapshot serves the write path. No database calls occur on that path. Reject conflicting node IDs, duplicate labels, unsupported dimensions or metrics, unordered samples and nonfinite or negative values. Rebind job to `hitokoto` and instance and node_id to the authoritative node ID.
- Retain the API's site counters, HTTP class counters, latency histogram, process start and resident memory, bundle timestamp and size, and checkpoint age. Only `hitokoto_site_requests_total` contributes traffic. Limit each block to 512 KiB compressed, 2 MiB decoded, 1024 series, 32768 samples and a 24-hour span within 30 days of history and 30 seconds of clock tolerance. Bound concurrent requests to eight.
- Validate the whole block before forwarding, then stream the rewritten block to the loopback write port. Return 204 only on backend success. Authentication and schema failures are client errors. Capacity, transient registry unavailability and backend failures return 503 to preserve retry behavior.

The default `victoria_metrics` backend uses `127.0.0.1:8428/api/v1/write`. The read client accesses a separately provisioned read-only gateway on `127.0.0.1:9081`. Restrict that gateway to authorized local readers and the [raw export endpoint](https://docs.victoriametrics.com/victoriametrics/url-examples/#apiv1export). Keep Grafana credentials and concurrency separate. Moe generates the metric selector from typed registry IDs, reads at most six hours per request and runs at most two queries concurrently. The response limit is 8 MiB per request. Proxies and redirects are disabled. No public endpoint accepts PromQL or SQL. `greptime_db` reserves the alternate adapter, routes writes to `/v1/prometheus/write` on the configured port and fails closed for raw reads pending a SQL adapter.

## Freezing a baseline

Use the [database workflow](storage.md) and a consistent backup. Stop the daemon writer before offline mutations. Preserve all registry revisions and evidence. Verify every independent history, including retired sources and inherited Redis or disk copies, before choosing a common UTC hour T. A missing or ambiguous source requires reconciliation before approval. The live v1 sum is only a cross-check.

Run `moe-next --freeze` with one JSON object on stdin. Example values below are synthetic. Supply an actual evidence digest and the exact active and draining roster at T.

```json
{
  "migration_id": "cut-01",
  "cutover": 1797984000,
  "sources": {"n01": "disk-01", "n02": "disk-02"},
  "forks": [],
  "approved_by": "operator",
  "evidence_hash": "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee"
}
```

The source keys are registry node IDs. Distinct terminal sources must be unique. For known shared history add a fork with `members` and an `inherited` vector such as `{"all":100,"sites":{"v1.hitokoto.cn":90,"other":10}}`. Members must be disjoint across forks. Subtract one inherited copy for every member after the first. Every member must cover that history by site. Do not infer an unverified host allocation.

For each node verify the same-tick lifetime C, process P and its own durable receipt in the archive. Recompute the typed evidence digest, require one generation at T and check sequence and time coverage. Preserve both vectors in the frozen manifest. Write its digest, base, eight balances and eight matching watermarks in one transaction. Initial archived totals equal the base, generation is zero and the first unsealed hour starts at T. Identical input and evidence replay the current state. Conflicting evidence, partial ledgers, overflow or nonconservation reject the transaction.

## Reconciliation and independent publication

The daemon scans at startup and at ten minutes past each hour. For an offline run use `moe-next --reconcile`. It recalculates the open 48 hours plus catch-up from the watermark in bounded partitions. The scheduler coalesces open rows by node, site and UTC hour, flushing on five seconds of silence, a maximum age of 60 seconds, 500 keys or shutdown. Only a completed scan can request sealing. Registry commands and evidence remain immediate. Every mutation shares one serialized writer.

Use the registry revision and active interval intersection for expected seconds. Keep one row per site, with no duplicate all row. Deduplicate raw points by timestamp. Split at decreases or process restarts. Require matching instance, generation, site mapping, ordered receipts, complete coverage and agreement of P and C deltas at both endpoints. Gaps longer than 30 seconds, partial activation hours, missing anchors and unverified restarts block automatic settlement. Preserve and investigate these intervals. The 12 retained anchors allow replay after six hours if sampling and durable evidence survived. They cannot prove intermediate coverage.

At commit re-read the locked watermarks and all expected rows. Advance across the maximal contiguous complete prefix at least 48 hours old, capped by the independently confirmed queue drain boundary. Apply checked integer site deltas and the corresponding all delta exactly once. A single transaction checks all old generations and watermarks, advances every scope and verifies conservation. Review `/admin/api/v1/watermarks` for local and published generations and `awaiting_backup`, and `/admin/api/v1/gaps` for unfinalized rows. Keep at least 12 months of rollups. Never prune unresolved or unsealed rows.

Configure `tsdb.receipt` as a read-only mount from a separate backup authority. The authority must verify the restored backup, queue drain and last public high-water values, then persist the publication decision outside the ledger failure domain before atomically replacing the mounted JSON file. Protect mount integrity and freshness. The daemon relies on this trust boundary and never issues its own external confirmation.

| Receipt field | Required evidence |
| --- | --- |
| state | Exact `moe-next --inspect-ledger` output from the verified restore, including manifest hash, generation, sealed_before and every scope total. |
| backup_hash | Lowercase SHA-256 digest of the immutable recovery point. |
| drained_through | UTC second through which all relevant agent queues have drained. |
| confirmed_at | UTC second of the authority's verification. |

Only the confirmed generation may become public. Commit the local publication record before the in-memory switch. A local generation awaiting acknowledgment cannot advance again. Missing receipts inhibit new publication and settlement. A warm process retains the last confirmed view. A cold process needs the independent record. `--verify-recovery` uses the read-only connection, compares the restored generation, manifest, watermarks and all scopes against the independent record and local publication history, and rejects a rollback. Restore in an isolated directory, fence the old writer and verify before resuming replay. Run shadow comparison for at least seven days and require the new confirmed series to catch up to each frozen public high before switching traffic.

For an approved positive late adjustment, pass `correction_id`, `site`, `amount`, `approved_by` and `evidence_hash` as JSON on stdin to `moe-next --correct`. Target a single disjoint site. The writer adjusts that site and all together, records the evidence and increments the generation. The same ID and payload replay without incrementing. Changes under that ID fail. Publication again waits for independent backup.

## Verification

The [process suite](../../tests/test_registry.py) uses disposable mTLS credentials and a loopback HTTP fixture implementing the VM wire contract. It covers delayed raw data over six hours, replay, conflicting or missing receipts, overflow rollback, cold recovery, corrected totals, query limits, spoofed labels and backend retries on SQLite and PostgreSQL. These synthetic checks do not replace a production restore, queue replay or seven-day comparison.
