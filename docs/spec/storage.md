# Registry and ledger storage

The [SeaORM entities](../../entity/src) and [sea-orm-migration history](../../migration/src) serve both SQLite and PostgreSQL. A single application process owns the bounded write queue for a database. UTC times are integer seconds. Counts and revisions use checked signed 64-bit integers. Back up the entire database, including audit and migration evidence.

## Connection and schema lifecycle

Set `database: sqlite://moe.db` in config.yml for local storage. For a PostgreSQL deployment inject `MOE_NEXT_DATABASE` through the deployment secret manager using the postgres:// scheme. Use a private endpoint, verified TLS (`sslmode=verify-full` with the deployment CA) and an account with schema migration permissions. Never log the URL. When upgrading a pre-SeaORM checkout, change a bare filename to the equivalent SQLite URL pointing at the **same** file. Verify a backup before starting.

Startup runs the shared Migrator up to the latest version before accepting traffic. The first migration uses typed Table, ColumnDef, Index and ForeignKey builders for all twelve tables. It adopts matching phase A tables and partial indexes in place. The second migration adds a portable heartbeat sequence. The [third migration](../../migration/src/m20261224_081718_snapshot_archive.rs) adds nullable `last_error` and `receipt_sequence` columns. The [fourth migration](../../migration/src/m20261224_093050_ledger_publication.rs) stores publication receipts and indexes hour and site. The SeaORM history table `seaql_migrations` replaces SQLite user_version. Repeated up is a no-op. The [development workflow](../development/rust.md#database-changes) includes explicit up/down commands for disposable databases.

- SQLite uses local disk, STRICT tables, WAL, synchronous FULL, a bounded busy timeout, read-only reader connections and immediate write transactions. The same transaction protects SQLite DDL and migration history. Never copy a live main file without its WAL.
- PostgreSQL uses BIGINT, TEXT, the same checks and partial unique indexes, and SeaORM transactional migrations. A mutation locks the current node row for update. Unique constraints settle concurrent first inserts. Inventory, audit membership and heartbeat reads share a read-only repeatable-read snapshot. Future multi-scope settlement must lock rows in lexical order.

## Atomic mutations

[Migration 002](../../migration/src/m20261224_000002_heartbeat.rs) indexes command history and retains the newest 32 heartbeat receipts per actor. Only the SQLite upgrade reads legacy rowid order. New heartbeats increment an actor-local sequence and prune their own partition within the command transaction on either engine. Enrollment, grants and operator changes remain permanent.

Address policy applies to pending, active and draining records. Historical retired endpoints remain readable after a CIDR change and cannot become targets again. Weight is a checked nonzero 16-bit value on both ingress and database readback.

RegistryStore reads the latest open row of each node. Every mutation matches a quoted revision and an actor-scoped key. In one transaction check command_log for replay, re-read state, validate identity and transition, consume any credential_grants entry, close the prior interval, insert its replacement and persist the receipt. Replay returns the original receipt. Reject a different request under the same key. Heartbeats update node_status_cache and audit without advancing inventory revision. Health is independent of lifecycle. A rejected command commits nothing.

`pending → active ⇄ draining → retired`. Deleting pending records also creates a terminal retired revision. Preserve node IDs, instance IDs, credential ownership and source history. Reserve the private endpoint until retired. Activation requires verified independent provenance. Ambiguous clones require offline reconciliation. Capture the operator's evidence reference in the reason. Draining maintains collection until no traffic and confirmed tail delivery. Use the intersection of each revision interval, its active collection segment and the UTC hour for expected seconds. Adjacent writes in one second may yield an empty interval. Reject clock regression. Never multiply traffic by weight.

## Snapshot archive

A poll result enters the same bounded writer queue as registry commands. The writer rechecks the current node revision, instance and active or draining lifecycle under the transaction lock. A stale result cannot change the archive or node health. Successful observations advance `last_ok`, record `durable_at` and clear the failure. Failures preserve the first `down_since` and record a typed `last_error` of timeout, transport, identity, invalid_snapshot or evidence_conflict. Each accepted result stamps the observation time and registry revision. Heartbeat time and version stay independent.

Snapshot schema 1 carries up to twelve strictly increasing UTC hour anchors. Verify the current sample against its own same-generation head and freshness bounds. Each historical sample must have a non-null lifetime, completed import, matching instance, positive generation and sample sequence, disjoint site counts including other, and its own `anchors[].durable` receipt. The receipt must match that generation, have positive sequence and cover the sample in both sequence and time. Multiple hours may share the same receipt. A restart may advance generation and reset sequence. Never substitute the live receipt for an older generation.

Persist `anchor_evidence` by node, instance, generation and hour. Store the SHA-256 of the normalized typed anchor JSON and link its receipt by `receipt_sequence`. Persist only the receipts covering anchors in `anchor_receipts`, keyed by node, instance, generation and sequence. Compare all existing rows before inserting a batch. Exact duplicates are no-ops. A conflicting row rejects the entire batch, records the failure and emits an alert without logging the payload.

## Settlement writer

See the [v2 API and ledger guide](v2-api-and-ledger.md) for the initialization, publication and recovery commands. Read-only inspection includes watermarks, publication lag and gaps. Require at least eight persisted consecutive UTC hour anchors for six-hour outage recovery. Missing hours remain gaps. Evidence never implies full scrape coverage.

Phase C freezes migration_manifests at a common hour T. Deduplicate inherited histories (shared H plus each proven independent post-H increment). Use same-tick lifetime C for base_offset and process P for the delta origin. Atomically initialize lifetime_totals and settlement_watermarks at T, generation zero. Identical manifests replay, conflicting ones block. Advance collecting → verified → initialized → shadow → serving, blocking on missing evidence. Compare in shadow for seven days and catch the frozen legacy high-water value before cutover.

Coalesce open hourly_rollups after 5 s quiet, 60 s age or 500 keys. Recompute the last 48 h at ten past the hour by instance, generation and process start. Count only site counters, isolate resets and block gaps over two scrape intervals, uncovered restarts or queued tails. Never zero-fill. Seal a contiguous complete [W,B) at least 48 h old. Check old generation, watermark, overflow and all = sum(disjoint sites) for all scopes in one transaction. Re-read generation on uncertain commit. Publish after off-site receipt for the same generation. Keep 12 months of detail and prune only below every relevant watermark. Use approved unique corrections for late proven increments. Never reopen sealed hours.

## Switching engines

Changing the URL selects a backend. The Migrator installs a schema and does not transfer existing records. Stop the writer, transfer a consistent full snapshot to an empty destination, compare row counts, totals by scope, generations, watermarks and manifest hashes and shadow read before enabling one writer and its backup chain. Reverse-sync new commits before rollback.
