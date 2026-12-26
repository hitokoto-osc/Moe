"""Validate Grafana and vmalert assets against Moe's remote write contract."""

import json
import re
from pathlib import Path

import promql_parser as prom
import yaml

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "crates/moe-next/src"
GRAFANA = ROOT / "deploy/grafana"
ALERTS = ROOT / "deploy/vmalert"


def unique(pairs):
    result = {}
    for key, value in pairs:
        assert key not in result, f"Duplicate key {key}"
        result[key] = value
    return result


class Loader(yaml.SafeLoader):
    def construct_mapping(self, node, deep=False):
        return unique(self.construct_pairs(node, deep=deep))


def enum(source, name):
    return source.split(f"enum {name} {{", 1)[1].split("\n}", 1)[0]


def contract():
    tsdb = (SRC / "tsdb.rs").read_text(encoding="utf-8")
    prw = (SRC / "tsdb/prw.rs").read_text(encoding="utf-8")
    sites = (SRC / "collector/evidence.rs").read_text(encoding="utf-8")
    job = re.search(r'const JOB: &str = "([^"]+)"', tsdb)[1]
    metrics = re.findall(r'serialize = "(\w+)"\)\]\s+(\w+),', enum(tsdb, "Metric"))
    assert len(metrics) == len(set(dict(metrics).values())) == 11

    # Resolve Key variants the same way as strum's snake_case serialization.
    def variants(name):
        assert f'#[strum(serialize_all = "snake_case")]\nenum {name} ' in prw
        return {
            v: re.sub(r"(?<!^)([A-Z])", r"_\1", v).lower()
            for v in re.findall(r"^\s*(\w+),", enum(prw, name), re.MULTILINE)
            if v != "Name"
        }

    keys = variants("Key")
    rewrite = prw.split("fn rewrite(", 1)[1].split("pub struct Forwarder", 1)[0]
    common = {keys[k] for k in re.findall(r"labels\.insert\(Key::(\w+),", rewrite)}
    assert common == {"job", "instance", "node_id"}
    arms = prw.split("match metric {", 1)[1].split("};", 1)[0]
    assert "_ => &[]" in arms
    dimensions = {}
    for names, fields in re.findall(r"(Metric::[\w: |]+)=>[^&]*&\[([\w, ]+)\]", arms):
        for name in re.findall(r"Metric::(\w+)", names):
            dimensions[name] = {keys[k.strip()] for k in fields.split(",")}
    assert set(dimensions) == set(re.findall(r"Metric::(\w+)", arms))

    def values(body):
        return set(re.findall(r'serialize = "([^"]+)"', body))

    return (
        {metric: common | dimensions.get(name, set()) for metric, name in metrics},
        {
            "job": {job},
            "code_class": values(enum(prw, "Class")),
            "site": values(enum(sites, "Site")),
            "route": set(variants("Route").values()),
            "le": values(enum(prw, "Bucket")),
        },
    )


APPLICATION, VALUES = contract()
# Only job and instance are used from the independent private scrapes.
INFRA = {
    "vmagent": {
        "vmagent_remotewrite_bytes_sent_total",
        "vmagent_remotewrite_pending_data_bytes",
        "vmagent_remotewrite_packets_dropped_total",
        "vmagent_remotewrite_samples_dropped_total",
        "vm_persistentqueue_bytes_pending",
        "vm_persistentqueue_bytes_dropped_total",
    },
    "victoriametrics": {
        "vm_rows_added_to_storage_total",
        "vm_rows_ignored_total",
        "vm_data_size_bytes",
        "vm_free_disk_space_bytes",
        "vm_storage_is_read_only",
    },
}


def selector(expr):
    name = expr.name
    assert name and not expr.matchers.or_matchers, expr
    matchers = expr.matchers.matchers
    jobs = [m.value for m in matchers if m.name == "job" and m.op == prom.MatchOp.Equal]
    assert len(jobs) == 1, expr
    fields = APPLICATION.get(name)
    if fields is None:
        assert jobs[0] in INFRA and name in INFRA[jobs[0]] | {
            "up",
            "scrape_duration_seconds",
        }, expr
        fields = {"instance", "job"}
    else:
        assert jobs[0] in VALUES["job"], expr
        for m in matchers:
            if m.name in VALUES:
                if m.op == prom.MatchOp.Equal:
                    assert m.value in VALUES[m.name], expr
                else:
                    assert m.op == prom.MatchOp.Re and m.value == ".*", expr
    assert {m.name for m in matchers} <= fields, expr
    return fields


