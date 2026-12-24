"""Check the deployment templates without reading production .env or identity files."""

import os
import re
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[1]
COMPOSE = ROOT / "deploy/compose"


def check_stack(folder, required):
    configs = {
        path.name: yaml.safe_load(path.read_text(encoding="utf-8"))
        for path in folder.glob("*.yml")
    }
    compose = configs["docker-compose.yml"]
    assert required == set(compose["services"])
    assert (folder / ".env.example").is_file()
    for name, service in compose["services"].items():
        mounts = {}
        for volume in service.get("volumes", []):
            source, dest, *mode = volume.split(":")
            if source.startswith("."):
                local = (folder / source).resolve()
                assert local.is_relative_to(ROOT / "deploy") and local.exists(), source
                assert mode == ["ro"], source
                mounts[dest] = local
            else:
                assert source in compose["volumes"], source
        for arg in service.get("command", []):
            if arg.startswith(
                (
                    "-promscrape.config=",
                    "-remoteWrite.relabelConfig=",
                    "-rule=",
                    "--config=",
                )
            ):
                assert arg.split("=", 1)[1] in mounts, (name, arg)
        for port in service.get("ports", []):
            assert port.startswith("127.0.0.1:"), port
    print(f"{folder.name}: {len(required)} services and all bind mounts checked")
    return configs


def main():
    if not __debug__:
        raise RuntimeError("Run this test without Python optimization")
    node = check_stack(COMPOSE / "node", {"hitokoto-api", "vmagent", "otel-collector"})
    moe = check_stack(
        COMPOSE / "moe",
        {
            "moe-next",
            "victoriametrics",
            "vm-read",
            "vmagent-infra",
            "vmalert",
            "grafana",
            "postgres",
        },
    )
    edge = node["docker-compose.yml"]["services"]
    center = moe["docker-compose.yml"]["services"]
    assert edge["otel-collector"]["profiles"] == ["tracing"]
    assert center["postgres"]["profiles"] == ["postgres"]
    assert edge["hitokoto-api"]["image"] == "docker.io/hitokoto/api:3.1.0-telemetry"
    env_vars = edge["hitokoto-api"]["environment"]
    assert env_vars["HITOKOTO_MANAGEMENT__PORT"] == "9108"
    assert env_vars["HITOKOTO_SENTRY__ENABLED"] is None
    assert env_vars["HITOKOTO_SENTRY__DSN"] is None
    assert env_vars["HITOKOTO_SENTRY__SAMPLE_RATE"] is None
    assert (
        env_vars["HITOKOTO_TELEMETRY__EXPORTER"]
        == "${HITOKOTO_TELEMETRY__EXPORTER:-off}"
    )
    assert node["vmagent.yml"]["scrape_configs"][0]["static_configs"][0]["targets"] == [
        "127.0.0.1:9108"
    ]
    assert {job["job_name"] for job in moe["vmagent-infra.yml"]["scrape_configs"]} == {
        "victoriametrics",
        "vmagent",
    }
    write = edge["vmagent"]["command"]
    assert (
        "-remoteWrite.forcePromProto" in write and "-promscrape.noStaleMarkers" in write
    )
    assert any(arg.startswith("-remoteWrite.relabelConfig=") for arg in write)
    keep, labels = node["write-relabel.yml"]
    assert keep["action"] == "keep" and keep["source_labels"] == ["__name__"]
    assert labels["action"] == "labelkeep"
    crate = ROOT / "crates/moe-next"
    metric = (
        (crate / "src/tsdb.rs")
        .read_text(encoding="utf-8")
        .split("enum Metric {")[1]
        .split("}")[0]
    )
    metrics = re.findall(r'serialize = "(\w+)"', metric)
    assert metrics and all(re.fullmatch(keep["regex"], name) for name in metrics)
    assert not any(
        re.fullmatch(keep["regex"], name)
        for name in ("up", "scrape_duration_seconds", "vm_rows_inserted_total")
    )
    version = tomllib.loads((crate / "Cargo.toml").read_text(encoding="utf-8"))[
        "package"
    ]["version"]
    assert center["moe-next"]["image"] == f"ghcr.io/hitokoto-osc/moe:{version}"
    exe = ROOT / "target/debug" / ("moe-next.exe" if os.name == "nt" else "moe-next")
    with tempfile.TemporaryDirectory() as tmp:
        shutil.copyfile(COMPOSE / "moe/moe-next.yml", Path(tmp) / "config.yml")
        env = {k: v for k, v in os.environ.items() if not k.startswith("MOE_NEXT_")}
        subprocess.run([exe, "--check-config"], check=True, cwd=tmp, env=env)
    print("Moe configuration and remote write filters passed")


if __name__ == "__main__":
    main()
