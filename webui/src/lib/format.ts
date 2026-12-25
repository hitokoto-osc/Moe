import { Action, Mode, Status } from "@/lib/api";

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
};

export const ACTIONS_BY_STATUS: Record<Status, readonly Action[]> = {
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
): string {
    if (!unixSeconds) return "暂无记录";
    const diffSec = Math.round(unixSeconds - Date.now() / 1000);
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
