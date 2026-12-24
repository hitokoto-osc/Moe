"""Offline process tests. Each case has a fresh database and disposable identities."""
import concurrent.futures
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
import tempfile
import time
import unittest
import uuid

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

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.database = (self.postgres.create() if self.postgres else "sqlite://moe.db")
        self.public = port()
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
        self.start()
        self.addCleanup(self.stop)
        self.csrf = self.get(ADMIN + "/session")["csrf_token"]

    def write_snapshot(self, peer, payload):
        tmp = self.dir / "next.json"
        tmp.write_text(json.dumps(payload))
        tmp.replace(self.dir / f"127.0.0.{peer}.json")

    def start(self):
        env = {k: v for k, v in os.environ.items() if not k.startswith("MOE_NEXT_")}
        env.update(MOE_NEXT_GATEWAY_KEY=self.key, MOE_NEXT_PUBLIC__PORT=str(self.public),
                   MOE_NEXT_INTERNAL__PORT=str(self.control),
                   MOE_NEXT_SECURITY__CENTRAL_FINGERPRINT=self.central)
        if self.fixture:
            env["MOE_NEXT_SECURITY__ALLOWED_CIDR"] = "127.0.0.1/32"
        if self.postgres:
            env["MOE_NEXT_DATABASE"] = self.database
        program = "examples/fixture" if self.fixture else "moe-next"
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
        if self.key.encode() in out + err:
            self.fail("credential in process output")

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
                                env=dict(os.environ, MOE_NEXT_DATABASE=self.database),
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
                 mode="edge_push", weight=1, public=True, reason="install")
        return e | fields

    def manual(self, **fields):
        return dict(self.enrollment(**fields), auth_fp=self.fp)


class Registry(Process):
    def test_migration_roundtrip(self):
        self.stop()
        self.migrate("up", 3)
        self.migrate("up", 3)
        self.migrate("down", 2)
        self.migrate("down", 1)
        self.migrate("down", 0)
        self.migrate("up", 3)
        self.start()
        self.assertEqual(self.sql("SELECT count(*) FROM seaql_migrations"), [(3,)])
        if not self.postgres:
            tables = self.sql("PRAGMA table_list")
            self.assertEqual(sum(row[-1] for row in tables), 12)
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
        self.migrate("down", 2)
        self.migrate("down", 1)
        self.sql("DROP TABLE seaql_migrations")
        self.sql("PRAGMA user_version = 1")
        self.sql("INSERT INTO command_log SELECT actor,'older-' || command_key,digest,node_id,"
                 "action,reason,before_revision,after_revision,receipt,committed_at "
                 "FROM command_log WHERE action='heartbeat'")
        self.start()
        self.assertEqual(self.sql("SELECT count(*) FROM seaql_migrations"), [(3,)])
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
        self.assertEqual(self.get(SD, role="node"), [])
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
        self.sql("UPDATE node_status_cache SET heartbeat_at=0")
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
        self.change(url + "/resume", 3, note)
        self.change(url + "/drain", 4, note)
        self.change(url + "/retire", 5, dict(note, traffic_stopped=True, tail_confirmed=False), expected=409)
        self.change(url + "/retire", 5, dict(note, traffic_stopped=True, tail_confirmed=True))
        self.assertEqual(self.get(SD, role=role), [])
        self.change(url + "/resume", 6, note, expected=409)
        self.assertEqual(self.change(url + "/approve", 1, approval, key="approval")["revision"], 2)
        self.assertEqual(self.sql("SELECT count(*) FROM command_log"), [(6,)])
        self.assertEqual(self.sql("SELECT count(*) FROM node_registry WHERE valid_to IS NULL"), [(1,)])

    def test_edge(self):
        self.exercise("edge_push")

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
