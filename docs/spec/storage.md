# Registry and ledger storage

The executable [SQLite v1 schema](../../crates/moe-next/migrations/001.sql) is the column and key contract. UTC timestamps are integer seconds. Counts and revisions are checked signed 64-bit integers. Use local disk, WAL, synchronous FULL, bounded busy timeout, one serialized writer and BEGIN IMMEDIATE. Keep read connections read-only. Never copy a live main file without its WAL. Take consistent online backups of the whole database including audit and migration evidence.

## Atomic mutations

[Migration 002](../../crates/moe-next/migrations/002.sql) indexes command history. The upgrade transaction trims historical heartbeat receipts to the newest 32 per actor. Each subsequent heartbeat trims its own partition in the same transaction. The SQLite rowid breaks ties between writes within one second. Enrollment, grants and operator changes are retained permanently. The PostgreSQL adapter must provide an equivalent monotonic insertion sequence.

Address policy applies to pending, active and draining records. Historical retired endpoints remain readable after a CIDR change and cannot become targets again. Weight is a checked nonzero 16-bit value on both ingress and database readback.

RegistryStore reads the latest open row of each node. Every mutation matches a quoted revision and an actor-scoped key. In one transaction check command_log for replay, re-read state, validate identity and transition, consume any credential_grants entry, close the prior interval, insert its replacement and persist the receipt. Replay returns the original receipt. Reject a different request under the same key. Heartbeats update node_status_cache and audit without advancing inventory revision. Health is independent of lifecycle. A rejected command commits nothing.

`pending → active ⇄ draining → retired`. Deleting pending records also creates a terminal retired revision. Preserve node IDs, instance IDs, credential ownership and source history. Reserve the private endpoint until retired. Activation requires verified independent provenance. Ambiguous clones require offline reconciliation. Capture the operator's evidence reference in the reason. Draining maintains collection until no traffic and confirmed tail delivery. Use the intersection of each revision interval, its active collection segment and the UTC hour for expected seconds. Adjacent writes in one second may yield an empty interval. Reject clock regression. Never multiply traffic by weight.

## Future ledger writer

LedgerStore currently serves read-only watermarks and gaps. Phase B adds independent, idempotent anchor_evidence and anchor_receipts writes. Match instance and generation, through_sample_seq ≥ sample_seq and last_second ≥ sampled_at_s. Reject conflicting duplicates, pending imports, null lifetime, missing receipt or missing hour. Require at least eight persisted consecutive UTC hour anchors for six-hour outage recovery. Evidence never implies full scrape coverage.

Phase C freezes migration_manifests at a common hour T. Deduplicate inherited histories (shared H plus each proven independent post-H increment). Use same-tick lifetime C for base_offset and process P for the delta origin. Atomically initialize lifetime_totals and settlement_watermarks at T, generation zero. Identical manifests replay, conflicting ones block. Advance collecting → verified → initialized → shadow → serving, blocking on missing evidence. Compare in shadow for seven days and catch the frozen legacy high-water value before cutover.

Coalesce status and open hourly_rollups after 5 s quiet, 60 s age or 500 keys. Recompute the last 48 h at ten past the hour by instance, generation and process start. Count only site counters, isolate resets and block gaps over two scrape intervals, uncovered restarts or queued tails. Never zero-fill. Seal a contiguous complete [W,B) at least 48 h old. Check old generation, watermark, overflow and all = sum(disjoint sites) for all scopes in one transaction. Re-read generation on uncertain commit. Publish after off-site receipt for the same generation. Keep 12 months of detail and prune only below every relevant watermark. Use approved unique corrections for late proven increments. Never reopen sealed hours.

## PostgreSQL adapter contract

Phase A ships SQLite only. Implement the same traits and keys on PostgreSQL with BIGINT seconds and counts, TEXT identifiers, CHECK constraints, partial unique indexes and schema versions in a migrations table. Use private TLS on 5432, serialize command keys and lock node and scope rows in lexical order with SELECT FOR UPDATE. Use a repeatable read transaction for related reads. Stop the writer, transfer a consistent full snapshot to an empty destination, compare row counts, totals by scope, generations, watermarks and manifest hashes and shadow read before enabling one writer and its backup chain. Reverse-sync new commits before rollback.
