"""Offline process tests. Each case has a fresh database and disposable identities."""
import base64
import concurrent.futures
import datetime
import hashlib
import http.client
import json
import os
from pathlib import Path
import re
import secrets
import signal
import socket
import sqlite3
import subprocess
import struct
import tempfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread
from urllib.parse import urlsplit, parse_qs
import time
import unittest
import uuid
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec

ROOT = Path(__file__).resolve().parents[1]
BIN = ROOT / "target/debug"
EXE = ".exe" if os.name == "nt" else ""
ADMIN = "/admin/api/v1"
NODES = ADMIN + "/nodes"
SD = "/internal/sd/targets"
REG = "/internal/registry/register"
BEAT = "/internal/registry/heartbeat"
ORIGIN = "https://control.example.invalid"
INSTANCE = "0123456789abcdef0123456789abcdef"


def port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


CAPTURE = ROOT / "tests/fixtures/fc4e981"
STAT = "/v1/statistic"
HOUR = int(time.time()) // 3600 * 3600


def snapshot(peer=1, pending=False):
    base = json.loads((CAPTURE / "inputs.json").read_text())[peer - 1]
    now = int(time.time())
    hour = HOUR
    instance = INSTANCE if peer == 1 else INSTANCE[::-1]

    def sample(generation, seq, at):
        counts = dict(all=1000, sites={"v1.hitokoto.cn": 998, "other": 2})
        return dict(instance_id=instance, generation=generation, sample_seq=seq, sampled_at_s=at,
                    lifetime=counts, process=counts, pending_import=False)

    anchors = []
    for i in range(12):
        # Eleven anchors share a historical batch. A restart reset the sequence.
        if i < 11:
            receipt = dict(generation=1, sequence=70, through_sample_seq=90, last_second=hour-3600)
        else:
            receipt = dict(generation=2, sequence=1, through_sample_seq=1, last_second=hour)
        anchors.append(dict(sample(receipt["generation"], 80+i if i < 11 else 1,
                                   hour-(11-i)*3600), durable=receipt))
    return dict(base, schema_version=1, pending_import=pending, system_sampled_at_s=now,
                sample=sample(2, 4, now), anchors=anchors,
                durable=dict(generation=2, sequence=2, through_sample_seq=3, last_second=now))


class Process(unittest.TestCase):
    multiple = False
    fixture = False
    postgres = None
    issuer = None

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.database = (self.postgres.create() if self.postgres else "sqlite://moe.db")
        self.public = port()
        self.ingest = port()
        self.control = port()
        while self.public == self.control:
            self.control = port()
        self.key, self.session, self.central = (secrets.token_hex(32) for _ in range(3))
        self.fp = secrets.token_hex(32)
        self.addr = "127.0.0.1:9443" if self.fixture else "10.24.0.1:9443"
        sample = (ROOT / "crates/moe-next/config.example.yml").read_text(encoding="utf-8")
        if self.fixture:
            self.write_snapshot(1, snapshot())
        if self.multiple:
            (self.dir / "multiple").touch()
            self.write_snapshot(2, snapshot(2))
            sample = sample.replace("additional_cidrs: []", "additional_cidrs: [127.0.0.2/32]")
        (self.dir / "config.yml").write_text(sample, encoding="utf-8")
        self.prepare_database()
        self.start()
        self.addCleanup(self.stop)
        self.csrf = self.get(ADMIN + "/session")["csrf_token"]

    def prepare_database(self):
        """Most process tests exercise a new, empty database."""

    def write_snapshot(self, peer, payload):
        tmp = self.dir / "next.json"
        tmp.write_text(json.dumps(payload))
        tmp.replace(self.dir / f"127.0.0.{peer}.json")

    def start(self, **overrides):
        env = {k: v for k, v in os.environ.items() if not k.startswith("MOE_")}
        env.update(MOE_GATEWAY_KEY=self.key, MOE_PUBLIC__PORT=str(self.public),
                   MOE_INTERNAL__PORT=str(self.control),
                   MOE_INGEST__LISTEN=f"127.0.0.1:{self.ingest}",
                   MOE_SECURITY__CENTRAL_FINGERPRINT=self.central)
        if isinstance(self, (Registry, Issuance)):
            certs = Certificates()
            certs.make_issuer()
            env.update(MOE_PROBE_PEM=certs.issuer, MOE_PROBE_CA_PEM=certs.chain)
        if self.issuer is not None:
            env["MOE_ISSUER_CA_PEM"] = self.issuer
        if self.fixture:
            env["MOE_SECURITY__ALLOWED_CIDR"] = "127.0.0.1/32"
        if self.postgres:
            env["MOE_DATABASE"] = self.database
        env.update(overrides)
        program = "examples/fixture" if self.fixture else "moe"
        self.proc = subprocess.Popen([BIN / (program + EXE)], cwd=self.dir, env=env,
                                     stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        for _ in range(200):
            if self.proc.poll() is not None:
                self.proc.communicate()
                self.fail("process exited during startup")
            try:
                self.get("/healthz", public=True)
                if self.fixture:
                    self.fp = self.proc.stdout.readline().decode().strip()
                if self.multiple:
                    self.fp2 = self.proc.stdout.readline().decode().strip()
                return
            except OSError:
                time.sleep(.03)
        self.stop()
        self.fail("startup timed out")

    def stop(self):
        if self.proc.poll() is None:
            self.proc.terminate()
        out, err = self.proc.communicate(timeout=15)
        if self.key.encode() in out + err or b"PRIVATE KEY" in out + err:
            self.fail("credential in process output")
        return out, err

    def sql(self, statement):
        if self.postgres:
            return self.postgres.inspect(self.database, statement)
        db = sqlite3.connect(self.dir / "moe.db")
        try:
            with db:
                return db.execute(statement).fetchall()
        finally:
            db.close()

    def migrate(self, direction, count):
        result = subprocess.run([BIN / ("migration" + EXE), direction], cwd=self.dir,
                                env=dict(os.environ, MOE_DATABASE=self.database),
                                capture_output=True, timeout=20)
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stdout.decode().strip(), f"Applied migrations: {count}")

    def headers(self, role="admin", subject=None, fp=None):
        if not role:
            return {}
        h = {"X-Moe-Gateway-Key": self.key, "X-Moe-Subject": subject or
             ("n01" if role == "node" else "operator"), "X-Moe-Role": role}
        if role in ("admin", "viewer"):
            h["X-Moe-Session"] = self.session
        else:
            h["X-Moe-Fingerprint"] = fp or (self.central if role == "central" else self.fp)
        return h

    def req(self, method, path, expected=200, data=None, public=False, role="admin",
            subject=None, fp=None, extra=None, raw=False):
        headers = self.headers(role, subject, fp)
        headers.update(extra or {})
        conn = http.client.HTTPConnection("127.0.0.1", self.public if public else self.control, timeout=6)
        try:
            body = None
            if data is not None:
                body = json.dumps(data)
                headers["Content-Type"] = "application/json"
            conn.request(method, path, body, headers)
            response = conn.getresponse()
            payload = response.read()
            if path.endswith("/issue"):
                self.assertEqual(response.getheader("Cache-Control"), "no-store")
                if response.status != 200 and b"PRIVATE KEY" in payload:
                    self.fail("credential in failure response")
            if isinstance(expected, tuple):
                self.assertIn(response.status, expected, f"{method} {path} status")
            else:
                self.assertEqual(response.status, expected, f"{method} {path} status")
            if raw or not payload:
                return payload
            self.assertIn("application/json", response.getheader("Content-Type", ""))
            return json.loads(payload)
        finally:
            conn.close()

    def get(self, path, **opts):
        return self.req("GET", path, **opts)

    def change(self, path, rev, data, method="POST", key=None, extra=None, **opts):
        h = {"Idempotency-Key": key or secrets.token_hex(16), "Origin": ORIGIN,
             "X-CSRF-Token": self.csrf}
        if rev is not None:
            h["If-Match"] = f'"{rev}"'
        h.update(extra or {})
        return self.req(method, path, data=data, extra=h, **opts)

    def enrollment(self, **fields):
        e = dict(node_id="n01", name="Taipei 01", region="TW", server_id="tw01",
                 instance_id=INSTANCE, source_id="disk-01", snapshot_addr=self.addr,
                 mode="central_scrape", weight=1, public=True, reason="install")
        return e | fields

    def new_edge(self, node="n01"):
        entry = self.enrollment(mode="edge_push", node_id=node, source_id="disk-" + node)
        del entry["snapshot_addr"], entry["instance_id"]
        self.change(NODES, 0, entry)
        response = self.change(f"{NODES}/{node}/issue-token", 1, dict(reason="install"))
        self.assertTrue(re.fullmatch(r"moe_nt_" + re.escape(node) + "_[a-f0-9]{64}", response["token"]))
        digest = hashlib.sha256(response["token"].encode()).hexdigest()
        self.assertTrue((digest, "push_token") in self.sql("SELECT auth_fp,kind FROM node_credentials"))
        return response["token"]

    def report(self, token, payload, expected=204, path="/ingest/v1/snapshot", **extra):
        h = {"Authorization": "Bearer " + token, "Content-Type": "application/json"} | extra
        conn = http.client.HTTPConnection("127.0.0.1", self.ingest, timeout=5)
        try:
            conn.request("POST", path, body=json.dumps(payload), headers=h)
            res = conn.getresponse()
            self.assertEqual(res.status, expected)
            self.assertFalse(token.encode() in res.read())
        finally:
            conn.close()

    def manual(self, **fields):
        return dict(self.enrollment(**fields), auth_fp=self.fp)


