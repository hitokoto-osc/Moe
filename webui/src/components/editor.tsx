import { useRef, useState, type FormEvent } from "react";
import {
    Dialog,
    DialogContent,
    DialogHeader,
    DialogTitle,
    DialogDescription,
    DialogFooter,
} from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
    commit,
    type NodeRow,
    Action,
    Mode,
    mode,
    type Mutation,
} from "@/lib/api";

export const titles: Record<Action, string> = {
    [Action.Create]: "添加节点",
    [Action.Edit]: "编辑节点",
    [Action.Delete]: "撤销申请",
    [Action.Approve]: "批准接入",
    [Action.Drain]: "摘流",
    [Action.Resume]: "恢复服务",
    [Action.Retire]: "永久退役",
    [Action.Rotate]: "轮换证书",
};
export type Selection = { action: Action; node?: NodeRow };
function read(action: Action, form: FormData): Mutation {
    const field = (key: string) => String(form.get(key) ?? "").trim();
    const reason = field("reason");
    const edit = {
        name: field("name"),
        region: field("region"),
        weight: Number(field("weight")),
        public: form.has("public"),
        reason,
    };
    switch (action) {
        case Action.Create:
            return {
                action,
                data: {
                    ...edit,
                    node_id: field("node_id"),
                    instance_id: field("instance_id"),
                    server_id: field("server_id"),
                    source_id: field("source_id"),
                    auth_fp: field("auth_fp"),
                    snapshot_addr: field("snapshot_addr"),
                    mode: mode.parse(field("mode")),
                },
            };
        case Action.Edit:
            return { action, data: edit };
        case Action.Rotate:
            return { action, data: { reason, auth_fp: field("auth_fp") } };
        case Action.Approve:
            return {
                action,
                data: { reason, source_verified: form.has("source_verified") },
            };
        case Action.Retire:
            return {
                action,
                data: {
                    reason,
                    traffic_stopped: form.has("traffic_stopped"),
                    tail_confirmed: form.has("tail_confirmed"),
                },
            };
        default:
            return { action, data: { reason } };
    }
}

