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
EASYTIER_IMAGE = "easytier/easytier:v2.7.2"


def load_yaml(path):
    return yaml.safe_load(path.read_text(encoding="utf-8"))


def check_stack(folder, required):
    configs = {
        path.name: load_yaml(path)
        for path in folder.glob("*.yml")
    }
    compose = configs["docker-compose.yml"]
    assert required == set(compose["services"])
    assert (folder / ".env.example").is_file()
    assert not list(folder.glob("*.conf")), f"embedded proxy configs belong outside Compose: {folder}"
    for name, service in compose["services"].items():
        assert service.get("network_mode") != "host", name
        assert "nginx" not in service.get("image", "").lower(), name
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


def check_edge_network(stack):
    assert stack["networks"] == {"edge": {"driver": "bridge"}}
    for name, service in stack["services"].items():
        if name == "hitokoto-api":
            assert service["networks"] == ["edge"]
            assert "network_mode" not in service
            assert service.get("ports", []) == ["127.0.0.1:${API_PORT:-8000}:8000"]
        else:
            assert service["network_mode"] == "service:hitokoto-api"
            assert "networks" not in service
            assert "ports" not in service


def check_center_network(stack):
    assert stack["networks"] == {"center": {"driver": "bridge"}}
    expected_ports = {
        "moe": [
            "127.0.0.1:${MOE_PUBLIC_PORT:-8080}:8080",
            "127.0.0.1:${MOE_CONTROL_PORT:-8081}:8081",
            "127.0.0.1:${MOE_INGEST_PORT:-8082}:8082",
        ],
        "grafana": [
            "127.0.0.1:${GRAFANA_PORT:-3000}:3000",
        ],
    }
    for name, service in stack["services"].items():
        expected = {"center": {"aliases": ["moe-next"]}} if name == "moe" else ["center"]
        assert service["networks"] == expected, name
        assert "network_mode" not in service, name
        assert service.get("ports", []) == expected_ports.get(name, []), name


