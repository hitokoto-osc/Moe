import { Action, Mode, Status, type NodeRow } from "@/lib/api";

export const STATUS_LABELS: Record<Status, string> = {
    [Status.Active]: "已启用",
    [Status.Pending]: "待审批",
    [Status.Draining]: "摘流中",
    [Status.Retired]: "已退役",
};

export const STATUS_STYLES: Record<
    Status,
    { badge: string; dot: string; ring: string }
> = {
    [Status.Active]: {
        badge: "bg-[var(--status-active-bg)] text-[var(--status-active-fg)] border-transparent",
        dot: "bg-[var(--status-active-fg)]",
        ring: "ring-[var(--status-active-fg)]/35 border-[var(--status-active-fg)]/50",
    },
    [Status.Pending]: {
        badge: "bg-[var(--status-pending-bg)] text-[var(--status-pending-fg)] border-transparent",
        dot: "bg-[var(--status-pending-fg)]",
        ring: "ring-[var(--status-pending-fg)]/35 border-[var(--status-pending-fg)]/50",
    },
    [Status.Draining]: {
        badge: "bg-[var(--status-draining-bg)] text-[var(--status-draining-fg)] border-transparent",
        dot: "bg-[var(--status-draining-fg)]",
        ring: "ring-[var(--status-draining-fg)]/35 border-[var(--status-draining-fg)]/50",
    },
    [Status.Retired]: {
        badge: "bg-[var(--status-retired-bg)] text-[var(--status-retired-fg)] border-transparent",
        dot: "bg-[var(--status-retired-fg)]",
        ring: "ring-[var(--status-retired-fg)]/30 border-[var(--status-retired-fg)]/40",
    },
};

export const MODE_LABELS: Record<Mode, string> = {
    [Mode.EdgePush]: "边缘推送",
    [Mode.CentralScrape]: "中心抓取",
};

export const ACTION_TITLES: Record<Action, string> = {
    [Action.Create]: "添加节点",
    [Action.Edit]: "编辑节点",
    [Action.Delete]: "撤销申请",
    [Action.Approve]: "批准接入",
    [Action.Drain]: "摘流",
    [Action.Resume]: "恢复服务",
    [Action.Retire]: "永久退役",
    [Action.Rotate]: "轮换证书",
    [Action.RevokeToken]: "吊销推送令牌",
};

export const ACTION_WARNINGS: Partial<
    Record<Action, { title: string; body: string; destructive: boolean }>
> = {
    [Action.Drain]: {
        title: "摘流影响说明",
        body: "节点将进入摘流中状态；停止接纳新流量但仍保持尾批样本采集，确认排空后再决定恢复或永久退役。",
        destructive: false,
    },
    [Action.Retire]: {
        title: "不可逆操作警告",
        body: "永久退役后该节点将被移出服务发现并归档，无法再次恢复启用。请务必先核实流量停发与尾批样本落盘。",
        destructive: true,
    },
    [Action.Delete]: {
        title: "撤销节点注册申请",
        body: "该待审批节点将被标记退役并终止接入流程，操作会写入不可变审计日志。",
        destructive: true,
    },
    [Action.RevokeToken]: {
        title: "立即吊销推送令牌",
        body: "吊销后该节点当前生效及过渡中的推送令牌将立即失效，节点将无法继续上报指标与快照，直至重新签发新令牌。",
        destructive: true,
    },
};

export function getNodeActions(node: NodeRow): readonly Action[] {
    if (node.mode === Mode.EdgePush) {
        switch (node.state) {
            case Status.Pending:
                return [
                    Action.Approve,
                    Action.Edit,
                    Action.RevokeToken,
                    Action.Delete,
                ];
            case Status.Active:
                return [Action.Drain, Action.Edit, Action.RevokeToken];
            case Status.Draining:
                return [
                    Action.Resume,
                    Action.Retire,
                    Action.Edit,
                    Action.RevokeToken,
                ];
            case Status.Retired:
                return [];
        }
    }
    switch (node.state) {
        case Status.Pending:
            return [Action.Approve, Action.Edit, Action.Rotate, Action.Delete];
        case Status.Active:
            return [Action.Drain, Action.Edit, Action.Rotate];
        case Status.Draining:
            return [Action.Resume, Action.Retire, Action.Edit, Action.Rotate];
        case Status.Retired:
            return [];
    }
}

export const PREFLIGHT_FRESH_SECONDS = 30;

export function isPreflightFresh(
    seenAt: number,
    nowSec: number = Math.floor(Date.now() / 1000),
): boolean {
    const age = nowSec - seenAt;
    return age >= -5 && age <= PREFLIGHT_FRESH_SECONDS;
}

export function getEdgePushApproveBlocker(
    node: NodeRow,
    nowSec: number = Math.floor(Date.now() / 1000),
): string | null {
    if (node.mode !== Mode.EdgePush || node.state !== Status.Pending) {
        return null;
    }
    const preflight = node.preflight;
    if (!preflight) {
        return "尚未收到节点首包预检，请先签发推送令牌并在节点启动推送";
    }
    if (preflight.pending_import) {
        return "节点历史导入尚未完成（pending_import=true），导入完成后方可批准接入";
    }
    if (preflight.lifetime_all == null) {
        return "首包预检尚未包含累计总计（lifetime_all），请等待节点完成首次落盘";
    }
    if (preflight.server_id !== node.server_id) {
        return `预检服务 ID（${preflight.server_id}）与已注册服务 ID（${node.server_id}）不一致`;
    }
    if (node.instance_id && node.instance_id !== preflight.instance_id) {
        return "预检实例 ID 与节点已登记的实例 ID 不一致";
    }
    if (!isPreflightFresh(preflight.seen_at, nowSec)) {
        return "首包预检已超过 30 秒，请等待节点推送最新预检快照并刷新后再审批";
    }
    return null;
}

const integerFormatter = new Intl.NumberFormat("zh-CN");

export function formatInteger(value: number): string {
    return integerFormatter.format(Math.round(value));
}

const rtf = new Intl.RelativeTimeFormat("zh-CN", { numeric: "auto" });

export function formatAbsoluteTime(
    unixSeconds: number | null | undefined,
): string {
    if (!unixSeconds) return "暂无记录";
    return new Date(unixSeconds * 1000).toLocaleString("zh-CN", {
        timeZone: "Asia/Shanghai",
        hour12: false,
    });
}

export function formatRelativeTime(
    unixSeconds: number | null | undefined,
    nowSec: number = Date.now() / 1000,
): string {
    if (!unixSeconds) return "暂无记录";
    const diffSec = Math.round(unixSeconds - nowSec);
    const abs = Math.abs(diffSec);
    if (abs < 60) return rtf.format(diffSec, "second");
    if (abs < 3600) return rtf.format(Math.round(diffSec / 60), "minute");
    if (abs < 86400) return rtf.format(Math.round(diffSec / 3600), "hour");
    return rtf.format(Math.round(diffSec / 86400), "day");
}

export function formatClockTime(timestampMs: number): string {
    if (!timestampMs) return "—";
    return new Date(timestampMs).toLocaleTimeString("zh-CN", {
        timeZone: "Asia/Shanghai",
        hour12: false,
    });
}