class IngestUpgrade(Process):
    def prepare_database(self):
        result = subprocess.run([BIN / ("examples/registry_v220" + EXE)], cwd=self.dir,
                                env=dict(os.environ, MOE_TEST_DATABASE=self.database),
                                capture_output=True, timeout=20)
        self.assertEqual(result.returncode, 0)
        self.assertEqual(self.sql("SELECT count(*) FROM seaql_migrations"), [(4,)])
        if self.postgres:
            # Dropping even an empty column fails when a view depends on it.
            self.sql("CREATE VIEW existing_endpoints AS SELECT instance_id, snapshot_addr, "
                     "auth_fp FROM node_registry")
            self.sql("CREATE INDEX existing_idx ON node_registry (instance_id, snapshot_addr)")
        self.sql(f"""INSERT INTO node_registry
            (node_id, revision, name, region, server_id, instance_id, snapshot_addr, metrics_target,
             mode, weight, public, auth_fp, source_id, state, valid_from, changed_by, reason)
            VALUES ('n01', 1, 'Taipei', 'TW', 'tw01', '{INSTANCE}', '{self.addr}', '{self.addr}',
                    'central_scrape', 1, 1, '{self.fp}', 'disk-01', 'pending', 1, 'admin', 'install')""")
        self.sql(f"INSERT INTO node_credentials (node_id, auth_fp) VALUES ('n01', '{self.fp}')")
        self.sql("""INSERT INTO command_log
            (actor, command_key, digest, node_id, action, reason, before_revision, after_revision,
             receipt, committed_at)
            VALUES ('admin', 'initial', 'fixture', 'n01', 'create', 'install', 0, 1,
                    '{"node_id":"n01","revision":1,"state":"pending"}', 1)""")

    def test_upgrade_v220(self):
        self.assertEqual(self.sql("SELECT count(*) FROM seaql_migrations"), [(5,)])
        projection = "SELECT instance_id, snapshot_addr, auth_fp FROM "
        expected = [(INSTANCE, self.addr, self.fp)]
        self.assertEqual(self.sql(projection + "node_registry"), expected)
        self.assertEqual(self.sql("SELECT kind FROM node_credentials"), [("mtls_cert",)])
        if self.postgres:
            self.assertEqual(self.sql(projection + "existing_endpoints"), expected)
            self.assertEqual(self.sql("SELECT count(*) FROM pg_indexes WHERE tablename = "
                                      "'node_registry' AND indexname = 'existing_idx'"), [(1,)])
        self.stop()
        self.migrate("down", 4)
        self.assertEqual(self.sql(projection + "node_registry"), expected)
        self.migrate("up", 5)
        self.start()
        self.csrf = self.get(ADMIN + "/session")["csrf_token"]
        self.assertEqual(self.get(NODES + "/n01")["instance_id"], INSTANCE)
        self.new_edge("n02")
        self.assertEqual(self.sql(projection + "node_registry WHERE node_id = 'n02' AND revision = 1"),
                         [(None, None, None)])

    def test_failed_upgrade_is_atomic_and_redacted(self):
        self.stop()
        self.migrate("down", 4)
        self.sql("ALTER TABLE node_credentials ADD COLUMN kind TEXT")
        env = {k: v for k, v in os.environ.items() if not k.startswith("MOE_")}
        env.update(MOE_NEXT_DATABASE=self.database, MOE_GATEWAY_KEY=self.key,
                   MOE_PUBLIC__PORT=str(self.public), MOE_INTERNAL__PORT=str(self.control),
                   MOE_INGEST__LISTEN=f"127.0.0.1:{self.ingest}")
        for program, args in [("moe", []), ("migration", ["up"])]:
            result = subprocess.run([BIN / (program + EXE), *args], env=env, cwd=self.dir,
                                    capture_output=True, timeout=20)
            self.assertNotEqual(result.returncode, 0)
            self.assertTrue(b"migrate failed" in result.stderr)
            if self.postgres:
                self.assertTrue(b"SQLSTATE 42701" in result.stderr)
            for value in (self.key, self.database, "127.0.0.1", "moetest", urlsplit(self.database).password):
                if value:
                    self.assertFalse(value.encode() in result.stdout + result.stderr)
            self.assertEqual(self.sql("SELECT count(*) FROM seaql_migrations"), [(4,)])
        self.sql("ALTER TABLE node_credentials DROP COLUMN kind")
        self.migrate("up", 5)


class Logging(Process):
    ready = b"public, internal and ingest listeners ready"

    def start(self, **overrides):
        overrides.setdefault("MOE_LOGGING__FILE__ENABLED", "false")
        super().start(**overrides)

    def test_stdout_and_filter(self):
        out, err = self.stop()
        self.assertTrue(self.ready in out)
        self.assertFalse(err)
        self.assertFalse((self.dir / "log").exists())
        self.start(MOE_LOGGING__LEVEL="warn")
        out, _ = self.stop()
        self.assertFalse(self.ready in out)
        self.start(MOE_LOGGING__FORMAT="json")
        out, _ = self.stop()
        self.assertTrue(any(json.loads(line)["fields"]["message"].encode() == self.ready
                            for line in out.splitlines()))

    def test_file_only_creates_directory_before_rotation(self):
        self.stop()
        directory = self.dir / "nested" / "events"
        self.start(MOE_LOGGING__STDOUT="false", MOE_LOGGING__FILE__ENABLED="true",
                   MOE_LOGGING__FILE__DIR="nested/events", MOE_LOGGING__FILE__MAX_FILES="2")
        for _ in range(100):
            if any(self.ready in file.read_bytes() for file in directory.glob("moe.log.*")):
                break
            time.sleep(.02)
        else:
            self.fail("no startup event in the daily log")
        out, err = self.stop()
        self.assertFalse(out)
        self.assertFalse(b"Error reading the log directory/files" in err)
        self.assertFalse(err)

    def test_sqlite_creates_decoded_parent(self):
        if self.postgres:
            self.skipTest("SQLite path handling")
        self.stop()
        self.start(MOE_DATABASE="sqlite://state/new%20folder/moe.db?mode=rwc")
        self.assertTrue((self.dir / "state" / "new folder" / "moe.db").is_file())


