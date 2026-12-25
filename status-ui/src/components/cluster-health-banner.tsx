import { AlertTriangle, CheckCircle2, Clock, ShieldAlert } from "lucide-react";
import { motion } from "motion/react";
import { Badge } from "@/components/ui/badge";
import { Skeleton } from "@/components/ui/skeleton";
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from "@/components/ui/tooltip";
import type { Statistic } from "@/lib/api";
import { formatAbsoluteTime, formatRelativeTime } from "@/lib/format";
import { cn } from "@/lib/utils";

type ClusterHealth = "healthy" | "degraded" | "outage" | "pending";

export function ClusterHealthBanner({
    v1Data,
    isLoading,
    healthOk,
}: {
    v1Data: Statistic | undefined;
    isLoading: boolean;
    healthOk: boolean;
}) {
    if (isLoading && !v1Data) {
        return <Skeleton className="h-24 w-full rounded-2xl" />;
    }

    const onlineCount = v1Data?.children?.length ?? 0;
    const downCount = v1Data?.down_server.length ?? 0;
    const totalCount = onlineCount + downCount;

    let state: ClusterHealth = "pending";
    if (v1Data && totalCount > 0) {
        if (downCount === 0) state = "healthy";
        else if (onlineCount > 0) state = "degraded";
        else state = "outage";
    }

    const meta = {
        healthy: {
            icon: CheckCircle2,
            title: "服务运行正常",
            subtitle: `${onlineCount} / ${totalCount} 个节点在线响应。`,
            shell: "border-[var(--status-healthy-fg)]/25 bg-[var(--status-healthy-bg)]/55",
            iconCls:
                "bg-[var(--status-healthy-bg)] text-[var(--status-healthy-fg)]",
            dotCls: "bg-[var(--status-healthy-fg)]",
            badgeText: "正常",
        },
        degraded: {
            icon: AlertTriangle,
            title: "部分节点异常",
            subtitle: `${onlineCount} 个节点在线，${downCount} 个节点暂不可达。`,
            shell: "border-[var(--status-degraded-fg)]/30 bg-[var(--status-degraded-bg)]/55",
            iconCls:
                "bg-[var(--status-degraded-bg)] text-[var(--status-degraded-fg)]",
            dotCls: "bg-[var(--status-degraded-fg)]",
            badgeText: `${downCount} 节点异常`,
        },
        outage: {
            icon: ShieldAlert,
            title: "服务暂不可达",
            subtitle: `${downCount} 个节点当前均未响应，历史统计仍可查阅。`,
            shell: "border-[var(--status-outage-fg)]/35 bg-[var(--status-outage-bg)]/55",
            iconCls:
                "bg-[var(--status-outage-bg)] text-[var(--status-outage-fg)]",
            dotCls: "bg-[var(--status-outage-fg)]",
            badgeText: "离线",
        },
        pending: {
            icon: Clock,
            title: healthOk ? "等待节点上报" : "正在连接状态服务",
            subtitle: "尚未收到实时状态，页面将自动刷新。",
            shell: "border-border bg-card",
            iconCls: "bg-muted text-muted-foreground",
            dotCls: "bg-muted-foreground",
            badgeText: "暂未就绪",
        },
    }[state];

    const Icon = meta.icon;

    return (
        <motion.section
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.28, ease: [0.22, 1, 0.36, 1] }}
            className={cn(
                "flex flex-col justify-between gap-4 rounded-2xl border px-5 py-5 sm:flex-row sm:items-center sm:px-6",
                meta.shell,
            )}
            aria-label="服务整体状态"
        >
            <div className="flex items-start gap-3.5 sm:items-center">
                <div
                    className={cn(
                        "grid size-11 shrink-0 place-items-center rounded-xl border border-current/10",
                        meta.iconCls,
                    )}
                >
                    <Icon className="size-5" />
                </div>
                <div className="min-w-0 space-y-1">
                    <div className="flex flex-wrap items-center gap-2">
                        <h1 className="text-lg font-bold tracking-tight text-foreground sm:text-xl">
                            {meta.title}
                        </h1>
                        <Badge
                            variant="outline"
                            className="gap-1.5 border-current/15 bg-background/75 text-xs font-medium"
                        >
                            <span
                                className={cn(
                                    "size-1.5 rounded-full",
                                    meta.dotCls,
                                    state === "healthy" && "animate-pulse",
                                )}
                            />
                            {meta.badgeText}
                        </Badge>
                    </div>
                    <p className="text-xs leading-relaxed text-muted-foreground sm:text-sm">
                        {meta.subtitle}
                    </p>
                </div>
            </div>

            <div className="flex flex-wrap items-center gap-2 sm:flex-col sm:items-end sm:gap-1.5">
                {v1Data?.version && (
                    <Badge variant="secondary" className="font-mono text-xs">
                        v{v1Data.version}
                    </Badge>
                )}
                {v1Data?.last_updated ? (
                    <Tooltip>
                        <TooltipTrigger asChild>
                            <span className="cursor-default font-mono text-xs tabular-nums text-muted-foreground underline decoration-border decoration-dotted underline-offset-4">
                                更新于{" "}
                                {formatRelativeTime(v1Data.last_updated, "ms")}
                            </span>
                        </TooltipTrigger>
                        <TooltipContent>
                            {formatAbsoluteTime(v1Data.last_updated, "ms")}{" "}
                            (UTC+8)
                        </TooltipContent>
                    </Tooltip>
                ) : (
                    <span className="text-xs text-muted-foreground">
                        暂无更新
                    </span>
                )}
            </div>
        </motion.section>
    );
}
