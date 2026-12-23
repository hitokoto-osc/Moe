import { z } from "zod";
export enum Status {
    Active = "active",
    Pending = "pending",
    Draining = "draining",
    Retired = "retired",
}
export enum Role {
    Viewer = "viewer",
    Admin = "admin",
}
export enum Action {
    Create = "create",
    Edit = "edit",
    Approve = "approve",
    Rotate = "rotate",
    Drain = "drain",
    Resume = "resume",
    Delete = "delete",
    Retire = "retire",
}
export enum Mode {
    EdgePush = "edge_push",
    CentralScrape = "central_scrape",
}
export const mode = z.enum(Mode);
export const states = Object.values(Status);
const identity = {
    node_id: z.string(),
    instance_id: z.string(),
    server_id: z.string(),
    snapshot_addr: z.string(),
    auth_fp: z.string(),
    source_id: z.string(),
    mode,
};
const edit = {
    name: z.string(),
    region: z.string(),
    public: z.boolean(),
    weight: z.number().int().positive().max(65535),
};
const row = z.object({
    ...identity,
    ...edit,
    revision: z.number().int(),
    state: z.enum(Status),
    offline: z.boolean(),
    heartbeat_at: z.number().nullable(),
    version: z.string().nullable(),
    last_ok: z.number().nullable(),
    durable_at: z.number().nullable(),
});
export type NodeRow = z.infer<typeof row>;
const session = z.object({
    subject: z.string(),
    role: z.enum(Role),
    csrf_token: z.string(),
});
const mark = z.object({
    scope: z.string(),
    sealed_before: z.number(),
    generation: z.number(),
});
const gap = z.object({
    node_id: z.string(),
    site: z.string(),
    hour_utc: z.number(),
});
const group = z.object({
    targets: z.array(z.string()),
    labels: z.object({ __meta_moe_node_id: z.string(), __meta_moe_mode: mode }),
});
const receipt = row.pick({ node_id: true, revision: true, state: true });
const patch = z.object({ ...edit, reason: z.string() });
const create = patch.extend(identity);
type Why = { reason: string };
export type Mutation =
    | { action: Action.Create; data: z.infer<typeof create> }
    | { action: Action.Edit; data: z.infer<typeof patch> }
    | { action: Action.Approve; data: Why & { source_verified: boolean } }
    | {
          action: Action.Retire;
          data: Why & { traffic_stopped: boolean; tail_confirmed: boolean };
      }
    | { action: Action.Rotate; data: Why & { auth_fp: string } }
    | { action: Action.Delete | Action.Drain | Action.Resume; data: Why };

const errors: Record<number, string> = {
    400: "请核对必填字段、地址范围及格式。",
    401: "登录已过期，请重新登录。",
    403: "身份、会话或证书校验失败，请刷新后再试。",
    409: "身份重复、状态冲突或快照未通过预检。",
    412: "节点版本已更新，请关闭窗口并刷新后核对。",
    503: "服务或快照暂时不可用，请检查连接。",
};
async function request<T>(
    path: string,
    schema: z.ZodType<T>,
    init?: RequestInit,
): Promise<T> {
    const response = await fetch("/admin/api/v1/" + path, {
        cache: "no-store",
        ...init,
    });
    if (!response.ok)
        throw new Error(
            errors[response.status] ?? "请求失败 " + response.status,
        );
    const data: unknown = await response.json();
    const parsed = schema.safeParse(data);
    if (!parsed.success) throw new Error("响应格式异常");
    return parsed.data;
}
export async function inspect() {
    const [user, nodes, marks, gaps] = await Promise.all([
        request("session", session),
        request("nodes", row.array()),
        request("watermarks", mark.array()),
        request("gaps", gap.array()),
    ]);
    return { user, nodes, marks, gaps };
}
export type Inventory = Awaited<ReturnType<typeof inspect>>;
export const preview = (id: string) =>
    request(
        "targets" + (id ? "?node_id=" + encodeURIComponent(id) : ""),
        group.array(),
    );
export function commit(
    change: Mutation,
    node: NodeRow | undefined,
    csrf: string,
    key: string,
) {
    const { action, data } = change;
    const suffix =
        action === Action.Create
            ? ""
            : "/" +
              encodeURIComponent(node?.node_id ?? "") +
              ([Action.Edit, Action.Delete].includes(action)
                  ? ""
                  : "/" + action);
    return request("nodes" + suffix, receipt, {
        method:
            action === Action.Edit
                ? "PATCH"
                : action === Action.Delete
                  ? "DELETE"
                  : "POST",
        headers: {
            "Content-Type": "application/json",
            "X-CSRF-Token": csrf,
            "Idempotency-Key": key,
            "If-Match": '"' + (node?.revision ?? 0) + '"',
        },
        body: JSON.stringify(data),
    });
}
