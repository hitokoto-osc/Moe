CREATE TABLE node_registry (
    node_id TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    name TEXT NOT NULL, legacy_name TEXT, region TEXT NOT NULL,
    server_id TEXT NOT NULL, instance_id TEXT NOT NULL,
    snapshot_addr TEXT NOT NULL, metrics_target TEXT NOT NULL,
    mode TEXT NOT NULL CHECK (mode IN ('edge_push','central_scrape')),
    weight INTEGER NOT NULL CHECK (weight BETWEEN 1 AND 65535),
    public INTEGER NOT NULL CHECK (public IN (0,1)),
    auth_fp TEXT NOT NULL, source_id TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('pending','active','draining','retired')),
    valid_from INTEGER NOT NULL CHECK (valid_from >= 0),
    valid_to INTEGER CHECK (valid_to >= valid_from),
    active_at INTEGER, drained_at INTEGER, retired_at INTEGER,
    changed_by TEXT NOT NULL, reason TEXT NOT NULL,
    PRIMARY KEY (node_id,revision)
) STRICT;
CREATE UNIQUE INDEX current_node ON node_registry(node_id) WHERE valid_to IS NULL;
CREATE UNIQUE INDEX unique_instance ON node_registry(instance_id) WHERE valid_to IS NULL;
CREATE UNIQUE INDEX unique_source ON node_registry(source_id) WHERE valid_to IS NULL;
CREATE UNIQUE INDEX unique_endpoint ON node_registry(snapshot_addr)
    WHERE valid_to IS NULL AND state != 'retired';
CREATE UNIQUE INDEX unique_leaf ON node_registry(auth_fp) WHERE valid_to IS NULL;

CREATE TABLE credential_grants (
    token_hash TEXT PRIMARY KEY, node_id TEXT NOT NULL, instance_id TEXT NOT NULL,
    source_id TEXT NOT NULL, auth_fp TEXT NOT NULL, snapshot_addr TEXT NOT NULL,
    expires_at INTEGER NOT NULL, consumed_at INTEGER, revoked_at INTEGER
) STRICT;
CREATE TABLE node_credentials (
    auth_fp TEXT PRIMARY KEY, node_id TEXT NOT NULL, expires_at INTEGER
) STRICT;
CREATE TABLE node_status_cache (
    node_id TEXT PRIMARY KEY, heartbeat_at INTEGER, version TEXT,
    last_ok INTEGER, down_since INTEGER, as_of INTEGER, payload TEXT,
    durable_at INTEGER, revision INTEGER NOT NULL DEFAULT 0 CHECK (revision >= 0)
) STRICT;
CREATE TABLE command_log (
    actor TEXT NOT NULL, command_key TEXT NOT NULL, digest TEXT NOT NULL,
    node_id TEXT NOT NULL, action TEXT NOT NULL, reason TEXT NOT NULL,
    before_revision INTEGER NOT NULL CHECK (before_revision >= 0),
    after_revision INTEGER NOT NULL CHECK (after_revision >= before_revision),
    receipt TEXT NOT NULL, committed_at INTEGER NOT NULL,
    PRIMARY KEY (actor,command_key)
) STRICT;
CREATE UNIQUE INDEX enrollment_audit ON command_log(node_id) WHERE action IN ('register','create');

CREATE TABLE migration_manifests (
    migration_id TEXT PRIMARY KEY, manifest_hash TEXT NOT NULL UNIQUE,
    cutover INTEGER NOT NULL CHECK (cutover >= 0 AND cutover % 3600 = 0),
    manifest TEXT NOT NULL, UNIQUE (migration_id,manifest_hash)
) STRICT;
CREATE TABLE anchor_evidence (
    node_id TEXT NOT NULL, instance_id TEXT NOT NULL,
    generation INTEGER NOT NULL CHECK (generation >= 0),
    sampled_at_s INTEGER NOT NULL CHECK (sampled_at_s >= 0 AND sampled_at_s % 3600 = 0),
    sample_seq INTEGER NOT NULL CHECK (sample_seq >= 0),
    lifetime TEXT NOT NULL, process TEXT NOT NULL, evidence_hash TEXT NOT NULL,
    PRIMARY KEY (node_id,instance_id,generation,sampled_at_s)
) STRICT;
CREATE TABLE anchor_receipts (
    node_id TEXT NOT NULL, instance_id TEXT NOT NULL,
    generation INTEGER NOT NULL CHECK (generation >= 0),
    sequence INTEGER NOT NULL CHECK (sequence >= 0),
    through_sample_seq INTEGER NOT NULL CHECK (through_sample_seq >= 0),
    last_second INTEGER NOT NULL CHECK (last_second >= 0),
    PRIMARY KEY (node_id,instance_id,generation,sequence)
) STRICT;
CREATE TABLE hourly_rollups (
    node_id TEXT NOT NULL, site TEXT NOT NULL, hour_utc INTEGER NOT NULL CHECK (hour_utc >= 0 AND hour_utc % 3600 = 0),
    delta INTEGER NOT NULL CHECK (delta >= 0),
    observed_s INTEGER NOT NULL CHECK (observed_s BETWEEN 0 AND expected_s),
    expected_s INTEGER NOT NULL CHECK (expected_s BETWEEN 0 AND 3600),
    resets INTEGER NOT NULL CHECK (resets >= 0), estimated INTEGER NOT NULL CHECK (estimated IN (0,1)),
    revision INTEGER NOT NULL CHECK (revision >= 0), finalizable INTEGER NOT NULL CHECK (finalizable IN (0,1)),
    updated_at INTEGER NOT NULL, PRIMARY KEY (node_id,site,hour_utc)
) STRICT;
CREATE TABLE lifetime_totals (
    scope TEXT PRIMARY KEY, base_offset INTEGER NOT NULL CHECK (base_offset >= 0),
    archived_total INTEGER NOT NULL CHECK (archived_total >= base_offset), updated_at INTEGER NOT NULL
) STRICT;
CREATE TABLE settlement_watermarks (
    scope TEXT PRIMARY KEY REFERENCES lifetime_totals(scope),
    sealed_before INTEGER NOT NULL CHECK (sealed_before >= 0 AND sealed_before % 3600 = 0),
    generation INTEGER NOT NULL CHECK (generation >= 0),
    migration_id TEXT NOT NULL, manifest_hash TEXT NOT NULL,
    FOREIGN KEY (migration_id,manifest_hash) REFERENCES migration_manifests(migration_id,manifest_hash)
) STRICT;
CREATE TABLE corrections (
    correction_id TEXT PRIMARY KEY, scope TEXT NOT NULL REFERENCES lifetime_totals(scope),
    amount INTEGER NOT NULL CHECK (amount > 0), evidence_hash TEXT NOT NULL,
    approved_by TEXT NOT NULL, generation INTEGER NOT NULL CHECK (generation >= 0)
) STRICT;
PRAGMA user_version = 1;
