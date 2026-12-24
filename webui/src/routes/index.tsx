import { createFileRoute } from "@tanstack/react-router";
import { useState, useEffect, useCallback, useRef } from "react";
import {
    Radio,
    RefreshCw,
    Search,
    Plus,
    Server,
    Braces,
    Database,
    ShieldCheck,
    ChevronDown,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Editor, titles, type Selection } from "@/components/editor";
import {
    inspect,
    preview,
    states,
    Status,
    Mode,
    Role,
    Action,
    type NodeRow,
    type Inventory,
} from "@/lib/api";
export const Route = createFileRoute("/")({ component: Dashboard });
const ALL = "all" as const;
const names: Record<Status, string> = {
    [Status.Pending]: "待审批",
    [Status.Active]: "已启用",
    [Status.Draining]: "摘流中",
    [Status.Retired]: "已退役",
};
const actions: Record<Status, Action[]> = {
    [Status.Pending]: [
        Action.Approve,
        Action.Edit,
        Action.Rotate,
        Action.Delete,
    ],
    [Status.Active]: [Action.Drain, Action.Edit, Action.Rotate],
    [Status.Draining]: [
        Action.Resume,
        Action.Retire,
        Action.Edit,
        Action.Rotate,
    ],
    [Status.Retired]: [],
};
const date = (n: number | null | undefined) =>
    n
        ? new Date(1000 * n).toLocaleString("zh-CN", { hour12: false })
        : "暂无记录";
