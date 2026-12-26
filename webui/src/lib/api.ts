import { z } from "zod";
import {
    approveNode,
    createNode,
    deleteNode,
    drainNode,
    editNode,
    issueNodeCertificate,
    issueNodeToken,
    retireNode,
    resumeNode,
    revokeNodeToken,
    rotateNode,
    type Approval,
    type Edit,
    type EndpointMode,
    type Gap,
    type Group,
    type IssueRequest,
    type IssuedCertificate,
    type IssuedToken,
    type Lifecycle,
    type Manual,
    type Mark,
    type Mode as CaptureMode,
    type Node,
    type Note,
    type Preflight,
    type Receipt,
    type Retirement,
    type Role as SessionRole,
    type Rotation,
    type Session,
} from "@/generated/admin";
import {
    getSessionOptions,
    listGapsOptions,
    listGapsQueryKey,
    listNodesOptions,
    listNodesQueryKey,
    listTargetsOptions,
    listTargetsQueryKey,
    listWatermarksOptions,
    listWatermarksQueryKey,
} from "@/generated/admin/@tanstack/react-query.gen";
import { client } from "@/generated/admin/client.gen";
import { zFailure } from "@/generated/admin/zod.gen";

export type {
    Approval,
    CaptureMode,
    Edit,
    EndpointMode,
    Gap as LedgerGap,
    Group as DiscoveryGroup,
    IssueRequest,
    IssuedCertificate,
    IssuedToken,
    Lifecycle,
    Manual,
    Mark as Watermark,
    Node as NodeRow,
    Note,
    Preflight,
    Receipt,
    Retirement,
    Rotation,
    Session as SessionInfo,
    SessionRole,
};

export const Status = {
    Active: "active",
    Pending: "pending",
    Draining: "draining",
    Retired: "retired",
} as const satisfies Record<string, Lifecycle>;
export type Status = Lifecycle;

export const Role = {
    Viewer: "viewer",
    Admin: "admin",
} as const satisfies Record<string, SessionRole>;
export type Role = SessionRole;

export const Mode = {
    EdgePush: "edge_push",
    CentralScrape: "central_scrape",
} as const satisfies Record<string, CaptureMode>;
export type Mode = CaptureMode;

export enum Action {
    Create = "create",
    Edit = "edit",
    Approve = "approve",
    Rotate = "rotate",
    RevokeToken = "revoke_token",
    Drain = "drain",
    Resume = "resume",
    Delete = "delete",
    Retire = "retire",
}

export const states: readonly Status[] = [
    Status.Active,
    Status.Pending,
    Status.Draining,
    Status.Retired,
];

const HTTP_ERRORS: Record<number, string> = {
    400: "请核对必填字段、地址范围及格式。",
    401: "登录已过期，请重新登录。",
    403: "身份、会话或证书校验失败，请刷新后再试。",
    404: "目标节点不存在或已被移除。",
    409: "身份重复、状态冲突或快照未通过预检。",
    412: "节点版本已更新，请关闭窗口并刷新后核对。",
    428: "缺少幂等键或并发版本请求头，请重试。",
    503: "服务或快照暂时不可用，请检查连接。",
};

client.setConfig({
    baseUrl: "",
    cache: "no-store",
});

client.interceptors.error.use((error, response) => {
    if (error instanceof z.ZodError) {
        return new Error("服务端响应格式与协议契约不匹配");
    }
    if (response && !response.ok) {
        const parsed = zFailure.safeParse(error);
        const revHint =
            response.status === 412 &&
            parsed.success &&
            parsed.data.revision != null
                ? `（最新修订 ${parsed.data.revision}）`
                : "";
        return new Error(
            (HTTP_ERRORS[response.status] ??
                `请求失败（HTTP ${response.status}）`) + revHint,
        );
    }
    if (error instanceof Error) {
        return error;
    }
    return new Error("网络连接异常，请检查控制面连接。");
});

const IDENTIFIER_RE = /^[A-Za-z0-9._-]{1,64}$/;
const INSTANCE_ID_RE = /^[a-f0-9]{32}$/;
const FINGERPRINT_RE = /^[a-f0-9]{64}$/;
const IPV4_PORT_RE =
    /^(?:(?:25[0-5]|2[0-4]\d|1?\d?\d)\.){3}(?:25[0-5]|2[0-4]\d|1?\d?\d):(?:[1-9]\d{0,4})$/;

function isValidSocketAddrV4(value: string): boolean {
    if (!IPV4_PORT_RE.test(value)) return false;
    const port = Number(value.split(":")[1]);
    return Number.isInteger(port) && port >= 1 && port <= 65535;
}

const nonEmptyTrimmed = (max: number, label: string) =>
    z
        .string()
        .trim()
        .min(1, `请填写${label}`)
        .max(max, `${label}最多 ${max} 个字符`);

