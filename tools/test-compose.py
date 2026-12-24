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
        assert service.get("network_mode") != "host", name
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


def check_network(stack, network, anchor, ports):
    assert stack["networks"] == {network: {"driver": "bridge"}}
    for name, service in stack["services"].items():
        if name in (anchor, "postgres"):
            assert service["networks"] == [network]
            assert "network_mode" not in service
        else:
            assert service["network_mode"] == f"service:{anchor}"
            assert "networks" not in service
        assert service.get("ports", []) == (ports if name == anchor else [])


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
    check_network(
        node["docker-compose.yml"],
        "edge",
        "hitokoto-api",
        ["127.0.0.1:${API_PORT:-8000}:8000"],
    )
    check_network(
        moe["docker-compose.yml"],
        "center",
        "vm-read",
        [
            "127.0.0.1:${MOE_PUBLIC_PORT:-8080}:18080",
            "127.0.0.1:${MOE_CONTROL_PORT:-8081}:18081",
            "127.0.0.1:${GRAFANA_PORT:-3000}:13000",
        ],
    )
    for listener in ("public", "internal"):
        assert moe["moe-next.yml"][listener]["host"] == "127.0.0.1"
    overlay = node["snapshot.yml"]["services"]
    assert overlay["hitokoto-api"] == {
        "ports": ["127.0.0.1:${SNAPSHOT_PORT:-9443}:9443"]
    }
    assert overlay["snapshot"]["network_mode"] == "service:hitokoto-api"
    assert "ports" not in overlay["snapshot"]
    for mount in overlay["snapshot"]["volumes"]:
        source, _, mode = mount.split(":")
        assert mode == "ro" and (COMPOSE / "node" / source).exists()
    assert edge["otel-collector"]["profiles"] == ["tracing"]
    assert center["postgres"]["profiles"] == ["postgres"]
    assert edge["hitokoto-api"]["image"] == "docker.io/hitokoto/api:3.1.0-telemetry"
    env_vars = edge["hitokoto-api"]["environment"]
    assert env_vars["HITOKOTO_SERVER__HOSTS"] == "0.0.0.0"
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
        env["MOE_NEXT_DATABASE"] = "postgres://postgres:5432/moe"
        subprocess.run([exe, "--check-config"], check=True, cwd=tmp, env=env)
    print("Moe configuration and remote write filters passed")


if __name__ == "__main__":
    main()