function Dashboard() {
    const [inventory, setInventory] = useState<Inventory>();
    const [stamp, setStamp] = useState("");
    const [status, setStatus] = useState<Status | typeof ALL>(ALL);
    const [query, setQuery] = useState("");
    const [error, setError] = useState("");
    const [json, setJson] = useState("读取中…");
    const [selection, setSelection] = useState<Selection>();
    const [edge, setEdge] = useState("");
    const current = useRef(0);
    const load = useCallback(async () => {
        const id = ++current.current;
        try {
            const data = await inspect();
            if (id !== current.current) return;
            setInventory(data);
            setError("");
            setStamp(new Date().toLocaleTimeString("zh-CN", { hour12: false }));
        } catch (e) {
            if (id === current.current)
                setError(
                    e instanceof Error ? e.message : "刷新失败，当前为旧数据",
                );
        }
    }, []);
    useEffect(() => {
        void load();
        const timer = setInterval(load, 30000);
        return () => clearInterval(timer);
    }, [load]);
    useEffect(() => {
        let active = true;
        void preview(edge)
            .then((groups) => {
                if (active) setJson(JSON.stringify(groups, null, 2));
            })
            .catch(() => {
                if (active) setJson("读取失败，请检查服务状态。");
            });
        return () => {
            active = false;
        };
    }, [edge, inventory]);
    const nodes = inventory?.nodes ?? [];
    const canWrite = inventory?.user.role === Role.Admin && !error;
    const filtered = nodes.filter(
        (n) =>
            (status === ALL || n.state === status) &&
            [n.name, n.region, n.node_id, n.snapshot_addr].some((field) =>
                field.toLowerCase().includes(query.toLowerCase()),
            ),
    );
    function item(n: NodeRow) {
        return (
            <details key={n.node_id}>
                <summary className="flex gap-3 px-5 py-4 items-center hover:bg-slate-50 cursor-pointer">
                    <div className="size-10 rounded-xl bg-slate-100 grid place-items-center shrink-0">
                        <Server size={19} className="text-slate-500" />
                    </div>
                    <div className="flex-1 min-w-0">
                        <b className="block truncate">{n.name}</b>
                        <small>
                            {n.node_id} · {n.region}
                        </small>
                    </div>
                    <div className="w-36 hidden md:block">
                        <span className="font-mono text-xs">
                            {n.snapshot_addr}
                        </span>
                        <small>
                            {n.mode === Mode.EdgePush ? "边缘推送" : "中心抓取"}
                        </small>
                    </div>
                    <div className="w-24 hidden sm:block text-xs">
                        {n.state === Status.Retired
                            ? "已归档"
                            : n.offline
                              ? "心跳超时"
                              : n.heartbeat_at
                                ? "心跳正常"
                                : "等待心跳"}
                        <small>{n.version ?? "—"}</small>
                    </div>
                    <Badge className={n.state}>
                        <i />
                        {names[n.state]}
                    </Badge>
                    <ChevronDown size={15} />
                </summary>
                <div className="border-t border-dashed px-5 py-4 bg-slate-50 text-xs leading-6 text-slate-600 break-all">
                    <p>
                        修订 {n.revision} · {n.mode} · {n.snapshot_addr} · 权重{" "}
                        {n.weight} · {n.public ? "公开" : "内部"}
                    </p>
                    <p>
                        心跳 {date(n.heartbeat_at)} · 快照成功 {date(n.last_ok)}{" "}
                        · 落盘 {date(n.durable_at)}
                    </p>
                    <p>
                        服务 {n.server_id} · 来源 {n.source_id} · 实例{" "}
                        {n.instance_id}
                    </p>
                    <p>指纹 {n.auth_fp}</p>
                    {canWrite && n.state !== Status.Retired && (
                        <div className="flex flex-wrap gap-2 mt-3">
                            {actions[n.state].map((a) => (
                                <Button
                                    key={a}
                                    size="sm"
                                    variant={
                                        a === Action.Approve
                                            ? "default"
                                            : "outline"
                                    }
                                    onClick={() =>
                                        setSelection({ node: n, action: a })
                                    }
                                >
                                    {titles[a]}
                                </Button>
                            ))}
                        </div>
                    )}
                </div>
            </details>
        );
    }
    return (
        <>
            <header>
                <div className="container-shell flex items-center gap-3 h-16">
                    <span className="bg-primary text-white rounded-xl p-2">
                        <Radio size={22} />
                    </span>
                    <b className="text-lg">Moe Next</b>
                    <span className="ml-2 pl-5 border-l text-slate-500">
                        管理控制台
                    </span>
                    <div className="ml-auto flex items-center gap-2">
                        <ShieldCheck size={16} />
                        {inventory?.user.subject}
                        <span className="hidden sm:block text-slate-500">
                            {canWrite ? "操作员" : "只读"}
                        </span>
                    </div>
                </div>
            </header>
            <main className="container-shell py-8">
                <div className="flex flex-wrap justify-between items-center gap-3 mb-6">
                    <div>
                        <h1 className="text-2xl font-bold tracking-tight">
                            节点管理
                        </h1>
                        <small>
                            每 30 秒自动刷新 · 上次同步 {stamp || "—"}
                        </small>
                    </div>
                    <div className="flex gap-2">
                        <Button onClick={load} variant="outline">
                            <RefreshCw />
                            刷新
                        </Button>
                        {canWrite && (
                            <Button
                                onClick={() =>
                                    setSelection({ action: Action.Create })
                                }
                            >
                                <Plus />
                                添加节点
                            </Button>
                        )}
                    </div>
                </div>
                {error && (
                    <p role="alert" className="mb-4 text-red-700">
                        {error}
                    </p>
                )}
                <div className="grid grid-cols-2 md:grid-cols-4 gap-3 mb-5">
                    {states.map((state) => (
                        <button
                            key={state}
                            aria-pressed={status === state}
                            className="card stat"
                            onClick={() =>
                                setStatus(status === state ? ALL : state)
                            }
                        >
                            <span className={state}>
                                <i />
                                {names[state]}
                            </span>
                            <strong>
                                {nodes.filter((n) => n.state === state).length}
                            </strong>
                        </button>
                    ))}
                </div>
                <div className="grid lg:grid-cols-[minmax(0,1fr)_370px] gap-5 items-start">
                    <article className="card overflow-hidden">
                        <div className="flex flex-wrap gap-3 items-center p-5">
                            <h2>
                                节点清单{" "}
                                <span className="text-slate-500 text-xs">
                                    {filtered.length} / {nodes.length}
                                </span>
                            </h2>
                            <div className="ml-auto relative w-48">
                                <Search
                                    className="absolute top-2.5 left-3 text-slate-500"
                                    size={16}
                                />
                                <Input
                                    className="pl-9"
                                    type="search"
                                    placeholder="名称、区域或 ID"
                                    value={query}
                                    onChange={(e) => setQuery(e.target.value)}
                                />
                            </div>
                            <select
                                aria-label="状态筛选"
                                value={status}
                                onChange={(e) =>
                                    setStatus(
                                        states.find(
                                            (s) => s === e.target.value,
                                        ) ?? ALL,
                                    )
                                }
                            >
                                <option value={ALL}>全部状态</option>
                                {states.map((s) => (
                                    <option key={s} value={s}>
                                        {names[s]}
                                    </option>
                                ))}
                            </select>
                        </div>
                        {filtered.map(item)}
                        {!filtered.length && (
                            <div className="border-t p-14 text-center text-slate-500">
                                {inventory ? "暂无匹配的节点" : "正在读取节点…"}
                            </div>
                        )}
                    </article>
                    <aside className="grid gap-5 min-w-0">
                        <article className="card p-5 min-w-0">
                            <h2>
                                <Braces size={18} />
                                服务发现预览{" "}
                                <Badge variant="secondary" className="ml-auto">
                                    HTTP SD
                                </Badge>
                            </h2>
                            <select
                                aria-label="采集端视角"
                                className="my-4 w-full"
                                value={edge}
                                onChange={(e) => {
                                    setJson("读取中…");
                                    setEdge(e.target.value);
                                }}
                            >
                                <option value="">中心采集器</option>
                                {nodes
                                    .filter((n) => n.mode === Mode.EdgePush)
                                    .map((n) => (
                                        <option
                                            key={n.node_id}
                                            value={n.node_id}
                                        >
                                            边缘端 · {n.node_id}
                                        </option>
                                    ))}
                            </select>
                            <pre className="bg-slate-900 text-teal-100 p-4 rounded-lg font-mono text-xs leading-5 overflow-auto max-h-96">
                                {json}
                            </pre>
                            <small>GET /internal/sd/targets</small>
                        </article>
                        <article className="card p-5">
                            <h2>
                                <Database size={17} />
                                账本巡检
                                <Badge className="ml-auto" variant="secondary">
                                    只读
                                </Badge>
                            </h2>
                            <div className="mt-4">
                                {inventory?.marks.map((m) => (
                                    <p key={m.scope}>
                                        {m.scope} · 第 {m.generation} 代{" "}
                                        <small>{date(m.sealed_before)}</small>
                                    </p>
                                ))}
                                {!inventory?.marks.length && (
                                    <small>暂无已发布的结账水位</small>
                                )}
                                {inventory?.gaps.map((g) => (
                                    <small key={JSON.stringify(g)}>
                                        缺口 · {g.node_id} / {g.site} ·{" "}
                                        {date(g.hour_utc)}
                                    </small>
                                ))}
                            </div>
                        </article>
                    </aside>
                </div>
            </main>
            {selection && inventory && (
                <Editor
                    selection={selection}
                    csrf={inventory.user.csrf_token}
                    close={() => setSelection(undefined)}
                    done={() => {
                        setSelection(undefined);
                        void load();
                    }}
                />
            )}
        </>
    );
}