def labels(expr):
    """Propagate available labels through the subset of PromQL used here."""
    if isinstance(expr, prom.VectorSelector):
        return selector(expr)
    if isinstance(expr, prom.MatrixSelector):
        return selector(expr.vector_selector)
    if isinstance(expr, prom.ParenExpr):
        return labels(expr.expr)
    if isinstance(expr, prom.NumberLiteral):
        return set()
    if isinstance(expr, prom.AggregateExpr):
        fields = labels(expr.expr)
        assert expr.param is None, expr
        if not expr.modifier:
            return set()
        group = set(expr.modifier.labels)
        assert expr.modifier.type == prom.AggModifierType.By and group <= fields, expr
        return group
    if isinstance(expr, prom.BinaryExpr):
        left, right = labels(expr.lhs), labels(expr.rhs)
        if expr.modifier and expr.modifier.matching:
            assert set(expr.modifier.matching.labels) <= left & right, expr
        return left or right
    if isinstance(expr, prom.Call):
        args = [labels(a) for a in expr.args]
        if expr.func.name == "histogram_quantile":
            assert "le" in args[1], expr
            return args[1] - {"le"}
        if expr.func.name in {"scalar", "time", "absent_over_time"}:
            return set()
        assert expr.func.name in {"rate", "count_over_time"}, expr
        return args[0]
    raise AssertionError(f"Unsupported expression {expr}")


def query(text, variables):
    def substitute(match):
        key = match[1]
        if key == "__rate_interval":
            return "5m"
        assert key in variables, text
        assert text[: match.start()].endswith(variables[key] + '=~"'), text
        return ".*"

    return labels(prom.parse(re.sub(r"\$(\w+)", substitute, text)))


def dashboard(doc, uid, datasource):
    assert doc["uid"] == uid and doc["title"] and doc["schemaVersion"] >= 39
    ds = {"type": "prometheus", "uid": "$datasource"}
    variables = {}
    template, *filters = doc["templating"]["list"]
    assert template["type"] == "datasource" and template["name"] == "datasource"
    assert (
        template["query"] == datasource["type"]
        and template["current"]["value"] == datasource["uid"]
    )
    for item in filters:
        assert item["datasource"] == ds and item["type"] == "query"
        match = re.fullmatch(r"label_values\((.+),\s*(\w+)\)", item["query"])
        assert match and match[2] in query(match[1], variables), item
        variables[item["name"]] = match[2]
    assert set(variables) == (
        {"node", "site"} if uid == "hitokoto-api-overview" else {"agent", "storage"}
    )

    occupied = set()
    ids = set()
    assert doc["panels"]
    for panel in doc["panels"]:
        assert panel["id"] not in ids and panel["title"] and panel["datasource"] == ds
        ids.add(panel["id"])
        grid = panel["gridPos"]
        x, y, w, h = (grid[k] for k in "xywh")
        assert x >= 0 and y >= 0 and w > 0 and h > 0 and x + w <= 24
        cells = {(i, j) for i in range(x, x + w) for j in range(y, y + h)}
        assert occupied.isdisjoint(cells), panel["title"]
        occupied.update(cells)
        assert panel["type"] in {"stat", "timeseries"} and panel["targets"]
        for target in panel["targets"]:
            assert target["datasource"] == ds and target["refId"]
            fields = query(target["expr"], variables)
            assert set(re.findall(r"{{(\w+)}}", target["legendFormat"])) <= fields, (
                target
            )


def main():
    if not __debug__:
        raise RuntimeError("Run this check without Python optimization")
    configs = {}
    for base in (GRAFANA, ALERTS):
        for path in base.rglob("*"):
            if path.suffix in {".yml", ".yaml"}:
                configs[path] = yaml.load(
                    path.read_text(encoding="utf-8"), Loader=Loader
                )
    provisioning = GRAFANA / "provisioning"
    (datasource,) = configs[provisioning / "datasources/victoriametrics.yml"][
        "datasources"
    ]
    assert datasource["type"] == "prometheus" and datasource["access"] == "proxy"
    assert datasource["url"] == "$VM_READ_URL"
    (provider,) = configs[provisioning / "dashboards/hitokoto.yml"]["providers"]
    assert provider["folder"] == "Moe"
    assert provider["type"] == "file" and provider["options"]["path"].endswith(
        "/hitokoto"
    )
    docs = list(GRAFANA.rglob("*.json"))
    assert set(docs) == {
        GRAFANA / "dashboards/hitokoto-api-overview.json",
        GRAFANA / "dashboards/moe-pipeline-health.json",
    }
    for path in docs:
        doc = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique)
        uid = path.stem
        if uid == "moe-pipeline-health":
            uid = "moe-next-pipeline-health"  # Existing bookmarks use this UID.
            assert doc["title"] == "Moe pipeline health"
        dashboard(doc, uid, datasource)
        print(f"{path.name}: {len(doc['panels'])} panels")

    alerts = set()
    for path, config in configs.items():
        if ALERTS in path.parents:
            for group in config["groups"]:
                for rule in group["rules"]:
                    assert rule["alert"] not in alerts and rule["for"]
                    alerts.add(rule["alert"])
                    fields = query(rule["expr"], {})
                    assert (
                        set(
                            re.findall(
                                r"\$labels\.(\w+)", rule["annotations"]["summary"]
                            )
                        )
                        <= fields
                    )
    assert alerts >= {
        "HitokotoHigh5xxRatio",
        "HitokotoHighP99",
        "HitokotoNodeScrapeFailed",
        "HitokotoNodeOffline",
        "HitokotoFleetMissing",
        "HitokotoBundleDrift",
        "MoeRemoteWriteBacklog",
        "MoeInfrastructureScrapeFailed",
    }
    print(
        f"{len(alerts)} alert rules checked against the application and infrastructure contracts"
    )


if __name__ == "__main__":
    main()
