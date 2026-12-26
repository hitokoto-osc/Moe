# Hitokoto monitoring

These dashboards and [vmalert rules](../vmalert/rules.yml) share one
Prometheus-compatible read endpoint. They target Grafana's classic dashboard
schema 39 and single-server VictoriaMetrics. Use an internal Grafana instance.
Node IDs and infrastructure addresses belong on the operator network.

## Collect the two streams

1. Follow the [Moe write contract](../../docs/spec/v2-api-and-ledger.md)
   for API scrapes at 15 s intervals. Keep the existing allowlist and identity
   checks on `/internal/write`. Moe sets `job="hitokoto"` and writes the
   registered node ID to both `instance` and `node_id`. The contract accepts
   eight `hitokoto_*` and two `process_*` series families.
2. Collect infrastructure metrics independently. For example, give the
   single-server VictoriaMetrics process a private `-promscrape.config`
   with these jobs. Replace the example addresses with reachable private
   metrics endpoints. Restrict access to the scraper and use authenticated
   TLS for remote targets. Keep one stable, unique `instance` per target in
   each job. Use a single scrape owner to avoid duplicate samples.

   ```yaml
   global:
     scrape_interval: 15s
   scrape_configs:
     - job_name: vmagent
       static_configs:
         - targets: ["127.0.0.1:8429"]
     - job_name: victoriametrics
       static_configs:
         - targets: ["127.0.0.1:8428"]
   ```

   The scraper generates `up` and `scrape_duration_seconds` for these two
   jobs. Neither these series nor the `vm*` families pass through
   `/internal/write`. Do not route private scrapes through that endpoint or
   grant edge agents direct database writes. Infrastructure coverage depends
   on this second stream. If an entire database or rule evaluator goes down,
   use an external check to detect it.

3. Provide Grafana and vmalert separate read-only identities with their own
   query limits. The Moe gateway on `:9081` is reserved for raw export.
   Use a dedicated private Prometheus API gateway for instant and range
   queries, series, labels and label values. Support Grafana's data source
   health and metadata requests as needed. Deny writes and administrative
   endpoints. Configure access at the gateway or via injected credentials
   outside this repository.

## Import or provision

For a manual import, add a Prometheus data source pointing at the query
gateway with a 15 s scrape interval. In Grafana, choose **Dashboards →
New → Import**, upload each [dashboard JSON](dashboards/) and select the
data source in the **Metrics** dropdown. The saved default UID is `moe-vm`.
If you use another UID, save your selection on each dashboard.

To use [file provisioning](https://grafana.com/docs/grafana/latest/administration/provisioning/),
follow these steps.

1. Set `VM_READ_URL` in Grafana's environment to the private query gateway
   base URL reachable from the Grafana server, without `/api/v1/query`.
2. Copy the [data source](provisioning/datasources/victoriametrics.yml)
   and [provider](provisioning/dashboards/hitokoto.yml) into the corresponding
   `datasources/` and `dashboards/` directories under Grafana's provisioning
   root. Mount the two JSON files read-only at
   `/var/lib/grafana/dashboards/hitokoto/`.
3. Restart Grafana, open **Moe**, then check both dashboards with all
   targets selected. In Explore, verify
   `count by (node_id) (process_start_time_seconds{job="hitokoto"})`
   and `up{job=~"vmagent|victoriametrics"}`. Empty results warrant a check
   of job labels, scraper reachability, query permissions and ingestion.

### Reading the panels

- **Hitokoto API overview** pools selected nodes. Leave **Nodes** on All
  for fleet QPS or select a single node for its totals. Rates cover all HTTP
  routes and use `$__rate_interval`. HTTP classes use `code_class` (1xx
  through 5xx). An idle interval has no error ratio. **Sites** filters only
  the accounting panel, where the six allowed domains and `other` are sampled
  at accounting ticks. HTTP counters have no site dimension.
- P50, P95 and P99 estimate time to application response headers. The
  histogram has eight finite bounds from 1 ms through 1 s plus `+Inf`.
  Quantiles in the overflow bucket cannot distinguish longer durations.
- The active bundle's update timestamp identifies its revision. Lag is the
  difference from the newest reporting peer across the entire fleet.
  Equal timestamps cannot verify content identity or the last sync attempt.
  Check sentence counts alongside lag. Checkpoint age measures request
  accounting durability and may be absent before confirmation.
- **Moe pipeline health** aggregates each agent's destinations.
  Remote write throughput is bytes per second. Total pending bytes include
  disk backlog. Disk backlog counts queued bytes and can differ from
  filesystem allocation. Dropped samples, packets and bytes use separate
  units. Scrape success and duration cover the private infrastructure jobs.
  API reporting is measured separately through process samples.

The infrastructure selectors follow VictoriaMetrics v1.122.0
[remote write](https://github.com/VictoriaMetrics/VictoriaMetrics/tree/v1.122.0/app/vmagent/remotewrite),
[persistent queue](https://github.com/VictoriaMetrics/VictoriaMetrics/tree/v1.122.0/lib/persistentqueue)
and [storage](https://github.com/VictoriaMetrics/VictoriaMetrics/blob/v1.122.0/app/vmstorage/main.go).
Check the deployed `/metrics` output before changing versions.

## Enable alerts

Run from the repository root with [vmalert](https://docs.victoriametrics.com/victoriametrics/vmalert/).
Set `ALERT_READ_URL` to the evaluator's private query gateway and
`ALERTMANAGER_URL` to your internal notification endpoint.

```sh
vmalert -rule=deploy/vmalert/rules.yml -dryRun
vmalert -rule=deploy/vmalert/rules.yml \
  -datasource.url="$ALERT_READ_URL" -notifier.url="$ALERTMANAGER_URL"
```

The groups evaluate every 30 s. Tune these starting thresholds against
observed traffic, rollout times and disk budgets.

| Alert | Condition | Hold |
| --- | --- | --- |
| HitokotoHigh5xxRatio | Per-node 5xx share > 1% and at least 1 request/s over 5 min | 5 min |
| HitokotoHighP99 | Per-node header P99 > 500 ms over 5 min | 5 min |
| HitokotoNodeScrapeFailed | Local `vmagent` scrape of `hitokoto-api` returned `hitokoto_node_scrape_up == 0` (container running, `:9108` unreachable/failing) | 1 min |
| HitokotoNodeOffline | Node seen within 24 h has no process sample in 2 min (covers container stop/recreate or write-path outage where series disappear) | 1 min |
| HitokotoFleetMissing | No process samples anywhere in 2 min | 1 min |
| HitokotoBundleDrift | Node trails the newest reported bundle timestamp | 15 min |
| MoeRemoteWriteBacklog | Agent has more than 256 MiB pending across destinations | 10 min |
| MoeInfrastructureScrapeFailed | Last scrape of an agent or storage target failed | 2 min |

Lost samples may indicate a stalled write path. Check pending writes before
restarting an API process. Silence planned node removals during the 24 h
lookback. A node that never reported or has aged out requires a separate
inventory check. Scrape failure also requires a configured target.

## Validate changes

Run the checks from the repository root in a Python 3.13 environment.

```sh
python -m pip install --only-binary=:all: -r tools/requirements-observability.txt
python tools/test-observability.py
```

The offline check parses PromQL after expanding Grafana variables. It reads
metric names, label sets and allowed values from the Rust write contract.
The infrastructure names are pinned separately. Check both dashboards with
live data after provisioning to verify gateway permissions and target labels.