class Registry(Process):
    def test_issuer_disabled(self):
        self.assertFalse(self.get(ADMIN + "/session")["ca_issuer_enabled"])
        self.change(NODES, 0, self.manual())
        self.change(NODES + "/n01/issue", 1, {"reason": "disabled"}, expected=503)
        self.assertEqual(self.get(NODES + "/n01")["revision"], 1)

    def test_migration_roundtrip(self):
        self.stop()
        self.migrate("up", 5)
        self.migrate("up", 5)
        self.migrate("down", 4)
        self.migrate("down", 3)
        self.migrate("down", 2)
        self.migrate("down", 1)
        self.migrate("down", 0)
        self.migrate("up", 5)
        self.start()
        self.assertEqual(self.sql("SELECT count(*) FROM seaql_migrations"), [(5,)])
        if not self.postgres:
            tables = self.sql("PRAGMA table_list")
            self.assertEqual(sum(row[-1] for row in tables), 13)
        self.change(NODES, 0, self.manual())
        self.assertEqual(self.get(NODES + "/n01")["revision"], 1)

    def test_reject_unknown_roles_duplicate_headers_and_invalid_csrf(self):
        for role in ("Admin", "node,admin", "anonymous"):
            self.get(NODES, role=role, expected=403)
            self.get(SD, role=role, expected=403)
        for tag in ("*", 'W/"0"', '"00"', '"0","1"', '"-1"'):
            self.change(NODES, 0, self.manual(), extra={"If-Match": tag}, expected=400)
        for token in (secrets.token_hex(32), "g" * 64):
            self.change(NODES, 0, self.manual(), extra={"X-CSRF-Token": token}, expected=403)
        self.change(NODES, 0, self.manual(), extra={"Origin": ORIGIN + "/"}, expected=403)
        conn = http.client.HTTPConnection("127.0.0.1", self.control, timeout=6)
        try:
            conn.putrequest("GET", NODES)
            for name, value in self.headers().items():
                conn.putheader(name, value)
            conn.putheader("X-Moe-Role", "admin")
            conn.endheaders()
            self.assertEqual(conn.getresponse().status, 401)
        finally:
            conn.close()
        self.assertEqual(self.get(NODES), [])

    def test_heartbeat_retention_preserves_enrollment_and_replay(self):
        self.change(NODES, 0, self.manual())
        beat = dict(node_id="n01", instance_id=INSTANCE, version="3.0.1", reason="tick")
        for i in range(40):
            self.change(BEAT, 1, beat, role="node", key=f"heartbeat-{i}")
        self.change(BEAT, 1, beat, role="node", key="heartbeat-8")
        self.change(BEAT, 1, dict(beat, version="different"), role="node",
                    key="heartbeat-39", expected=409)
        self.assertEqual(self.sql("SELECT action,count(*) FROM command_log GROUP BY action ORDER BY action"),
                         [("create", 1), ("heartbeat", 32)])
        self.assertEqual(self.sql("SELECT command_key FROM command_log WHERE action='heartbeat' "
                                  "ORDER BY heartbeat_seq LIMIT 1"), [("heartbeat-8",)])
        if self.postgres:
            self.stop()
            self.start()
            self.change(BEAT, 1, beat, role="node", key="heartbeat-39")
            self.assertEqual(self.sql("SELECT count(*) FROM command_log"), [(33,)])
            return
        # Exercise upgrade of an existing v1 database with more than one replay window.
        self.stop()
        self.migrate("down", 4)
        self.migrate("down", 3)
        self.migrate("down", 2)
        self.migrate("down", 1)
        self.sql("DROP TABLE seaql_migrations")
        self.sql("PRAGMA user_version = 1")
        self.sql("INSERT INTO command_log SELECT actor,'older-' || command_key,digest,node_id,"
                 "action,reason,before_revision,after_revision,receipt,committed_at "
                 "FROM command_log WHERE action='heartbeat'")
        self.start()
        self.assertEqual(self.sql("SELECT count(*) FROM seaql_migrations"), [(5,)])
        self.assertEqual(self.sql("SELECT action,count(*) FROM command_log GROUP BY action ORDER BY action"),
                         [("create", 1), ("heartbeat", 32)])
        self.assertEqual(self.get(NODES + "/n01")["revision"], 1)

    def test_retired_endpoint_does_not_poison_new_cidr(self):
        self.change(NODES, 0, self.manual(weight=65535))
        self.assertEqual(self.get(NODES + "/n01")["weight"], 65535)
        self.change(NODES + "/n01", 1, {"reason": "site closed"}, method="DELETE")
        self.stop()
        config = self.dir / "config.yml"
        config.write_text(config.read_text(encoding="utf-8").replace("10.24.0.0", "10.25.0.0"),
                          encoding="utf-8")
        self.start()
        self.assertEqual(self.get(NODES + "/n01")["state"], "retired")
        self.assertEqual(self.get(SD, role="central"), [])
        self.get(SD, role="node", expected=403)
        self.change(NODES, 0, self.manual(node_id="n02"), expected=400)

    def test_routes_auth_csrf_and_shell(self):
        self.get(NODES, expected=404, public=True)
        self.get(SD, expected=404, public=True)
        self.get("/v2/statistic", public=True, expected=503)
        self.get("/admin/ui", expected=401, role=None)
        self.get("/admin/ui", expected=307)
        self.get(SD, role="admin", expected=403)
        self.get(SD, role="central", fp=self.fp, expected=403)
        self.get(NODES, role="node", expected=403)
        self.get(NODES, role="viewer")
        self.change(NODES, 0, self.manual(), expected=403, role="viewer")
        for extra in ({"Origin": "https://invalid.test"}, {"X-CSRF-Token": ""},
                      {"X-Moe-Session": "other"}):
            self.change(NODES, 0, self.manual(), extra=extra, expected=403)
        if (ROOT / "webui/dist/client/_shell.html").exists():
            page = self.get("/admin/ui/", raw=True)
            assets = re.findall(rb'/admin/ui/assets/[\w.-]+\.(?:css|js)', page)
            self.assertGreaterEqual(len(set(assets)), 2)
            for url in set(assets):
                self.assertTrue(self.get(url.decode(), raw=True))
                self.get(url.decode(), role=None, expected=401)
        else:
            self.get("/admin/ui/", expected=503)
        self.get("/admin/ui/", expected=404, public=True)
        self.get("/status", expected=404)
        self.get("/status/", expected=404)
        root_json = self.get("/", public=True, role=None,
                             extra={"Accept": "text/html,application/xhtml+xml"})
        self.assertEqual(root_json["code"], 200)
        self.assertIn("build_info", root_json["data"])
        conn = http.client.HTTPConnection("127.0.0.1", self.public, timeout=3)
        try:
            conn.request("GET", "/status")
            resp = conn.getresponse()
            resp.read()
            self.assertEqual(resp.status, 307)
            self.assertEqual(resp.getheader("Location"), "/status/")
            self.assertEqual(resp.getheader("X-Content-Type-Options"), "nosniff")
            self.assertIn("default-src 'self'", resp.getheader("Content-Security-Policy") or "")
        finally:
            conn.close()
        if (ROOT / "status-ui/dist/index.html").exists():
            page = self.get("/status/", public=True, role=None, raw=True)
            assets = re.findall(rb'/status/assets/[\w.-]+\.(?:css|js|svg|woff2)', page)
            self.assertGreaterEqual(len(set(assets)), 2)
            for url in set(assets):
                self.assertTrue(self.get(url.decode(), public=True, role=None, raw=True))
        else:
            self.get("/status/", public=True, role=None, expected=503)

    def test_enrollment_replay_clone_and_heartbeat(self):
        secret = secrets.token_hex(32)
        grant = {k: self.enrollment()[k] for k in
                 ("node_id", "source_id", "instance_id", "snapshot_addr", "reason")}
        grant.update(auth_fp=self.fp, token_hash=hashlib.sha256(secret.encode()).hexdigest(),
                     expires_at=int(time.time()) + 300)
        self.change(ADMIN + "/grants", 0, grant)
        opts = dict(role="node", extra={"Authorization": "Bearer " + secret}, key="register-1")
        self.change(REG, 0, self.enrollment(), expected=403, subject="n02", **opts)
        self.change(REG, 0, self.enrollment(), expected=403, fp=self.central, **opts)
        self.change(REG, 0, self.enrollment(source_id="other"), expected=403, **opts)
        self.assertEqual(self.sql("SELECT count(consumed_at) FROM credential_grants"), [(0,)])
        result = self.change(REG, 0, self.enrollment(), expected=202, **opts)
        self.assertEqual(result, {"node_id": "n01", "revision": 1, "state": "pending"})
        self.assertEqual(self.change(REG, 0, self.enrollment(), expected=202, **opts), result)
        self.change(REG, 0, self.enrollment(name="other"), expected=409, **opts)
        self.change(REG, 0, self.enrollment(), expected=412, **(opts | {"key": "register-2"}))
        self.assertEqual(self.get(SD, role="node"), [])
        self.assertEqual(self.get(SD, role="central"), [])
        clone = self.manual(node_id="n02", source_id="disk-02", snapshot_addr="10.24.0.2:9443")
        clone["auth_fp"] = secrets.token_hex(32)
        self.change(NODES, 0, clone, expected=409)
        self.assertEqual(self.sql("SELECT count(*) FROM node_credentials"), [(1,)])
        heartbeat = dict(node_id="n01", instance_id=INSTANCE, version="3.0.1", reason="tick")
        self.change(BEAT, 1, heartbeat, role="node", fp=self.central, expected=403)
        self.change(BEAT, 1, heartbeat, role="node")
        self.assertEqual(self.get(NODES + "/n01")["version"], "3.0.1")
        self.assertEqual(self.sql("SELECT count(*) FROM command_log"), [(3,)])
        if secret in str(self.sql("SELECT * FROM command_log")):
            self.fail("bootstrap secret in audit")

    def test_changes_are_atomic_and_persistent(self):
        self.change(NODES, None, self.manual(), expected=428)
        self.change(NODES, 0, self.manual(), extra={"Idempotency-Key": ""}, expected=400)
        for data in [self.manual(weight=0), self.manual(node_id="a/b"),
                     self.manual(snapshot_addr="8.8.8.8:9443"), self.manual(snapshot_addr="10.24.0.2:80")]:
            self.change(NODES, 0, data, expected=400)
        self.change(NODES, 0, self.manual())
        url = NODES + "/n01"
        patch = dict(name="Changed", region="TW", public=False, weight=2, reason="update")
        with concurrent.futures.ThreadPoolExecutor(4) as pool:
            results = list(pool.map(lambda _: self.change(url, 1, patch, "PATCH", key="parallel"), range(6)))
        self.assertTrue(all(r["revision"] == 2 for r in results))
        self.assertEqual(self.change(url, 1, patch, "PATCH", expected=412)["revision"], 2)
        self.change(url + "/drain", 2, {"reason": "test"}, expected=409)
        self.change(url + "/approve", 2, {"reason": "test", "source_verified": True}, expected=503)
        self.change(url + "/rotate", 2, {"reason": "renew", "auth_fp": self.central})
        self.get(SD, role="node")
        self.sql("UPDATE node_credentials SET expires_at=0 WHERE expires_at IS NOT NULL")
        self.get(SD, role="node", expected=403)
        self.change(url, 3, {"reason": "cancel"}, method="DELETE")
        self.stop()
        self.start()
        self.assertEqual(self.get(url)["state"], "retired")
        self.assertEqual(self.sql("SELECT count(*) FROM command_log"), [(4,)])
        if not self.postgres:
            self.assertEqual(self.sql("PRAGMA journal_mode"), [("wal",)])
        self.assertEqual(self.get(ADMIN + "/watermarks"), [])
        self.assertEqual(self.get(ADMIN + "/gaps"), [])

    def test_sd_does_not_clear_on_failure(self):
        self.change(NODES, 0, self.manual())
        self.sql("DROP TABLE node_registry")
        self.get(SD, expected=503, role="central")
        self.get(SD, expected=503, role="node")
        self.get("/healthz", public=True)

    def test_clone_failure_rolls_back_consumption_and_audit(self):
        self.change(NODES, 0, self.manual())
        clone = self.enrollment(node_id="n02", source_id="disk-02", snapshot_addr="10.24.0.2:9443")
        token = secrets.token_hex(32)
        leaf = secrets.token_hex(32)
        grant = {k: clone[k] for k in ("node_id", "source_id", "instance_id", "snapshot_addr", "reason")}
        grant.update(auth_fp=leaf, token_hash=hashlib.sha256(token.encode()).hexdigest(),
                     expires_at=int(time.time()) + 300)
        self.change(ADMIN + "/grants", 0, grant)
        self.change(REG, 0, clone, role="node", subject="n02", fp=leaf, expected=409,
                    extra={"Authorization": "Bearer " + token})
        self.assertEqual(self.sql("SELECT count(consumed_at) FROM credential_grants"), [(0,)])
        self.assertEqual(self.sql("SELECT count(*) FROM node_credentials"), [(1,)])
        self.assertEqual(self.sql("SELECT count(*) FROM command_log"), [(2,)])

    @unittest.skipIf(os.name == "nt", "POSIX SIGTERM")
    def test_sigterm(self):
        self.proc.send_signal(signal.SIGTERM)
        self.assertEqual(self.proc.wait(timeout=12), 0)