def check_easytier_stacks(node_base, node_et_stack, moe_base, moe_et_stack):
    for stack in (node_et_stack, moe_et_stack):
        for name, service in stack["services"].items():
            assert service.get("network_mode") != "host", name
            assert "nginx" not in service.get("image", "").lower(), name
            assert not service.get("privileged"), name

    # Standalone node stack: pure-userspace EasyTier `--port-forward` sharing hitokoto-api loopback.
    assert node_et_stack["name"] == node_base["name"]
    assert node_et_stack["networks"] == node_base["networks"]
    assert node_et_stack["volumes"] == node_base["volumes"]
    assert set(node_et_stack["services"]) == set(node_base["services"]) | {"easytier"}
    check_edge_network(node_et_stack)
    assert node_et_stack["services"]["otel-collector"] == node_base["services"]["otel-collector"]

    et_api = node_et_stack["services"]["hitokoto-api"]
    assert et_api["image"] == node_base["services"]["hitokoto-api"]["image"]
    base_api_env = {
        k: v
        for k, v in node_base["services"]["hitokoto-api"]["environment"].items()
        if k != "HITOKOTO_MANAGEMENT__PUSH_URL"
    }
    et_api_env = {
        k: v
        for k, v in et_api["environment"].items()
        if k != "HITOKOTO_MANAGEMENT__PUSH_URL"
    }
    assert et_api_env == base_api_env
    assert (
        et_api["environment"]["HITOKOTO_MANAGEMENT__PUSH_URL"]
        == "http://127.0.0.1:${EASYTIER_LOCAL_INGEST_PORT:-18082}"
    )

    et_vm = node_et_stack["services"]["vmagent"]
    assert (
        "-remoteWrite.url=http://127.0.0.1:${EASYTIER_LOCAL_INGEST_PORT:-18082}/ingest/v1/write"
        in et_vm["command"]
    )
    assert "-remoteWrite.bearerTokenFile=/run/identity/moe.token" in et_vm["command"]
    assert not any(arg.startswith("-remoteWrite.tls") for arg in et_vm["command"])
    assert et_vm["depends_on"] == {
        "hitokoto-api": {"condition": "service_started"},
        "easytier": {"condition": "service_started"},
    }

    node_et = node_et_stack["services"]["easytier"]
    assert node_et["image"] == EASYTIER_IMAGE
    assert node_et["network_mode"] == "service:hitokoto-api"
    assert "networks" not in node_et
    assert "cap_add" not in node_et and "devices" not in node_et
    assert "ports" not in node_et
    assert ":?" in node_et["environment"]["ET_NETWORK_SECRET"]
    assert node_et["environment"]["ET_PRIVATE_MODE"] == "true"
    assert node_et["environment"]["ET_LATENCY_FIRST"] == "true"
    assert ":?" in node_et["environment"]["ET_PEERS"]
    node_cmd = node_et["command"]
    assert "--no-tun" in node_cmd and "--no-listener" in node_cmd and "--dhcp" in node_cmd
    assert "--port-forward" in node_cmd
    assert "-n" not in node_cmd and "-i" not in node_cmd and "--ipv4" not in node_cmd
    forward_spec = node_cmd[node_cmd.index("--port-forward") + 1]
    assert forward_spec == (
        "tcp://127.0.0.1:${EASYTIER_LOCAL_INGEST_PORT:-18082}/${EASYTIER_CENTER_IP:-10.219.48.1}:8082"
    )

    # Standalone center stack: identical to base stack except `moe` shares `easytier`'s namespace.
    assert moe_et_stack["name"] == moe_base["name"]
    assert moe_et_stack["networks"] == moe_base["networks"]
    assert moe_et_stack["volumes"] == moe_base["volumes"]
    assert set(moe_et_stack["services"]) == set(moe_base["services"]) | {"easytier"}
    for name, base_service in moe_base["services"].items():
        if name != "moe":
            assert moe_et_stack["services"][name] == base_service, name

    base_moe_core = {
        k: v
        for k, v in moe_base["services"]["moe"].items()
        if k not in ("networks", "ports", "depends_on")
    }
    center_moe = moe_et_stack["services"]["moe"]
    et_moe_core = {
        k: v
        for k, v in center_moe.items()
        if k not in ("network_mode", "depends_on")
    }
    assert et_moe_core == base_moe_core
    assert center_moe["network_mode"] == "service:easytier"
    assert "networks" not in center_moe and "ports" not in center_moe
    assert set(center_moe["depends_on"]) == {"victoriametrics", "easytier"}

    center_et = moe_et_stack["services"]["easytier"]
    assert center_et["image"] == EASYTIER_IMAGE
    assert center_et["networks"] == {"center": {"aliases": ["moe", "moe-next"]}}
    assert "network_mode" not in center_et
    assert ":?" in center_et["environment"]["ET_NETWORK_SECRET"]
    assert center_et["environment"]["ET_PRIVATE_MODE"] == "true"
    assert center_et["environment"]["ET_LATENCY_FIRST"] == "true"
    assert center_et["ports"] == [
        "127.0.0.1:${MOE_PUBLIC_PORT:-8080}:8080",
        "127.0.0.1:${MOE_CONTROL_PORT:-8081}:8081",
        "127.0.0.1:${MOE_INGEST_PORT:-8082}:8082",
        "${EASYTIER_LISTEN_HOST:-0.0.0.0}:${EASYTIER_PORT:-11010}:11010/udp",
        "${EASYTIER_LISTEN_HOST:-0.0.0.0}:${EASYTIER_PORT:-11010}:11010/tcp",
    ]
    print("easytier: standalone zero-host-tun stacks checked")