export const identifierField = (label: string) =>
    z
        .string()
        .trim()
        .min(1, `请填写${label}`)
        .pipe(
            z
                .string()
                .max(64, `${label}最多 64 个字符`)
                .regex(IDENTIFIER_RE, `${label}仅支持字母、数字及 . _ -`),
        );

export const instanceIdField = z
    .string()
    .trim()
    .regex(INSTANCE_ID_RE, "实例 ID 需为 32 位小写十六进制");

export const fingerprintField = z
    .string()
    .trim()
    .regex(FINGERPRINT_RE, "证书指纹需为 64 位小写十六进制 SHA-256");

export const snapshotAddrField = z
    .string()
    .trim()
    .refine(isValidSocketAddrV4, "请输入合法的 IPv4:端口（如 10.24.0.1:9443）");

export const weightField = z
    .number({ message: "请输入有效数字" })
    .int("权重必须为整数")
    .min(1, "权重最小为 1")
    .max(65535, "权重最大为 65535");

export const reasonField = nonEmptyTrimmed(240, "操作理由");

export const validityDaysField = z
    .number({ message: "请输入有效天数" })
    .int("有效期必须为整数")
    .min(1, "有效期最短 1 天")
    .max(825, "有效期最长 825 天");

export const issueFormSchema = z.object({
    reason: reasonField,
    validity_days: validityDaysField,
}) satisfies z.ZodType<IssueRequest>;

export async function generatePlaceholderFingerprint(): Promise<string> {
    const entropy = new Uint8Array(32);
    crypto.getRandomValues(entropy);
    const digest = await crypto.subtle.digest("SHA-256", entropy);
    return Array.from(new Uint8Array(digest), (byte) =>
        byte.toString(16).padStart(2, "0"),
    ).join("");
}

/**
 * Directly invokes the generated SDK endpoint with a single-use Idempotency-Key.
 * Callers must never cache the returned private key in TanStack Query,
 * localStorage, or sessionStorage, and must wipe in-memory state on close.
 */
export async function issueNodeCertificateOnce(
    node: Node,
    body: IssueRequest,
    csrf: string,
): Promise<IssuedCertificate> {
    const { data } = await issueNodeCertificate({
        path: { id: node.node_id },
        body,
        headers: {
            "X-CSRF-Token": csrf,
            "Idempotency-Key": crypto.randomUUID(),
            "If-Match": `"${node.revision}"`,
        },
        cache: "no-store",
        throwOnError: true,
    });
    return data;
}

/**
 * Directly invokes the one-time push token endpoint with a fresh Idempotency-Key.
 * Callers must never cache the returned bearer token in TanStack Query or storage.
 */
export async function issueNodeTokenOnce(
    node: Node,
    body: Note,
    csrf: string,
): Promise<IssuedToken> {
    const { data } = await issueNodeToken({
        path: { id: node.node_id },
        body,
        headers: {
            "X-CSRF-Token": csrf,
            "Idempotency-Key": crypto.randomUUID(),
            "If-Match": `"${node.revision}"`,
        },
        cache: "no-store",
        throwOnError: true,
    });
    return data;
}

export const modeSchema = z.enum([Mode.EdgePush, Mode.CentralScrape]);

export const createFormSchema = z
    .object({
        node_id: identifierField("节点 ID"),
        server_id: identifierField("服务 ID"),
        source_id: identifierField("历史来源"),
        snapshot_addr: z.string().trim(),
        instance_id: z.string().trim(),
        auth_fp: z.string().trim(),
        name: nonEmptyTrimmed(96, "名称"),
        region: nonEmptyTrimmed(96, "区域"),
        mode: modeSchema,
        weight: weightField,
        public: z.boolean(),
        reason: reasonField,
    })
    .superRefine((val, ctx) => {
        if (val.mode === Mode.CentralScrape) {
            const addrRes = snapshotAddrField.safeParse(val.snapshot_addr);
            if (!addrRes.success) {
                ctx.addIssue({
                    code: "custom",
                    path: ["snapshot_addr"],
                    message:
                        addrRes.error.issues[0]?.message ??
                        "请填写私网快照地址",
                });
            }
            const instRes = instanceIdField.safeParse(val.instance_id);
            if (!instRes.success) {
                ctx.addIssue({
                    code: "custom",
                    path: ["instance_id"],
                    message:
                        instRes.error.issues[0]?.message ?? "请填写实例 ID",
                });
            }
            const fpRes = fingerprintField.safeParse(val.auth_fp);
            if (!fpRes.success) {
                ctx.addIssue({
                    code: "custom",
                    path: ["auth_fp"],
                    message: fpRes.error.issues[0]?.message ?? "请填写证书指纹",
                });
            }
        }
    });