export function Editor({
    selection: { action, node },
    csrf,
    close,
    done,
}: {
    selection: Selection;
    csrf: string;
    close: () => void;
    done: () => void;
}) {
    const [busy, setBusy] = useState(false);
    const [error, setError] = useState("");
    const replay = useRef({ body: "", key: "" });
    async function submit(event: FormEvent<HTMLFormElement>) {
        event.preventDefault();
        if (busy) return;
        setError("");
        setBusy(true);
        try {
            const change = read(action, new FormData(event.currentTarget));
            const body = JSON.stringify(change);
            if (replay.current.body !== body)
                replay.current = { body, key: crypto.randomUUID() };
            await commit(change, node, csrf, replay.current.key);
            done();
        } catch (e) {
            setError(e instanceof Error ? e.message : "操作失败");
        } finally {
            setBusy(false);
        }
    }
    const danger = action === Action.Retire || action === Action.Delete;
    return (
        <Dialog
            open
            onOpenChange={(open) => {
                if (!open && !busy) close();
            }}
        >
            <DialogContent className="sm:max-w-xl max-h-[92dvh] overflow-auto">
                <DialogHeader>
                    <DialogTitle>{titles[action]}</DialogTitle>
                    <DialogDescription>
                        {node
                            ? node.name +
                              " · " +
                              node.node_id +
                              " / 修订 " +
                              node.revision
                            : "新节点通过快照预检和人工审批后才会进入采集清单。"}
                    </DialogDescription>
                </DialogHeader>
                <form onSubmit={submit} className="grid grid-cols-2 gap-4">
                    {action === Action.Create && (
                        <>
                            <label>
                                节点 ID
                                <Input
                                    required
                                    name="node_id"
                                    placeholder="n01"
                                />
                            </label>
                            <label>
                                服务 ID
                                <Input
                                    required
                                    name="server_id"
                                    placeholder="tw01"
                                />
                            </label>
                            <label>
                                历史来源
                                <Input
                                    required
                                    name="source_id"
                                    placeholder="disk-01"
                                />
                            </label>
                            <label>
                                私网快照地址
                                <Input
                                    required
                                    name="snapshot_addr"
                                    placeholder="10.24.0.1:9443"
                                />
                            </label>
                            <label className="col-span-2">
                                实例 ID
                                <Input
                                    required
                                    name="instance_id"
                                    pattern="[a-f0-9]{32}"
                                    placeholder="32 位小写十六进制"
                                />
                            </label>
                        </>
                    )}
                    {(action === Action.Create || action === Action.Rotate) && (
                        <label className="col-span-2">
                            证书指纹 · SHA-256
                            <Input
                                required
                                name="auth_fp"
                                pattern="[a-f0-9]{64}"
                                placeholder="64 位小写十六进制"
                            />
                        </label>
                    )}
                    {(action === Action.Create || action === Action.Edit) && (
                        <>
                            <label>
                                名称
                                <Input
                                    required
                                    name="name"
                                    defaultValue={node?.name}
                                    maxLength={96}
                                />
                            </label>
                            <label>
                                区域
                                <Input
                                    required
                                    name="region"
                                    defaultValue={node?.region}
                                    maxLength={96}
                                />
                            </label>
                            {action === Action.Create && (
                                <label>
                                    采集模式
                                    <select name="mode">
                                        <option value={Mode.EdgePush}>
                                            边缘推送
                                        </option>
                                        <option value={Mode.CentralScrape}>
                                            中心抓取
                                        </option>
                                    </select>
                                </label>
                            )}
                            <label>
                                调度权重
                                <Input
                                    type="number"
                                    required
                                    name="weight"
                                    min={1}
                                    max={65535}
                                    defaultValue={node?.weight ?? 1}
                                />
                            </label>
                            <label className="col-span-2">
                                <input
                                    type="checkbox"
                                    name="public"
                                    defaultChecked={node?.public}
                                />{" "}
                                在公开统计中显示
                            </label>
                        </>
                    )}
                    {action === Action.Approve && (
                        <>
                            <div className="col-span-2 text-xs break-all leading-6 bg-slate-50 p-3 rounded-md">
                                实例 · {node?.instance_id}
                                <br />
                                来源 · {node?.source_id}
                                <br />
                                指纹 · {node?.auth_fp}
                                <br />
                                提交时将连接 {node?.snapshot_addr}{" "}
                                校验快照与落盘回执。
                            </div>
                            <label className="col-span-2">
                                <input
                                    required
                                    type="checkbox"
                                    name="source_verified"
                                />{" "}
                                已核对历史来源与数据目录，无重复继承
                            </label>
                        </>
                    )}
                    {action === Action.Retire && (
                        <>
                            <label className="col-span-2">
                                <input
                                    required
                                    type="checkbox"
                                    name="traffic_stopped"
                                />{" "}
                                已确认负载均衡停止分发流量
                            </label>
                            <label className="col-span-2">
                                <input
                                    required
                                    type="checkbox"
                                    name="tail_confirmed"
                                />{" "}
                                尾批样本已入库，确认永久退役
                            </label>
                        </>
                    )}
                    <label className="col-span-2">
                        操作理由
                        <Input
                            required
                            name="reason"
                            maxLength={240}
                            placeholder="填写工单号或变更原因，计入审计日志"
                        />
                    </label>
                    {error && (
                        <p
                            role="alert"
                            className="col-span-2 text-sm text-red-700"
                        >
                            {error}
                        </p>
                    )}
                    <DialogFooter className="col-span-2">
                        <Button
                            type="button"
                            variant="outline"
                            disabled={busy}
                            onClick={close}
                        >
                            取消
                        </Button>
                        <Button
                            variant={danger ? "destructive" : "default"}
                            disabled={busy}
                        >
                            {busy ? "提交中…" : titles[action]}
                        </Button>
                    </DialogFooter>
                </form>
            </DialogContent>
        </Dialog>
    );
}