class Certificates:
    """No key material is written to the fixture directory or passed on argv."""

    def make_issuer(self):
        def name(value):
            return x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, value)])

        def ca(subject, parent, public_key, signing_key):
            now = datetime.datetime.now(datetime.timezone.utc)
            return (x509.CertificateBuilder().subject_name(name(subject)).issuer_name(name(parent))
                    .public_key(public_key).serial_number(x509.random_serial_number())
                    .not_valid_before(now - datetime.timedelta(minutes=1))
                    .not_valid_after(now + datetime.timedelta(days=900))
                    .add_extension(x509.BasicConstraints(ca=True, path_length=None), critical=True)
                    .sign(signing_key, hashes.SHA256()))

        root_key = ec.generate_private_key(ec.SECP256R1())
        root = ca("Test root", "Test root", root_key.public_key(), root_key)
        key = ec.generate_private_key(ec.SECP256R1())
        self.ca = ca("Node issuer", "Test root", key.public_key(), root_key)
        pem = serialization.Encoding.PEM
        self.chain = (self.ca.public_bytes(pem) + root.public_bytes(pem)).decode()
        self.issuer = self.chain + key.private_bytes(
            pem, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()).decode()


class Startup(Certificates, unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.sample = (ROOT / "crates/moe-next/config.example.yml").read_text(encoding="utf-8")
        self.make_issuer()
        (self.dir / "ca.pem").write_text(self.chain, encoding="ascii")

    def check(self, field=None, *, config=None, launch=False, **overrides):
        (self.dir / "config.yml").write_text(config or self.sample, encoding="utf-8")
        env = {k: v for k, v in os.environ.items() if not k.startswith("MOE_")}
        command = [BIN / ("moe" + EXE)]
        if not launch:
            command.append("--check-config")
        result = subprocess.run(command, cwd=self.dir, env=env | overrides, capture_output=True, timeout=10)
        output = result.stdout + result.stderr + b"".join(
            path.read_bytes() for path in (self.dir / "log").glob("moe.log*"))
        # Never print captured output or the inputs, even when an assertion fails.
        for marker in ("redaction-marker", "-----BEGIN", "PRIVATE KEY", "control.example.invalid",
                       self.issuer.splitlines()[-2], base64.b64encode(self.issuer.encode()).decode()[:40]):
            self.assertFalse(marker.encode() in output)
        for value in overrides.values():
            value = value.strip().strip("'\"")
            if len(value) >= 16:
                self.assertFalse(value.encode() in output)
        if field is None:
            self.assertEqual(result.returncode, 0)
        else:
            self.assertNotEqual(result.returncode, 0)
            self.assertTrue(f"Moe: invalid config: {field} (".encode() in result.stderr, field)
        return result.stderr

    def test_legacy_overrides_and_canonical_diagnostics(self):
        current = dict(MOE_GATEWAY_KEY=secrets.token_hex(32), MOE_SECURITY__ORIGIN=ORIGIN,
                       MOE_DATABASE="sqlite://moe.db", MOE_PUBLIC__PORT="8088",
                       MOE_LOGGING__LEVEL="warn", MOE_LOGGING__FILE__ENABLED="false",
                       MOE_PROBE_CA_PEM=base64.b64encode(self.chain.encode()).decode(),
                       MOE_PROBE_PEM=self.issuer.replace("\n", r"\n"), MOE_ISSUER_CA_PEM=self.issuer)
        legacy = {key.replace("MOE_", "MOE_NEXT_", 1): f" '{value}' " for key, value in current.items()}
        self.check(**legacy)
        self.check(**legacy, **dict.fromkeys(current, ' "" '))
        self.check(**current, **dict.fromkeys(legacy, "'redaction-marker"))
        self.check("MOE_GATEWAY_KEY", **legacy, MOE_GATEWAY_KEY="redaction-marker")
        self.check("MOE_DATABASE", **legacy, MOE_DATABASE="redaction-marker")
        self.check("MOE_LOGGING__LEVEL", MOE_NEXT_LOGGING__LEVEL="redaction-marker")
        self.check("MOE_PROBE_CA_PEM", MOE_NEXT_PROBE_CA_PEM="redaction-marker")
        self.check("MOE_SECURITY__ORIGIN", MOE_NEXT_SECURITY__ORIGIN="redaction-marker")
        self.check(
            MOE_PUBLIC_PORT="8080",
            MOE_CONTROL_PORT="8081",
            MOE_INGEST_PORT="8082",
            MOE_WRITE_URL=ORIGIN,
            MOE_PUSH_URL=ORIGIN,
        )

    def test_migration_url_fallback(self):
        env = {k: v for k, v in os.environ.items() if not k.startswith("MOE_")}
        for primary, fallback, expected in [
            ("'sqlite://current.db'", "'redaction-marker", "current.db"),
            ("", '"sqlite://legacy.db"', "legacy.db"),
        ]:
            result = subprocess.run([BIN / ("migration" + EXE), "up"], cwd=self.dir, timeout=20,
                                    env=dict(env, MOE_DATABASE=primary, MOE_NEXT_DATABASE=fallback),
                                    capture_output=True)
            self.assertEqual(result.returncode, 0)
            self.assertTrue((self.dir / expected).is_file())
            self.assertFalse(b"redaction-marker" in result.stdout + result.stderr)

    def test_file_and_override_diagnostics(self):
        for old, field in [(ORIGIN, "security.origin"), ("8081", "internal.port"),
                           ("10.24.0.0/16", "security.allowed_cidr"), ("sqlite://moe.db", "database"),
                           ("victoria_metrics", "tsdb.backend")]:
            self.check(field, config=self.sample.replace(old, "redaction-marker"))
        self.check("security.origin", config=self.sample.replace("  origin: " + ORIGIN, ""))
        self.check("config.yml", config="redaction-marker: [")
        self.check("config.yml", config=self.sample + "\nredaction-marker: true\n")
        for name in ("DATABASE", "PUBLIC__PORT", "SECURITY__ORIGIN", "TSDB__HOST",
                     "SECURITY__CENTRAL_FINGERPRINT", "INTERNAL__ALLOW_NON_LOOPBACK"):
            field = "MOE_" + name
            self.check(field, **{field: "https://redaction-marker.invalid/path"})
        self.check("MOE_INTERNAL__HOST", MOE_INTERNAL__HOST="0.0.0.0")
        self.check(MOE_INTERNAL__HOST="0.0.0.0", MOE_INTERNAL__ALLOW_NON_LOOPBACK="true")

    def test_logging_diagnostics_and_side_effects(self):
        self.check("logging.level", config=self.sample.replace("level: info", "level: redaction-marker"))
        for field in ("LEVEL", "FORMAT", "STDOUT", "FILE__ENABLED", "FILE__MAX_FILES"):
            key = "MOE_LOGGING__" + field
            self.check(key, **{key: "redaction-marker"})
        self.check("MOE_LOGGING__FILE__MAX_FILES", MOE_LOGGING__FILE__MAX_FILES="0")
        self.check("MOE_LOGGING__FILE__DIR", MOE_LOGGING__FILE__DIR="")
        self.check(MOE_LOGGING__FILE__DIR="missing/log", MOE_DATABASE="sqlite://missing/db")
        self.assertFalse((self.dir / "missing").exists())
        (self.dir / "redaction-marker").touch()
        self.check("MOE_LOGGING__FILE__DIR", launch=True,
                   MOE_LOGGING__FILE__DIR="redaction-marker/log")
        for url, stage in [("sqlite://redaction-marker/db", b"directory failed"),
                           (f"postgresql://redaction-marker@127.0.0.1:{port()}/missing", b"connect failed")]:
            err = self.check("MOE_DATABASE", launch=True, MOE_DATABASE=url,
                             MOE_GATEWAY_KEY=secrets.token_hex(32), MOE_PUBLIC__PORT=str(port()),
                             MOE_INGEST__LISTEN=f"127.0.0.1:{port()}", MOE_INTERNAL__PORT=str(port()))
            self.assertTrue(stage in err)
            self.assertFalse(b"127.0.0.1" in err)

    def test_startup_credentials(self):
        self.check("MOE_GATEWAY_KEY", launch=True)
        self.check("MOE_GATEWAY_KEY", launch=True, MOE_GATEWAY_KEY=secrets.token_hex(31))
        self.check("MOE_GATEWAY_KEY", MOE_GATEWAY_KEY="AA" + secrets.token_hex(31))
        self.check("MOE_PROBE_PEM", launch=True, MOE_SECURITY__PROBE_CA="ca.pem")
        self.check("security.probe_ca", launch=True, MOE_PROBE_PEM=self.issuer)
        self.check("MOE_SECURITY__PROBE_CA", launch=True, MOE_PROBE_PEM=self.issuer,
                   MOE_SECURITY__PROBE_CA="redaction-marker.pem")
        self.check(MOE_SECURITY__PROBE_CA="ca.pem")  # offline template, no credentials
        (self.dir / "ca.pem").write_text("redaction-marker", encoding="ascii")
        self.check("MOE_SECURITY__PROBE_CA", MOE_PROBE_PEM=self.issuer,
                   MOE_SECURITY__PROBE_CA="ca.pem")

    def test_pem_transports(self):
        for bundle in (self.issuer, self.issuer.replace("\n", r"\n"), self.issuer.replace("\n", r"\r\n"),
                       base64.b64encode(self.issuer.encode()).decode()):
            self.check(MOE_PROBE_PEM=bundle, MOE_SECURITY__PROBE_CA="ca.pem",
                       MOE_ISSUER_CA_PEM=bundle)

    def test_inline_ca_precedes_missing_file(self):
        sample = self.sample.replace("# probe_ca: /run/identity/ca.pem",
                                     "probe_ca: /run/identity/snapshot-ca.pem")
        self.check("security.probe_ca", config=sample, MOE_PROBE_PEM=self.issuer)
        for ca in (self.chain, self.chain.replace("\n", r"\n"), self.chain.replace("\n", r"\r\n"),
                   base64.b64encode(self.chain.encode()).decode()):
            self.check(config=sample, MOE_PROBE_CA_PEM=ca, MOE_PROBE_PEM=self.issuer)
        # Normal startup must reach the gateway check without opening the missing file.
        self.check("MOE_GATEWAY_KEY", config=sample, launch=True,
                   MOE_PROBE_CA_PEM=self.chain, MOE_PROBE_PEM=self.issuer)
        self.check("MOE_PROBE_PEM", launch=True, MOE_PROBE_CA_PEM=self.chain)
        self.check(MOE_PROBE_CA_PEM=self.chain)
        for empty in ("", "  ", '""'):
            self.check(MOE_PROBE_CA_PEM=empty, MOE_SECURITY__PROBE_CA="ca.pem",
                       MOE_PROBE_PEM=self.issuer)

    def test_invalid_inline_ca_never_falls_back_to_file(self):
        for bad in ("redaction-marker!", r"-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----",
                    base64.b64encode(b"redaction-marker").decode(), self.issuer):
            self.check("MOE_PROBE_CA_PEM", MOE_PROBE_CA_PEM=bad)
            self.check("MOE_PROBE_CA_PEM", launch=True, MOE_PROBE_CA_PEM=bad,
                       MOE_SECURITY__PROBE_CA="ca.pem", MOE_PROBE_PEM=self.issuer)

    def test_env_quoting(self):
        values = dict(MOE_PROBE_CA_PEM=base64.b64encode(self.chain.encode()).decode(),
                      MOE_GATEWAY_KEY=secrets.token_hex(32), MOE_ISSUER_CA_PEM=self.issuer,
                      MOE_PROBE_PEM=self.issuer.replace("\n", r"\n"), MOE_SECURITY__ORIGIN=ORIGIN,
                      MOE_DATABASE="sqlite://moe.db", MOE_PUBLIC__PORT="8080")
        for quote in ('"', "'"):
            self.check(**{k: f"  {quote}{v}{quote}  " for k, v in values.items()})
        for name, value in values.items():
            self.check(name, **(values | {name: '"' + value}))
            self.check(name, **(values | {name: value + "'"}))
        self.check("MOE_GATEWAY_KEY", MOE_GATEWAY_KEY='"redaction-marker"')
        self.check("MOE_SECURITY__ORIGIN", MOE_SECURITY__ORIGIN=f"""'"{ORIGIN}"'""")

    def test_bad_pem_fails_closed(self):
        wrong_key = ec.generate_private_key(ec.SECP256R1()).private_bytes(
            serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
        for bundle in ("redaction-marker!", r"-----BEGIN CERTIFICATE-----\nredaction-marker\n",
                       base64.b64encode(b"\xff").decode(), base64.b64encode(self.chain.encode()).decode(),
                       self.chain + wrong_key.decode()):
            self.check("MOE_ISSUER_CA_PEM", launch=True, MOE_ISSUER_CA_PEM=bundle)
            self.check("MOE_PROBE_PEM", launch=True, MOE_PROBE_PEM=bundle,
                       MOE_SECURITY__PROBE_CA="ca.pem")


class Issuance(Certificates, Process):
    path = NODES + "/n01/issue"

    def setUp(self):
        self.make_issuer()
        super().setUp()
        self.assertTrue(self.get(ADMIN + "/session")["ca_issuer_enabled"])
        self.change(NODES, 0, self.manual())

    def test_issue_and_rotate(self):
        request = {"reason": "enroll"}
        result = self.change(self.path, 1, request, key="issue-once")
        self.assertEqual(result["receipt"], dict(node_id="n01", revision=2, state="pending"))
        leaf = x509.load_pem_x509_certificate(result["certificate_pem"].encode())
        leaf.verify_directly_issued_by(self.ca)
        self.assertTrue(result["ca_chain_pem"].splitlines() == self.chain.splitlines())
        key = serialization.load_pem_private_key(result["private_key_pem"].encode(), None)
        self.assertIsInstance(key.curve, ec.SECP256R1)
        self.assertTrue(key.public_key() == leaf.public_key())
        self.assertEqual(leaf.subject.rfc4514_string(), "CN=n01")
        names = leaf.extensions.get_extension_for_class(x509.SubjectAlternativeName).value
        self.assertEqual(names.get_values_for_type(x509.UniformResourceIdentifier), ["spiffe://moe/node/n01"])
        self.assertEqual([str(ip) for ip in names.get_values_for_type(x509.IPAddress)], ["10.24.0.1"])
        eku = leaf.extensions.get_extension_for_class(x509.ExtendedKeyUsage).value
        self.assertEqual(set(eku), {x509.ExtendedKeyUsageOID.SERVER_AUTH, x509.ExtendedKeyUsageOID.CLIENT_AUTH})
        self.assertEqual(result["not_before"], int(leaf.not_valid_before_utc.timestamp()))
        self.assertEqual(result["not_after"], int(leaf.not_valid_after_utc.timestamp()))
        self.assertEqual(result["not_after"] - result["not_before"], 365 * 86400)
        fp = leaf.fingerprint(hashes.SHA256()).hex()
        self.assertEqual(fp, result["fingerprint"])
        self.assertEqual(self.get(NODES + "/n01")["auth_fp"], fp)
        self.change(self.path, 1, request, key="issue-once", expected=412)
        self.change(self.path, 2, request, key="issue-once", expected=409)
        self.assertEqual(self.sql("SELECT count(*) FROM node_credentials"), [(2,)])
        # Seed an approved node without opening a real private-network TLS listener.
        self.sql("UPDATE node_registry SET state='active', active_at=valid_from WHERE revision=2")
        second = self.change(self.path, 2, dict(reason="renew", validity_days=1))
        self.assertEqual(second["receipt"], dict(node_id="n01", revision=3, state="active"))
        self.assertEqual(second["not_after"] - second["not_before"], 86400)
        self.assertNotEqual(second["fingerprint"], fp)
        self.get(SD, role="node", fp=fp)
        self.get(SD, role="node", fp=second["fingerprint"])
        self.assertEqual(self.sql("SELECT count(*) FROM node_credentials WHERE expires_at IS NULL"), [(1,)])
        self.assertEqual(self.sql("SELECT count(*) FROM command_log WHERE reason IN ('enroll','renew')"), [(2,)])
        self.assertEqual(self.sql("SELECT count(*) FROM command_log WHERE receipt LIKE '%PRIVATE KEY%'"), [(0,)])
        self.assertEqual(self.sql("SELECT count(*) FROM node_credentials AS c JOIN command_log AS l "
                                  "ON c.expires_at = l.committed_at + 300 WHERE l.reason='renew' "
                                  f"AND c.auth_fp='{fp}'"), [(1,)])
        self.stop()
        for file in self.dir.rglob("*"):
            if file.is_file() and b"PRIVATE KEY" in file.read_bytes():
                self.fail("key material in registry, WAL or logs")

    def test_issue_requires_admin_and_current_revision(self):
        data = {"reason": "new"}
        self.change(self.path, 1, data, role="viewer", expected=403)
        self.change(self.path, 1, data, extra={"X-CSRF-Token": "bad"}, expected=403)
        self.change(self.path, 1, data, extra={"Origin": ORIGIN + "/"}, expected=403)
        self.change(self.path, None, data, expected=428)
        self.change(self.path, 0, data, expected=412)
        for value in (0, 826, -1, None):
            self.change(self.path, 1, dict(data, validity_days=value), expected=400)
        self.change(self.path, 1, dict(data, snapshot_addr="10.24.0.2:9443"), expected=400)
        self.change(NODES + "/n01", 1, data, method="DELETE")
        self.change(self.path, 2, data, expected=409)
        self.assertEqual(self.sql("SELECT count(*) FROM node_credentials"), [(1,)])

    def test_concurrent_issue_returns_only_one_key(self):
        def issue():
            return self.change(self.path, 1, {"reason": "retry"}, key="same-command",
                               expected=(200, 409, 412))

        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            results = [job.result() for job in [pool.submit(issue), pool.submit(issue)]]
        self.assertEqual(sum("private_key_pem" in result for result in results), 1)
        self.assertEqual(self.sql("SELECT count(*) FROM node_credentials"), [(2,)])
        self.assertEqual(self.sql("SELECT count(*) FROM command_log WHERE reason='retry'"), [(1,)])
        self.assertEqual(self.get(NODES + "/n01")["revision"], 2)

    def test_issuer_startup_rejects_invalid_pem(self):
        for bundle in ("", self.chain, "malformed"):
            env = {k: v for k, v in os.environ.items() if not k.startswith("MOE_")}
            env["MOE_ISSUER_CA_PEM"] = bundle
            check = subprocess.run([BIN / ("moe" + EXE), "--check-config"], cwd=self.dir,
                                   env=env, capture_output=True, timeout=15)
            self.assertNotEqual(check.returncode, 0)
            self.assertFalse(b"PRIVATE KEY" in check.stderr + check.stdout)


class Push(Process):
    url = NODES + "/n01"
    approval = dict(reason="verified", source_verified=True)

    def test_pending_bind_and_archive(self):
        self.stop()
        cfg = self.dir / "config.yml"
        cfg.write_text("\n".join(line for line in cfg.read_text().splitlines() if "allowed_cidr:" not in line))
        self.start()
        self.change(NODES, 0, self.manual(mode="edge_push"), expected=400)
        token = self.new_edge()
        self.assertEqual(self.get(self.url)["instance_id"], "")
        self.change(self.url + "/approve", 2, self.approval, expected=409)
        first = snapshot(pending=True)
        first["sample"].update(pending_import=True, lifetime=None, sample_seq=3)
        self.report(token, first)
        self.assertTrue(self.get(self.url)["preflight"]["pending_import"])
        self.change(self.url + "/approve", 2, self.approval, expected=409)
        data = snapshot()
        self.report(token, data)
        self.assertEqual(self.get(self.url)["preflight"]["lifetime_all"], 1000)
        self.assertEqual(self.sql("SELECT count(*) FROM anchor_evidence"), [(0,)])
        self.sql("UPDATE node_status_cache SET preflight_seen_at=0")
        self.change(self.url + "/approve", 2, self.approval, expected=409)
        data["sample"]["sample_seq"] = 5
        self.report(token, data)
        self.change(self.url + "/approve", 2, self.approval)
        self.assertEqual(self.get(self.url)["instance_id"], INSTANCE)
        self.assertEqual(self.get(SD, role="central"), [])
        data["sample"]["sample_seq"] = 6
        self.report(token, data)
        self.report(token, data)
        self.report(token, dict(data, version="3.2.9"), 409)
        deadline = time.monotonic() + 12
        while True:
            live = self.get(STAT, public=True, role=None, expected=(200, 503))
            if live.get("data", {}).get("children") == ["tw01"]:
                break
            self.assertLess(time.monotonic(), deadline)
            time.sleep(.25)
        self.report(token, snapshot())
        self.assertEqual(self.sql("SELECT count(*) FROM anchor_evidence"), [(12,)])
        self.assertEqual(self.sql("SELECT last_sample_seq FROM node_status_cache"), [(6,)])
        self.stop()
        self.start()
        self.report(token, dict(data, version="3.2.2"), 409)
        data["sample"]["sample_seq"] = 7
        self.report(token, data)
        data["anchors"] = []
        data["sample"]["instance_id"] = INSTANCE[::-1]
        self.report(token, data, 409)
        other = self.new_edge("n_02")
        self.report(other, snapshot())
        self.change(NODES+"/n_02/approve", 2, self.approval, expected=409)

    def test_pending_rekey_disposes_unapproved_candidate(self):
        old = self.new_edge()
        wrong = snapshot(2)
        wrong["server_id"] = "tw01"
        wrong["sample"]["sample_seq"] = 100
        self.report(old, wrong)
        note = dict(reason="correct candidate")
        new = self.change(self.url+"/issue-token", 2, note)["token"]
        self.assertIsNone(self.get(self.url)["preflight"])
        self.assertIsNone(self.get(self.url)["last_report_at"])
        self.report(new, snapshot())
        self.assertEqual(self.get(self.url)["preflight"]["instance_id"], INSTANCE)
        self.change(self.url+"/revoke-token", 3, note)
        self.assertEqual(self.sql("SELECT count(*) FROM node_status_cache"), [(0,)])
        fresh = self.change(self.url+"/issue-token", 4, note)["token"]
        self.report(fresh, wrong)
        self.change(self.url+"/approve", 5, self.approval)
        self.assertEqual(self.get(self.url)["instance_id"], INSTANCE[::-1])
        self.report(old, wrong, 401)
        self.report(new, snapshot(), 401)
        self.report(fresh, snapshot(), 409)

    def test_proof_rotation_and_replay_boundaries(self):
        token = self.new_edge()
        data = snapshot()
        self.report(token, data)
        self.change(self.url + "/rotate", 2, dict(reason="wrong kind", auth_fp=self.fp), expected=409)
        new = self.change(self.url + "/issue-token", 2, dict(reason="replace"))["token"]
        self.assertIsNone(self.get(self.url)["preflight"])
        self.change(self.url + "/approve", 3, self.approval, expected=409)
        data["sample"]["sample_seq"] += 1
        self.report(token, data, 401)
        self.report(new, data)
        self.change(self.url + "/approve", 3, self.approval)
        data["sample"]["sample_seq"] += 1
        self.report(new, data)
        self.change(self.url + "/drain", 4, dict(reason="maintenance"))
        data["sample"]["sample_seq"] += 1
        self.report(new, data)
        # Simulate an old persisted proof while the in-memory slot is fresh.
        self.sql("UPDATE node_status_cache SET preflight_seen_at=0")
        self.change(self.url + "/resume", 5, dict(reason="ready"), expected=409)
        data["sample"]["sample_seq"] += 1
        self.report(new, data)
        self.change(self.url + "/resume", 5, dict(reason="ready"))
        self.assertFalse(self.get(self.url)["offline"])
        data["sample"]["sample_seq"] += 1
        data["sample"]["sampled_at_s"] += 120
        self.report(new, data, 400)
        data["sample"]["sampled_at_s"] -= 240
        self.report(new, data, 400)
        self.change(self.url, 6, dict(mode="central_scrape", reason="switch"), "PATCH", expected=400)

    def test_isolation_and_rotation(self):
        self.stop()
        origin = secrets.token_hex(32)
        self.start(MOE_INGEST__ORIGIN_KEY=origin)
        token = self.new_edge()
        headers = {"X-Moe-Origin-Key": origin}
        data = snapshot()
        for path in (NODES, SD, BEAT, "/internal/write", "/admin/ui/"):
            self.report(token, data, 404, path, **headers)
        self.req("POST", "/ingest/v1/snapshot", expected=404, data=data)
        self.report(token, data, 401)
        self.report("invalid", data, 401, **(headers | self.headers("node")))
        self.report(token, data, **headers)
        self.change(self.url+"/approve", 2, self.approval)
        second = self.change(self.url+"/issue-token", 3, dict(reason="rotate"))["token"]
        self.assertFalse(token == second)
        self.assertEqual(self.sql("SELECT count(*) FROM node_credentials WHERE expires_at IS NOT NULL"), [(1,)])
        self.assertTrue(abs(self.sql("SELECT MAX(expires_at) FROM node_credentials")[0][0] - time.time() - 300) < 10)
        data["sample"]["sample_seq"] = 5
        self.report(token, data, **headers)
        self.report(second, data, **headers)
        self.change(self.url+"/revoke-token", 4, dict(reason="revoke"))
        for credential in (token, second):
            self.report(credential, data, 401, **headers)
        self.assertTrue(self.get(self.url)["offline"])


class Preflight(Process):
    fixture = True

    def exercise(self, mode):
        self.change(NODES, 0, self.manual(mode=mode))
        url = NODES + "/n01"
        approval = dict(reason="verified provenance", source_verified=True)
        self.change(url + "/approve", 1, dict(approval, source_verified=False), expected=409)
        self.write_snapshot(1, snapshot(pending=True))
        self.change(url + "/approve", 1, approval, expected=409)
        self.write_snapshot(1, snapshot())
        self.change(url + "/approve", 1, approval, key="approval")
        self.sql("UPDATE node_status_cache SET last_ok=0")
        self.assertTrue(self.get(url)["offline"])
        edge = mode == "edge_push"
        target = "127.0.0.1:9108" if edge else self.addr
        groups = [{"targets": [target], "labels": {
            "__meta_moe_node_id": "n01", "__meta_moe_mode": mode}}]
        role = "node" if edge else "central"
        self.assertEqual(self.get(SD, role=role), groups)
        self.assertEqual(self.get(ADMIN + "/targets" + ("?node_id=n01" if edge else "")), groups)
        self.assertEqual(self.get(SD, role="central" if edge else "node"), [])
        note = dict(reason="maintenance")
        self.change(url + "/drain", 2, note)
        self.assertEqual(self.get(SD, role=role), groups)
        self.sql("UPDATE node_status_cache SET down_since=1, last_error='timeout'")
        self.change(url + "/resume", 3, note)
        self.assertIsNone(self.get(url)["down_since"])
        self.assertIsNone(self.get(url)["last_error"])
        self.change(url + "/drain", 4, note)
        self.change(url + "/retire", 5, dict(note, traffic_stopped=True, tail_confirmed=False), expected=409)
        self.change(url + "/retire", 5, dict(note, traffic_stopped=True, tail_confirmed=True))
        self.assertEqual(self.get(SD, role=role), [])
        self.change(url + "/resume", 6, note, expected=409)
        self.assertEqual(self.change(url + "/approve", 1, approval, key="approval")["revision"], 2)
        self.assertEqual(self.sql("SELECT count(*) FROM command_log"), [(6,)])
        self.assertEqual(self.sql("SELECT count(*) FROM node_registry WHERE valid_to IS NULL"), [(1,)])

    def test_central(self):
        self.exercise("central_scrape")


class Collection(Process):
    fixture = multiple = True

    def recorded(self, case, path=STAT):
        expected = json.loads((CAPTURE / "responses.json").read_text())[case]
        conn = http.client.HTTPConnection("127.0.0.1", self.public, timeout=3)
        try:
            headers = {"Origin": ORIGIN}
            if case == "preflight":
                headers.update({"Access-Control-Request-Method": "GET",
                                "Access-Control-Request-Headers": "Content-Type"})
            conn.request("OPTIONS" if case == "preflight" else "GET", path, headers=headers)
            response = conn.getresponse()
            raw = response.read()
            self.assertEqual(response.status, expected["status"])
            for name, values in expected["headers"].items():
                if name not in ("Date", "Content-Length", "X-Request-Id"):
                    self.assertEqual(response.getheader(name), values[0], name)
            rid = response.getheader("X-Request-Id")
            self.assertEqual(uuid.UUID(rid).version, 4)
            if case == "preflight":
                self.assertIsNone(response.getheader("Content-Type"))
                self.assertEqual(raw, b"")
                return
            body = json.loads(raw)
            want = expected["body"]
            self.assertLess(abs(body["ts"] - time.time()*1000), 3000)
            want.update(ts=body["ts"], request_id=rid)
            data = body["data"]
            if case == "root":
                build = data["build_info"]
                self.assertEqual(build.keys(), want["data"]["build_info"].keys())
                self.assertEqual(build["generated_by"], "rustc")
                want["data"]["build_info"] = build
            elif "last_updated" in want["data"]:
                self.assertLessEqual(data["last_updated"], body["ts"])
                want["data"]["last_updated"] = data["last_updated"]
                want["data"]["down_server"].sort(key=lambda item: item["id"], reverse=True)
                for actual, old in zip(data["down_server"], want["data"]["down_server"]):
                    self.assertLess(abs(actual["start_timestamp"] - time.time()*1000), 60000)
                    old["start_timestamp"] = actual["start_timestamp"]
            self.assertEqual(body, want)
            return data
        finally:
            conn.close()

    def next_round(self, last=0):
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            data = self.get(STAT, public=True, role=None)["data"]
            if data.get("last_updated", 0) > last:
                return data["last_updated"]
            time.sleep(.1)
        self.fail("no fresh snapshot")

    def test_public_compatibility_and_archive(self):
        self.recorded("root", "/")
        self.recorded("ping", "/v1/ping")
        self.recorded("preflight")
        self.recorded("miss")
        self.change(NODES, 0, self.manual(name="Taipei"))
        self.change(NODES, 0, dict(self.enrollment(node_id="n02", server_id="hk02", name="Hong Kong",
                    instance_id=INSTANCE[::-1], source_id="disk-02", snapshot_addr="127.0.0.2:9443"),
                    auth_fp=self.fp2))
        for node in ("n02", "n01"):
            self.change(f"{NODES}/{node}/approve", 1, dict(reason="approved", source_verified=True))
        second = NODES + "/n02"
        self.change(second + "/drain", 2, dict(reason="maintenance"))
        # Both TLS handlers must enter the barrier within the one-second deadline.
        for peer in (1, 2):
            (self.dir / f"127.0.0.{peer}.barrier").touch()
        last = self.next_round()
        self.recorded("online")
        self.assertEqual(self.get(STAT, public=True, role=None)["data"]["last_updated"], last)
        self.assertEqual(self.sql("SELECT generation, receipt_sequence, count(*) FROM anchor_evidence "
                                  "GROUP BY generation, receipt_sequence ORDER BY generation"),
                         [(1, 70, 22), (2, 1, 2)])
        self.assertEqual(self.sql("SELECT count(*) FROM anchor_receipts"), [(4,)])
        stall = self.dir / "127.0.0.2.stall"
        stall.touch()
        last = self.next_round(last)
        since = self.recorded("partial")["down_server"][0]["start_timestamp"]
        self.assertEqual(self.get(second)["last_error"], "timeout")
        self.assertEqual(self.get(second)["down_since"] * 1000, since)
        stall.unlink()
        (self.dir / "127.0.0.1.json").unlink()
        (self.dir / "127.0.0.2.json").unlink()
        last = self.next_round(last)
        self.assertEqual(self.recorded("down")["down_server"][1]["start_timestamp"], since)
        self.assertEqual(self.get(second)["last_error"], "transport")
        # Changed confirmed content cannot overwrite the first evidence.
        bad = snapshot(2)
        bad["anchors"][0]["process"] = dict(all=0, sites={"v1.hitokoto.cn": 0, "other": 0})
        self.write_snapshot(1, snapshot())
        self.write_snapshot(2, bad)
        last = self.next_round(last)
        self.recorded("partial")
        self.assertEqual(self.get(second)["last_error"], "evidence_conflict")
        self.write_snapshot(2, snapshot(2))
        last = self.next_round(last)
        self.recorded("online")
        self.assertIsNone(self.get(second)["down_since"])
        self.assertIsNone(self.get(second)["last_error"])
        self.assertEqual(self.sql("SELECT count(*) FROM anchor_evidence"), [(24,)])
        self.assertEqual(self.sql("SELECT count(*) FROM anchor_receipts"), [(4,)])
        self.change(second, 3, dict(reason="private", weight=1, region="HK", name="Hong Kong",
                                    public=False), method="PATCH")
        self.recorded("miss")
        self.next_round(last)
        private = self.get(STAT, public=True, role=None)["data"]
        self.assertEqual(private["children"], ["tw01"])
        self.assertEqual(private["down_server"], [])
        self.assertEqual(private["requests"]["all"]["total"], 1000)

V2 = "/v2/statistic"
CUT = HOUR - 56*3600
HOST = "v1.hitokoto.cn"


def vector(value):
    return dict(all=value, sites={HOST: value, "other": 0})


class MockVM(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.server.status != 204:
            self.send_error(503)
            return
        url = urlsplit(self.path)
        q = parse_qs(url.query)
        if url.path != "/api/v1/export" or 'node_id="n01"' not in q["match[]"][0]:
            self.send_error(400)
            return
        self.send_response(200)
        self.end_headers()
        start = int(q["start"][0])
        end = min(int(q["end"][0]), CUT+8*3600)
        times = [t for t in range(start, end+1, 15)
                 if not self.server.disconnected or not CUT+3600 <= t < CUT+7*3600]

        def line(name, values, **labels):
            metric = dict(__name__=name, node_id="n01", job="hitokoto", instance="n01", **labels)
            data = dict(metric=metric, timestamps=[t*1000 for t in times], values=values)
            self.wfile.write(json.dumps(data).encode()+b"\n")
        line("process_start_time_seconds", [CUT-86400]*len(times))
        line("hitokoto_site_requests_total", [70+(t-CUT)//360 for t in times], site=HOST)
        line("hitokoto_site_requests_total", [0]*len(times), site="other")

    def do_POST(self):
        if self.path != "/api/v1/write":
            self.send_error(404)
            return
        chunks = []
        if self.headers.get("Transfer-Encoding") == "chunked":
            while True:
                n = int(self.rfile.readline(), 16)
                chunks.append(self.rfile.read(n))
                self.rfile.readline()
                if n == 0:
                    break
        else:
            chunks.append(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.writes.append((self.headers, b"".join(chunks)))
        self.send_response(self.server.status)
        self.end_headers()


def remote_batch(ts, node=None):
    # Protobuf v1, one series and one sample in a literal Snappy block.
    def varint(n):
        return bytes([(n & 127) | 128]) + varint(n >> 7) if n >= 128 else bytes([n])

    def field(n, value):
        return bytes([n*8+2]) + varint(len(value)) + value

    labels = {"__name__": "hitokoto_site_requests_total", "site": HOST, "instance": "untrusted"}
    if node:
        labels["node_id"] = node
    entries = b"".join(field(1, field(1, k.encode())+field(2, v.encode())) for k, v in labels.items())
    sample = b"\x09"+struct.pack("<d", 7)+b"\x10"+varint(ts)
    raw = field(1, entries+field(2, sample))
    return varint(len(raw))+bytes([240, len(raw)-1])+raw


class Ledger(Process):
    fixture = multiple = True

    def setUp(self):
        self.vm = ThreadingHTTPServer(("127.0.0.1", 0), MockVM)
        self.vm.disconnected = True
        self.vm.writes = []
        self.vm.status = 204
        Thread(target=self.vm.serve_forever, daemon=True).start()
        self.addCleanup(self.vm.server_close)
        self.addCleanup(self.vm.shutdown)
        super().setUp()

    def start(self):
        file = self.dir / "config.yml"
        port = self.vm.server_port
        text = file.read_text().replace("read_port: 9081", f"read_port: {port}")
        text = text.replace("write_port: 8428", f"write_port: {port}")
        text = text.replace("# receipt: /run/moe/independent-publication.json", "receipt: receipt.json")
        file.write_text(text)
        super().start()

    def cli(self, command, data=None, fail=False):
        result = subprocess.run([BIN / ("moe" + EXE), "--"+command], cwd=self.dir,
                                env=dict(os.environ, MOE_DATABASE=self.database),
                                input=json.dumps(data).encode(), capture_output=True, timeout=30)
        if fail:
            self.assertNotEqual(result.returncode, 0)
            return
        self.assertEqual(result.returncode, 0, result.stderr.decode()[:100])
        return json.loads(result.stdout)

    def confirm(self, state):
        proof = dict(state=state, backup_hash="a"*64, confirmed_at=int(time.time()), drained_through=HOUR)
        (self.dir / "receipt.json").write_text(json.dumps(proof))

    def enroll(self):
        payload = self.ledger_snapshot()
        self.write_snapshot(1, payload)
        self.change(NODES, 0, self.manual())
        self.change(NODES+"/n01/approve", 1, dict(reason="verified", source_verified=True))

    def ledger_snapshot(self):
        payload = snapshot()
        payload["anchors"] = [
            dict(instance_id=INSTANCE, generation=1, sample_seq=i+1, sampled_at_s=CUT+i*3600,
                 pending_import=False, process=vector(70+i*10), lifetime=vector(1000+i*10),
                 durable=dict(generation=1, sequence=i+1, through_sample_seq=i+1,
                              last_second=CUT+i*3600)) for i in range(9)]
        payload["sample"]["lifetime"] = vector(1080)
        payload["sample"]["process"] = vector(0)
        return payload

    def test_push_replays_twelve_anchors_after_six_hour_outage(self):
        token = self.new_edge()
        data = self.ledger_snapshot()
        data["anchors"] = [dict(instance_id=INSTANCE, generation=1, sample_seq=i+1,
            sampled_at_s=CUT+(i-3)*3600, pending_import=False,
            process=vector(40+i*10), lifetime=vector(970+i*10),
            durable=dict(generation=1, sequence=i+1, through_sample_seq=i+1,
                         last_second=CUT+(i-3)*3600)) for i in range(12)]
        self.report(token, data)
        self.change(NODES+"/n01/approve", 2, dict(reason="verified", source_verified=True))
        data["sample"]["sample_seq"] += 1
        self.report(token, data)
        self.assertEqual(self.sql("SELECT count(*) FROM anchor_evidence"), [(12,)])
        self.stop()
        # Simulate the enrollment history before the fixture's closed UTC hours.
        self.sql(f"UPDATE node_registry SET valid_from={CUT-10800},valid_to={CUT-7200} WHERE revision=1")
        self.sql(f"UPDATE node_registry SET valid_from={CUT-7200},valid_to={CUT-3600} WHERE revision=2")
        self.sql(f"UPDATE node_registry SET valid_from={CUT-3600},active_at={CUT-3600} WHERE revision=3")
        plan = dict(migration_id="push-replay", cutover=CUT, approved_by="reviewer",
                    sources={"n01":"disk-n01"}, evidence_hash="d"*64)
        baseline = self.cli("freeze", plan)
        self.confirm(baseline)
        first = self.cli("reconcile")
        self.assertEqual(first["sealed_before"], CUT+3600)
        self.vm.disconnected = False
        self.confirm(first)
        final = self.cli("reconcile")
        self.assertEqual((final["sealed_before"], final["totals"]["all"]), (CUT+8*3600, 1080))
        self.confirm(final)
        self.assertEqual(self.cli("verify-recovery"), final)

    def test_remote_write(self):
        token = self.new_edge()
        self.report(token, snapshot())
        self.change(NODES+"/n01/approve", 2, dict(reason="verified", source_verified=True))
        path = "/ingest/v1/write"

        def write(body, expected, role="node", fp=None):
            h = self.headers(role, fp=fp)
            h["Authorization"] = "Bearer " + token
            h.update({"Content-Type": "application/x-protobuf", "Content-Encoding": "snappy",
                      "X-Prometheus-Remote-Write-Version": "0.1.0"})
            internal = role == "central" or fp is not None
            conn = http.client.HTTPConnection("127.0.0.1", self.control if internal else self.ingest, timeout=5)
            try:
                conn.request("POST", "/internal/write" if internal else path, body=body, headers=h)
                res = conn.getresponse()
                res.read()
                self.assertEqual(res.status, expected)
            finally:
                conn.close()

        ts = int(time.time()*1000)
        batch = remote_batch(ts)
        write(batch, 403, fp="a"*64)
        write(remote_batch(ts-60000), 403)
        write(remote_batch(ts, "n02"), 403)
        write(remote_batch(ts, "n01"), 403, role="central")
        write(b"bad", 400)
        self.assertFalse(self.vm.writes)
        write(batch, 204)
        headers, body = self.vm.writes[0]
        self.assertNotIn("X-Moe-Gateway-Key", headers)
        self.assertEqual(headers["Content-Encoding"], "snappy")
        self.assertNotIn(b"untrusted", body)
        self.assertIn(b"n01", body)
        self.vm.status = 500
        write(batch, 503)
        self.assertEqual(self.sql("SELECT count(*) FROM lifetime_totals"), [(0,)])

    def test_missing_node_and_stale_denominator(self):
        self.enroll()
        self.change(NODES, 0, dict(self.enrollment(node_id="n02", server_id="hk02", name="Hong Kong",
                    instance_id=INSTANCE[::-1], source_id="disk-02", snapshot_addr="127.0.0.2:9443"),
                    auth_fp=self.fp2))
        self.change(NODES + "/n02/approve", 1, dict(reason="approved", source_verified=True))
        deadline = time.monotonic()+12
        while self.sql("SELECT count(*) FROM anchor_evidence WHERE node_id='n01'") != [(9,)]:
            self.assertLess(time.monotonic(), deadline)
            time.sleep(.3)
        self.stop()
        for node, active in (("n01", CUT-3600), ("n02", CUT+3600)):
            self.sql(f"UPDATE node_registry SET valid_from={active-3600}, valid_to={active} "
                     f"WHERE revision=1 AND node_id='{node}'")
            self.sql(f"UPDATE node_registry SET valid_from={active}, active_at={active} "
                     f"WHERE revision=2 AND node_id='{node}'")
        plan = dict(migration_id="partial", cutover=CUT, approved_by="reviewer",
                    sources={"n01": "disk-01"}, evidence_hash="e"*64)
        state = self.cli("freeze", plan)
        self.confirm(state)
        # Model a partial flush while the next TSDB read is unavailable.
        self.vm.status = 503
        rows = []
        for index in range(1, 5):
            for node in ("n01", "n02"):
                if node == "n02" and index == 1:
                    continue
                seconds = 3500 if node == "n02" and index == 2 else 3600
                ready = int(node != "n02" or index != 3)
                for site in state["totals"]:
                    if site == "all":
                        continue
                    delta = 10 if site == HOST else 0
                    rows.append(f"('{node}','{site}',{CUT+3600*index},{delta},{seconds},"
                                f"{seconds},0,{1-ready},1,{ready},{HOUR})")
        self.sql("INSERT INTO hourly_rollups (node_id,site,hour_utc,delta,observed_s,expected_s,"
                 "resets,estimated,revision,finalizable,updated_at) VALUES " + ",".join(rows))
        self.start()
        deadline = time.monotonic()+8
        while True:
            try:
                summary = self.get(V2, public=True, role=None)
                break
            except AssertionError:
                self.assertLess(time.monotonic(), deadline)
                time.sleep(.2)
        reasons = {g["from"]: g["reason"] for g in summary["gaps"]}
        self.assertEqual(reasons[CUT+3*3600], "missing_evidence")
        self.assertEqual(summary["estimated_total"], "1050")
        for site in ("all", HOST):
            q = f"{V2}?site={site}&from={CUT+3600}&to={CUT+5*3600}"
            data = self.get(q, public=True, role=None)
            self.assertEqual([p["delta"] for p in data["points"]], [None, None, None, "20"])
            self.assertEqual([p["expected_s"] for p in data["points"]], [7200]*4)
            self.assertEqual([p["observed_s"] for p in data["points"]], [3600, 7100, 7200, 7200])
            self.assertEqual([g["reason"] for g in data["gaps"]],
                             ["incomplete_coverage", "incomplete_coverage", "missing_evidence"])
            self.assertEqual(data["estimated_total"], "1050")

    def test_freeze_replay_backup_and_recovery(self):
        self.enroll()
        deadline = time.monotonic()+12
        while self.sql("SELECT count(*) FROM anchor_evidence") != [(9,)]:
            self.assertLess(time.monotonic(), deadline)
            time.sleep(.3)
        self.stop()
        # Reconstruct a committed active segment preceding the archived test hours.
        self.sql(f"UPDATE node_registry SET valid_from={CUT-7200}, valid_to={CUT-3600} WHERE revision=1")
        self.sql(f"UPDATE node_registry SET valid_from={CUT-3600}, active_at={CUT-3600} WHERE revision=2")
        plan = dict(migration_id="freeze-2026", cutover=CUT, approved_by="reviewer",
                    sources={"n01": "disk-01"}, evidence_hash="e"*64)
        self.sql("UPDATE anchor_receipts SET through_sample_seq=0 WHERE sequence=1")
        self.cli("freeze", plan, fail=True)
        self.assertEqual(self.sql("SELECT count(*) FROM migration_manifests"), [(0,)])
        self.sql("UPDATE anchor_receipts SET through_sample_seq=1 WHERE sequence=1")
        baseline = self.cli("freeze", plan)
        self.assertEqual(baseline["totals"]["all"], 1000)
        self.assertEqual(self.cli("freeze", plan), baseline)
        self.cli("freeze", dict(plan, cutover=CUT+3600), fail=True)
        self.assertEqual(self.cli("reconcile"), baseline)
        self.confirm(baseline)
        first = self.cli("reconcile")
        self.assertEqual((first["generation"], first["sealed_before"], first["totals"]["all"]),
                         (1, CUT+3600, 1010))
        self.vm.disconnected = False
        self.assertEqual(self.cli("reconcile"), first)
        self.confirm(first)
        final = self.cli("reconcile")
        self.assertEqual((final["generation"], final["sealed_before"], final["totals"]["all"]),
                         (2, CUT+8*3600, 1080))
        self.assertEqual(self.cli("reconcile"), final)
        self.assertEqual(self.cli("verify-recovery"), first)
        self.confirm(final)
        self.assertEqual(self.cli("reconcile"), final)
        self.confirm(dict(final, generation=final["generation"] + 1))
        self.cli("verify-recovery", fail=True)
        self.confirm(first)
        self.cli("verify-recovery", fail=True)
        self.confirm(final)
        correction = dict(correction_id="reviewed-tail", site=HOST, amount=4,
                          evidence_hash="b"*64, approved_by="operator")
        self.cli("correct", dict(correction, amount=2**63-1), fail=True)
        self.assertEqual(self.cli("inspect-ledger"), final)
        fixed = self.cli("correct", correction)
        self.assertEqual(fixed["totals"]["all"], 1084)
        self.assertEqual(self.cli("correct", correction), fixed)
        self.cli("correct", dict(correction, amount=8), fail=True)
        self.assertEqual(self.cli("freeze", plan), fixed)
        self.confirm(fixed)
        self.start()
        deadline = time.monotonic()+6
        while True:
            try:
                data = self.get(V2, public=True, role=None)
                break
            except AssertionError:
                self.assertLess(time.monotonic(), deadline)
                time.sleep(.2)
        self.assertEqual(data["total"], "1084")
        marks = self.get(ADMIN + "/watermarks")
        self.assertEqual(len(marks), 8)
        self.assertTrue(all(not row["awaiting_backup"] and row["published_generation"] == 3
                            for row in marks))
        self.assertTrue(self.get(ADMIN + "/gaps"))
        self.assertNotIn("points", data)
        url = f"{V2}?site={HOST}&from={CUT}&to={CUT+9*3600}"
        hourly = self.get(url, public=True, role=None)
        self.assertEqual([p["delta"] for p in hourly["points"]], ["10"]*8+[None])
        self.assertEqual(hourly["points"][0]["observed_s"], 3600)
        self.assertEqual(hourly["points"][0]["expected_s"], 3600)
        self.assertTrue(hourly["gaps"])
        for grain in ("day", "month"):
            period = self.get(url+"&grain="+grain, public=True, role=None)
            self.assertEqual(period["points"][0]["from"], CUT)
        for query in ("site=bad", "from=1", "promql=up", "grain=year", "site=all&site=all",
                      "from=0&to=2682000", "from=0&to=40003200&grain=month"):
            self.get(V2+"?"+query, expected=400, public=True, role=None)