def main():
    if not __debug__:
        raise RuntimeError("Run this test without Python optimization")
    node = check_stack(COMPOSE / "node", {"hitokoto-api", "vmagent", "otel-collector"})
    moe = check_stack(
        COMPOSE / "moe",
        {
            "moe",
            "victoriametrics",
            "vmagent-infra",
            "vmalert",
            "grafana",
            "postgres",
        },
    )
    assert "snapshot.yml" not in node
    edge = node["docker-compose.yml"]["services"]
    center = moe["docker-compose.yml"]["services"]
    check_edge_network(node["docker-compose.yml"])
    check_center_network(moe["docker-compose.yml"])
    check_easytier_stacks(
        node["docker-compose.yml"],
        node["docker-compose.easytier.yml"],
        moe["docker-compose.yml"],
        moe["docker-compose.easytier.yml"],
    )
    assert moe["moe.yml"]["public"]["host"] == "0.0.0.0"
    assert moe["moe.yml"]["internal"]["host"] == "0.0.0.0"
    assert moe["moe.yml"]["internal"]["allow_non_loopback"] is True
    assert moe["moe.yml"]["ingest"]["listen"] == "0.0.0.0:8082"
    assert "probe_ca" not in moe["moe.yml"]["security"]
    assert moe["moe.yml"]["tsdb"]["host"] == "victoriametrics"
    assert moe["moe.yml"]["tsdb"]["write_port"] == 8428
    assert moe["moe.yml"]["tsdb"]["read_port"] == 8428
    center_moe_env = center["moe"]["environment"]
    assert center_moe_env["MOE_INGEST__LISTEN"] == "${MOE_INGEST__LISTEN:-0.0.0.0:8082}"
    assert "MOE_INGEST__ORIGIN_KEY" in center_moe_env and center_moe_env["MOE_INGEST__ORIGIN_KEY"] is None
    assert "MOE_SECURITY__ALLOWED_CIDR" in center_moe_env and center_moe_env["MOE_SECURITY__ALLOWED_CIDR"] is None
    assert center["grafana"]["environment"]["GF_SERVER_HTTP_ADDR"] == "0.0.0.0"
    assert center["grafana"]["environment"]["VM_READ_URL"] == "http://victoriametrics:8428"
    assert "-datasource.url=http://victoriametrics:8428" in center["vmalert"]["command"]
    assert (
        "-remoteWrite.url=http://victoriametrics:8428/api/v1/write"
        in center["vmagent-infra"]["command"]
    )
    assert edge["otel-collector"]["profiles"] == ["tracing"]
    assert center["postgres"]["profiles"] == ["postgres"]
    assert edge["hitokoto-api"]["image"] == "docker.io/hitokoto/api:3.2.0-telemetry"
    env_vars = edge["hitokoto-api"]["environment"]
    assert env_vars["HITOKOTO_SERVER__HOSTS"] == "0.0.0.0"
    assert env_vars["HITOKOTO_MANAGEMENT__PORT"] == "9108"
    assert env_vars["HITOKOTO_MANAGEMENT__PUSH_URL"] == "${MOE_PUSH_URL:?Set the Moe ingest origin URL}"
    assert env_vars["HITOKOTO_MANAGEMENT__PUSH_TOKEN_FILE"] == "/run/identity/moe.token"
    assert "./private:/run/identity:ro" in edge["hitokoto-api"]["volumes"]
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
    scrape_jobs = {
        job["job_name"]: job["static_configs"][0]["targets"]
        for job in moe["vmagent-infra.yml"]["scrape_configs"]
    }
    assert scrape_jobs == {
        "victoriametrics": ["victoriametrics:8428"],
        "vmagent": ["127.0.0.1:8429"],
    }
    write = edge["vmagent"]["command"]
    assert edge["vmagent"]["depends_on"] == {
        "hitokoto-api": {"condition": "service_started"},
    }
    assert "-remoteWrite.url=${MOE_PUSH_URL:?Set the Moe ingest origin URL}/ingest/v1/write" in write
    assert "-remoteWrite.bearerTokenFile=/run/identity/moe.token" in write
    assert not any(arg.startswith("-remoteWrite.tls") for arg in write)
    assert (
        "-remoteWrite.forcePromProto" in write and "-promscrape.noStaleMarkers" in write
    )
    assert any(arg.startswith("-remoteWrite.relabelConfig=") for arg in write)
    rename_up, keep, labels = node["write-relabel.yml"]
    assert rename_up["action"] == "replace"
    assert rename_up["source_labels"] == ["__name__"]
    assert rename_up["regex"] == "^up$"
    assert rename_up["target_label"] == "__name__"
    assert rename_up["replacement"] == "hitokoto_node_scrape_up"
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
    assert "hitokoto_node_scrape_up" in metrics
    assert metrics and all(re.fullmatch(keep["regex"], name) for name in metrics)
    assert not any(
        re.fullmatch(keep["regex"], name)
        for name in ("up", "scrape_duration_seconds", "vm_rows_inserted_total")
    )
    version = tomllib.loads((crate / "Cargo.toml").read_text(encoding="utf-8"))[
        "package"
    ]["version"]
    assert center["moe"]["image"] == f"ghcr.io/hitokoto-osc/moe:{version}"
    exe = ROOT / "target/debug" / ("moe.exe" if os.name == "nt" else "moe")
    with tempfile.TemporaryDirectory() as tmp:
        shutil.copyfile(COMPOSE / "moe/moe.yml", Path(tmp) / "config.yml")
        env = {k: v for k, v in os.environ.items() if not k.startswith("MOE_")}
        subprocess.run([exe, "--check-config"], check=True, cwd=tmp, env=env)
        env["MOE_DATABASE"] = "postgres://postgres:5432/moe"
        subprocess.run([exe, "--check-config"], check=True, cwd=tmp, env=env)
    print("Moe configuration and remote write filters passed")


if __name__ == "__main__":
    main()
