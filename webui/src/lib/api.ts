import { z } from "zod";
import {
    approveNode,
    createNode,
    deleteNode,
    drainNode,
    editNode,
    getSession,
    listGaps,
    listNodes,
    listTargets,
    listWatermarks,
    retireNode,
    resumeNode,
    rotateNode,
    type Approval,
    type Edit,
    type Gap,
    type Group,
    type Lifecycle,
    type Manual,
    type Mark,
    type Mode as CaptureMode,
    type Node,
    type Note,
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
    Gap as LedgerGap,
    Group as DiscoveryGroup,
    Lifecycle,
    Manual,
    Mark as Watermark,
    Node as NodeRow,
    Note,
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
    Drain = "drain",
    Resume = "resume",
    Delete = "delete",
    Retire = "retire",
}

export const mode = z.enum([Mode.EdgePush, Mode.CentralScrape]);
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

export type Mutation =
    | { action: Action.Create; data: Manual }
    | { action: Action.Edit; data: Edit }
    | { action: Action.Approve; data: Approval }
    | { action: Action.Retire; data: Retirement }
    | { action: Action.Rotate; data: Rotation }
    | { action: Action.Delete | Action.Drain | Action.Resume; data: Note };

export async function inspect() {
    const [userRes, nodesRes, marksRes, gapsRes] = await Promise.all([
        getSession({ throwOnError: true }),
        listNodes({ throwOnError: true }),
        listWatermarks({ throwOnError: true }),
        listGaps({ throwOnError: true }),
    ]);
    return {
        user: userRes.data,
        nodes: nodesRes.data,
        marks: marksRes.data,
        gaps: gapsRes.data,
    };
}
export type Inventory = Awaited<ReturnType<typeof inspect>>;

export async function preview(id: string): Promise<Group[]> {
    const { data } = await listTargets({
        ...(id ? { query: { node_id: id } } : {}),
        throwOnError: true,
    });
    return data;
}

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
