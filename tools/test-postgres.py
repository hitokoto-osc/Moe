"""Run the HTTP process suite against an isolated loopback PostgreSQL cluster.

No existing database, service, user or credentials are used. Requires PostgreSQL
binaries on PATH or a working pg_config. Run without OS root privileges.
"""
import csv
from contextlib import contextmanager
import io
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import sys
import tempfile
import unittest
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tests"))
import test_registry as suite


@contextmanager
def password_input(password):
    """initdb needs a readable path. Use a one-use pipe on both platforms."""
    if os.name != "nt":
        yield "/dev/stdin", password + "\n"
        return
    import msvcrt
    from multiprocessing.connection import Listener
    from multiprocessing.reduction import duplicate
    from threading import Thread

    with Listener(family="AF_PIPE") as listener:
        def write():
            with listener.accept() as client:
                handle = duplicate(client.fileno())
                fd = msvcrt.open_osfhandle(handle, os.O_WRONLY | os.O_BINARY)
                with os.fdopen(fd, "wb") as pipe:
                    pipe.write((password + "\n").encode("ascii"))
        thread = Thread(target=write, daemon=True)
        thread.start()
        yield listener.address, None
        thread.join(timeout=5)


class Cluster:
    def __init__(self, directory):
        initdb = shutil.which("initdb")
        self.bin = (Path(initdb).parent if initdb else
                    Path(subprocess.check_output(["pg_config", "--bindir"], text=True).strip()))
        self.root = Path(directory)
        self.data = self.root / "data"
        self.password = secrets.token_hex(32)
        self.port = suite.port()
        self.env = {k: v for k, v in os.environ.items() if not k.upper().startswith("PG")}
        self.env.update(PGHOST="127.0.0.1", PGPORT=str(self.port), PGUSER="moetest",
                        PGPASSWORD=self.password, PGDATABASE="postgres", PGCONNECT_TIMEOUT="5")

    def run(self, name, *args, stdin=None):
        command = [self.bin / (name + suite.EXE), *args]
        flags = subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0
        # A detached postgres inherits pg_ctl handles on Windows. Do not wait
        # for EOF on its pipes after pg_ctl itself has returned.
        output = subprocess.DEVNULL if name == "pg_ctl" else subprocess.PIPE
        result = subprocess.run(command, env=self.env, cwd=self.root, input=stdin, text=True,
                                stdout=output, stderr=output, timeout=60, creationflags=flags)
        if result.returncode:
            detail = (result.stderr or "").replace(self.password, "[redacted]")
            raise RuntimeError(f"{name} failed: {detail}")
        return result.stdout

    def __enter__(self):
        with password_input(self.password) as (path, stdin):
            self.run("initdb", "-D", self.data, "-U", "moetest", "--encoding=UTF8", "--no-locale",
                     "--auth=scram-sha-256", "--pwfile", path, stdin=stdin)
        options = f"-h 127.0.0.1 -p {self.port}"
        if os.name != "nt":
            options += " -k ."
        self.run("pg_ctl", "-D", self.data, "-o", options, "-l", self.root / "server.log",
                 "-w", "start")
        return self

    def __exit__(self, *_):
        self.run("pg_ctl", "-D", self.data, "-m", "fast", "-w", "stop")

    def create(self):
        name = "moe_" + secrets.token_hex(8)
        self.run("createdb", "-w", name)
        return f"postgres://moetest:{self.password}@127.0.0.1:{self.port}/{name}?sslmode=disable"

    def inspect(self, database, statement):
        name = urlsplit(database).path.removeprefix("/")
        output = self.run("psql", "-X", "-w", "-v", "ON_ERROR_STOP=1", "-qt", "--csv",
                          "-d", name, "-c", statement)
        return [tuple(int(v) if v.isdecimal() else v or None for v in row)
                for row in csv.reader(io.StringIO(output))]


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="moe-pg-") as tmp, Cluster(tmp) as pg:
        suite.Process.postgres = pg
        tests = unittest.defaultTestLoader.loadTestsFromModule(suite)
        run = unittest.TextTestRunner(verbosity=2).run(tests)
        sys.exit(0 if run.wasSuccessful() else 1)