export function toManualPayload(
    value: z.infer<typeof createFormSchema>,
): Manual {
    const base = {
        node_id: value.node_id,
        server_id: value.server_id,
        source_id: value.source_id,
        name: value.name,
        region: value.region,
        mode: value.mode,
        weight: value.weight,
        public: value.public,
        reason: value.reason,
    };
    if (value.mode === Mode.EdgePush) {
        return {
            ...base,
            snapshot_addr: null,
            instance_id: null,
            auth_fp: null,
        };
    }
    return {
        ...base,
        snapshot_addr: value.snapshot_addr,
        instance_id: value.instance_id,
        auth_fp: value.auth_fp,
    };
}

export const editFormSchema = z.object({
    name: nonEmptyTrimmed(96, "名称"),
    region: nonEmptyTrimmed(96, "区域"),
    weight: weightField,
    public: z.boolean(),
    reason: reasonField,
}) satisfies z.ZodType<Edit>;

export const rotateFormSchema = z.object({
    auth_fp: fingerprintField,
    reason: reasonField,
}) satisfies z.ZodType<Rotation>;

export const approveFormSchema = z.object({
    source_verified: z.boolean().refine((v) => v, "请先核对历史来源与数据目录"),
    reason: reasonField,
}) satisfies z.ZodType<Approval>;

export const retireFormSchema = z.object({
    traffic_stopped: z
        .boolean()
        .refine((v) => v, "请确认负载均衡已停止分发流量"),
    tail_confirmed: z.boolean().refine((v) => v, "请确认尾批样本已入库"),
    reason: reasonField,
}) satisfies z.ZodType<Retirement>;

export const reasonFormSchema = z.object({
    reason: reasonField,
}) satisfies z.ZodType<Note>;

export type Mutation =
    | { action: Action.Create; data: Manual }
    | { action: Action.Edit; data: Edit }
    | { action: Action.Approve; data: Approval }
    | { action: Action.Retire; data: Retirement }
    | { action: Action.Rotate; data: Rotation }
    | {
          action:
              Action.Delete | Action.Drain | Action.Resume | Action.RevokeToken;
          data: Note;
      };

export async function commit(
    change: Mutation,
    node: Node | undefined,
    csrf: string,
    key: string,
): Promise<Receipt> {
    const headers = {
        "X-CSRF-Token": csrf,
        "Idempotency-Key": key,
        "If-Match": `"${node?.revision ?? 0}"`,
    };

    if (change.action === Action.Create) {
        const { data } = await createNode({
            body: change.data,
            headers,
            throwOnError: true,
        });
        return data;
    }

    const id = node?.node_id ?? "";
    const path = { id };

    switch (change.action) {
        case Action.Edit: {
            const { data } = await editNode({
                path,
                body: change.data,
                headers,
                throwOnError: true,
            });
            return data;
        }
        case Action.Delete: {
            const { data } = await deleteNode({
                path,
                body: change.data,
                headers,
                throwOnError: true,
            });
            return data;
        }
        case Action.Approve: {
            const { data } = await approveNode({
                path,
                body: change.data,
                headers,
                throwOnError: true,
            });
            return data;
        }
        case Action.Drain: {
            const { data } = await drainNode({
                path,
                body: change.data,
                headers,
                throwOnError: true,
            });
            return data;
        }
        case Action.Resume: {
            const { data } = await resumeNode({
                path,
                body: change.data,
                headers,
                throwOnError: true,
            });
            return data;
        }
        case Action.Retire: {
            const { data } = await retireNode({
                path,
                body: change.data,
                headers,
                throwOnError: true,
            });
            return data;
        }
        case Action.Rotate: {
            const { data } = await rotateNode({
                path,
                body: change.data,
                headers,
                throwOnError: true,
            });
            return data;
        }
        case Action.RevokeToken: {
            const { data } = await revokeNodeToken({
                path,
                body: change.data,
                headers,
                throwOnError: true,
            });
            return data;
        }
    }
}

const POLL_INTERVAL_MS = 30_000;

export const sessionQueryOptions = () => ({
    ...getSessionOptions(),
    refetchInterval: POLL_INTERVAL_MS,
    retry: 1,
});

export const nodesQueryOptions = () => ({
    ...listNodesOptions(),
    refetchInterval: POLL_INTERVAL_MS,
    retry: 1,
});

export const watermarksQueryOptions = () => ({
    ...listWatermarksOptions(),
    refetchInterval: POLL_INTERVAL_MS,
    retry: 1,
});

export const gapsQueryOptions = () => ({
    ...listGapsOptions(),
    refetchInterval: POLL_INTERVAL_MS,
    retry: 1,
});

export const targetsQueryOptions = (nodeId: string) => ({
    ...listTargetsOptions(nodeId ? { query: { node_id: nodeId } } : undefined),
    refetchInterval: POLL_INTERVAL_MS,
    retry: 1,
});

export {
    listGapsQueryKey,
    listNodesQueryKey,
    listTargetsQueryKey,
    listWatermarksQueryKey,
};
