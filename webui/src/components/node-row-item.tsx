import { useEffect, useState } from "react";
import {
    Activity,
    AlertTriangle,
    CheckCircle2,
    ChevronDown,
    Clock,
    Globe,
    KeyRound,
    Lock,
    Send,
    Server,
} from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { CopyButton } from "@/components/copy-button";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
    Collapsible,
    CollapsibleContent,
    CollapsibleTrigger,
} from "@/components/ui/collapsible";
import { Separator } from "@/components/ui/separator";
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from "@/components/ui/tooltip";
import { Action, Mode, Status, type NodeRow } from "@/lib/api";
import {
    ACTION_TITLES,
    formatAbsoluteTime,
    formatInteger,
    formatRelativeTime,
    getEdgePushApproveBlocker,
    getNodeActions,
    isPreflightFresh,
    MODE_LABELS,
    STATUS_LABELS,
    STATUS_STYLES,
} from "@/lib/format";
import { cn } from "@/lib/utils";

function TimeCell({
    label,
    value,
}: {
    label: string;
    value: number | null | undefined;
}) {
    const abs = formatAbsoluteTime(value);
    const rel = formatRelativeTime(value);

    return (
        <div className="flex flex-col gap-0.5">
            <span className="text-[11px] text-muted-foreground">{label}</span>
            {value ? (
                <Tooltip>
                    <TooltipTrigger asChild>
                        <span className="w-fit cursor-default font-mono text-xs tabular-nums text-foreground underline decoration-border decoration-dotted underline-offset-4">
                            {rel}
                        </span>
                    </TooltipTrigger>
                    <TooltipContent>{abs}</TooltipContent>
                </Tooltip>
            ) : (
                <span className="text-xs text-muted-foreground">暂无记录</span>
            )}
        </div>
    );
}

function MonoCopyField({
    label,
    value,
    truncate = false,
}: {
    label: string;
    value: string;
    truncate?: boolean;
}) {
    return (
        <div className="flex flex-col gap-0.5 min-w-0">
            <span className="text-[11px] text-muted-foreground">{label}</span>
            <div className="flex items-center gap-1 min-w-0">
                <code
                    className={cn(
                        "font-mono text-xs text-foreground",
                        truncate ? "truncate" : "break-all",
                    )}
                    title={value}
                >
                    {value}
                </code>
                <CopyButton value={value} label={label} className="shrink-0" />
            </div>
        </div>
    );
}

function LivenessIndicator({
    node,
    nowSec,
    approveBlocker,
}: {
    node: NodeRow;
    nowSec: number;
    approveBlocker: string | null;
}) {
    if (node.state === Status.Retired) {
        return (
            <span className="inline-flex items-center gap-1.5 text-xs text-muted-foreground">
                <Clock className="size-3.5" />
                已归档
            </span>
        );
    }
    const isEdgePush = node.mode === Mode.EdgePush;
    if (node.offline) {
        return (
            <Badge
                variant="outline"
                className="gap-1 border-transparent bg-[var(--status-offline-bg)] px-2 py-0.5 text-[11px] font-medium text-[var(--status-offline-fg)]"
            >
                <AlertTriangle className="size-3" />
                {isEdgePush ? "推送超时" : "探测超时"}
            </Badge>
        );
    }
    if (isEdgePush) {
        if (node.state === Status.Pending && node.preflight) {
            const ready = approveBlocker === null;
            const fresh = isPreflightFresh(node.preflight.seen_at, nowSec);
            const label = ready
                ? "预检就绪"
                : node.preflight.pending_import
                  ? "历史导入中"
                  : !fresh
                    ? "预检过期"
                    : "预检未通过";
            return (
                <span
                    className={cn(
                        "inline-flex items-center gap-1.5 text-xs font-medium",
                        ready
                            ? "text-[var(--status-active-fg)]"
                            : "text-[var(--status-pending-fg)]",
                    )}
                >
                    <Send className="size-3.5" />
                    {label}
                </span>
            );
        }
        if (node.last_report_at) {
            return (
                <span className="inline-flex items-center gap-1.5 text-xs font-medium text-[var(--status-active-fg)]">
                    <Activity className="size-3.5" />
                    推送正常
                </span>
            );
        }
        return (
            <span className="inline-flex items-center gap-1.5 text-xs text-muted-foreground">
                <Clock className="size-3.5" />
                等待推送
            </span>
        );
    }
    if (node.heartbeat_at || node.last_ok) {
        return (
            <span className="inline-flex items-center gap-1.5 text-xs font-medium text-[var(--status-active-fg)]">
                <Activity className="size-3.5" />
                心跳正常
            </span>
        );
    }
    return (
        <span className="inline-flex items-center gap-1.5 text-xs text-muted-foreground">
            <Clock className="size-3.5" />
            等待探测
        </span>
    );
}

export function NodeRowItem({
    node,
    canWrite,
    canIssueCert,
    onAction,
    onIssueCert,
    onIssueToken,
}: {
    node: NodeRow;
    canWrite: boolean;
    canIssueCert: boolean;
    onAction: (node: NodeRow, action: Action) => void;
    onIssueCert: (node: NodeRow) => void;
    onIssueToken: (node: NodeRow) => void;
}) {
    const [open, setOpen] = useState(false);
    const [nowSec, setNowSec] = useState(() => Math.floor(Date.now() / 1000));
    const statusStyle = STATUS_STYLES[node.state];
    const isEdgePush = node.mode === Mode.EdgePush;
    const nodeActions = getNodeActions(node);
    const showIssueCert =
        canWrite &&
        canIssueCert &&
        !isEdgePush &&
        node.state !== Status.Retired;
    const showIssueToken =
        canWrite && isEdgePush && node.state !== Status.Retired;
    const preflight = node.preflight;

    useEffect(() => {
        if (!isEdgePush || node.state !== Status.Pending || !preflight) {
            return;
        }
        setNowSec(Math.floor(Date.now() / 1000));
        const timer = window.setInterval(() => {
            setNowSec(Math.floor(Date.now() / 1000));
        }, 1000);
        return () => window.clearInterval(timer);
    }, [isEdgePush, node.state, preflight]);

    const preflightFresh = preflight
        ? isPreflightFresh(preflight.seen_at, nowSec)
        : false;
    const approveBlocker = getEdgePushApproveBlocker(node, nowSec);

    return (
        <Collapsible open={open} onOpenChange={setOpen} className="border-t">
            <CollapsibleTrigger asChild>
                <button
                    type="button"
                    className={cn(
                        "flex w-full items-center gap-3 px-4 py-3.5 text-left transition-colors sm:px-5",
                        "hover:bg-muted/50 focus-visible:bg-muted/60 focus-visible:outline-none",
                        open && "bg-muted/40",
                    )}
                >
                    <div
                        className={cn(
                            "grid size-9 shrink-0 place-items-center rounded-lg border bg-muted/60 text-muted-foreground",
                            node.offline &&
                                node.state !== Status.Retired &&
                                "border-[var(--status-offline-fg)]/30 bg-[var(--status-offline-bg)] text-[var(--status-offline-fg)]",
                        )}
                    >
                        <Server className="size-4" />
                    </div>

                    <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                            <span className="truncate text-sm font-semibold text-foreground">
                                {node.name}
                            </span>
                            {node.offline && node.state !== Status.Retired && (
                                <Badge
                                    variant="outline"
                                    className="sm:hidden gap-1 border-transparent bg-[var(--status-offline-bg)] px-1.5 py-0 text-[10px] text-[var(--status-offline-fg)]"
                                >
                                    超时
                                </Badge>
                            )}
                        </div>
                        <div className="mt-0.5 flex flex-wrap items-center gap-x-2 gap-y-0.5 text-xs text-muted-foreground">
                            <span className="font-mono">{node.node_id}</span>
                            <span>·</span>
                            <span>{node.region}</span>
                            <span className="md:hidden">·</span>
                            <span className="md:hidden">
                                {MODE_LABELS[node.mode]}
                            </span>
                        </div>
                    </div>

                    <div className="hidden w-40 shrink-0 md:block">
                        <div className="truncate font-mono text-xs text-foreground">
                            {isEdgePush
                                ? node.state === Status.Pending
                                    ? preflight
                                        ? "已收首包预检"
                                        : "待签发令牌推送"
                                    : "Token 主动推送"
                                : node.snapshot_addr || "—"}
                        </div>
                        <div className="mt-0.5 text-xs text-muted-foreground">
                            {MODE_LABELS[node.mode]}
                        </div>
                    </div>

                    <div className="hidden w-28 shrink-0 sm:block">
                        <LivenessIndicator
                            node={node}
                            nowSec={nowSec}
                            approveBlocker={approveBlocker}
                        />
                        <div className="mt-0.5 font-mono text-[11px] tabular-nums text-muted-foreground">
                            {node.version ? `v${node.version}` : "—"}
                        </div>
                    </div>

                    <Badge
                        variant="outline"
                        className={cn("shrink-0 gap-1.5", statusStyle.badge)}
                    >
                        <span
                            className={cn(
                                "size-1.5 rounded-full",
                                statusStyle.dot,
                            )}
                        />
                        {STATUS_LABELS[node.state]}
                    </Badge>

                    <ChevronDown
                        className={cn(
                            "size-4 shrink-0 text-muted-foreground transition-transform duration-200",
                            open && "rotate-180",
                        )}
                    />
                </button>
            </CollapsibleTrigger>

            <AnimatePresence initial={false}>
                {open && (
                    <CollapsibleContent forceMount asChild>
                        <motion.div
                            initial={{ height: 0, opacity: 0 }}
                            animate={{ height: "auto", opacity: 1 }}
                            exit={{ height: 0, opacity: 0 }}
                            transition={{
                                duration: 0.2,
                                ease: [0.22, 1, 0.36, 1],
                            }}
                            className="overflow-hidden"
                        >
                            <div className="border-t border-dashed bg-muted/25 px-4 py-4 sm:px-5">
                                {isEdgePush &&
                                    node.state === Status.Pending && (
                                        <div className="mb-3.5 rounded-lg border bg-card p-3 text-xs">
                                            <div className="flex flex-wrap items-center justify-between gap-2">
                                                <span className="font-semibold text-foreground">
                                                    待审批首包预检
                                                </span>
                                                {preflight ? (
                                                    <Badge
                                                        variant={
                                                            approveBlocker ===
                                                            null
                                                                ? "outline"
                                                                : "destructive"
                                                        }
                                                        className={cn(
                                                            "gap-1 text-[11px]",
                                                            approveBlocker ===
                                                                null &&
                                                                "border-transparent bg-[var(--status-active-bg)] text-[var(--status-active-fg)]",
                                                        )}
                                                    >
                                                        {approveBlocker ===
                                                        null ? (
                                                            <CheckCircle2 className="size-3" />
                                                        ) : (
                                                            <AlertTriangle className="size-3" />
                                                        )}
                                                        {preflight.pending_import
                                                            ? "历史导入未完成"
                                                            : preflight.lifetime_all ==
                                                                null
                                                              ? "待首次落盘"
                                                              : preflight.server_id !==
                                                                  node.server_id
                                                                ? "服务 ID 不一致"
                                                                : node.instance_id &&
                                                                    node.instance_id !==
                                                                        preflight.instance_id
                                                                  ? "实例 ID 不一致"
                                                                  : preflightFresh
                                                                    ? `30s 内新鲜（${formatRelativeTime(preflight.seen_at, nowSec)}）· 可审批`
                                                                    : `预检已过期（${formatRelativeTime(preflight.seen_at, nowSec)}）`}
                                                    </Badge>
                                                ) : (
                                                    <Badge
                                                        variant="secondary"
                                                        className="text-[11px]"
                                                    >
                                                        等待首包上报
                                                    </Badge>
                                                )}
                                            </div>
                                            {preflight ? (
                                                <div className="mt-2.5 grid gap-2 sm:grid-cols-2 lg:grid-cols-4">
                                                    <MonoCopyField
                                                        label="preflight_instance_id"
                                                        value={
                                                            preflight.instance_id
                                                        }
                                                        truncate
                                                    />
                                                    <MonoCopyField
                                                        label="preflight_server_id"
                                                        value={
                                                            preflight.server_id
                                                        }
                                                        truncate
                                                    />
                                                    <div className="flex flex-col gap-0.5">
                                                        <span className="text-[11px] text-muted-foreground">
                                                            历史累计
                                                            (lifetime_all)
                                                        </span>
                                                        <span className="font-mono text-xs tabular-nums text-foreground">
                                                            {preflight.lifetime_all !=
                                                            null
                                                                ? formatInteger(
                                                                      preflight.lifetime_all,
                                                                  )
                                                                : "待首次落盘"}
                                                        </span>
                                                    </div>
                                                    <TimeCell
                                                        label="预检时间"
                                                        value={
                                                            preflight.seen_at
                                                        }
                                                    />
                                                </div>
                                            ) : (
                                                <p className="mt-1.5 text-muted-foreground">
                                                    请先点击下方「签发推送令牌」，在节点配置{" "}
                                                    <code className="font-mono text-foreground">
                                                        moe.token
                                                    </code>{" "}
                                                    启动推送，收到 30
                                                    秒内有效预检后即可点击「批准接入」。
                                                </p>
                                            )}
                                        </div>
                                    )}

                                <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
                                    <div className="space-y-2.5">
                                        <div className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                                            基础配置
                                        </div>
                                        <div className="grid grid-cols-2 gap-2.5 text-xs">
                                            <div>
                                                <span className="block text-[11px] text-muted-foreground">
                                                    修订版本
                                                </span>
                                                <span className="font-mono tabular-nums text-foreground">
                                                    rev {node.revision}
                                                </span>
                                            </div>
                                            <div>
                                                <span className="block text-[11px] text-muted-foreground">
                                                    调度权重
                                                </span>
                                                <span className="font-mono tabular-nums text-foreground">
                                                    {node.weight}
                                                </span>
                                            </div>
                                            <div>
                                                <span className="block text-[11px] text-muted-foreground">
                                                    采集模式
                                                </span>
                                                <span className="text-foreground">
                                                    {MODE_LABELS[node.mode]}
                                                </span>
                                            </div>
                                            <div>
                                                <span className="block text-[11px] text-muted-foreground">
                                                    公开统计
                                                </span>
                                                <span className="inline-flex items-center gap-1 text-foreground">
                                                    {node.public ? (
                                                        <>
                                                            <Globe className="size-3 text-[var(--status-active-fg)]" />
                                                            公开
                                                        </>
                                                    ) : (
                                                        <>
                                                            <Lock className="size-3 text-muted-foreground" />
                                                            内部
                                                        </>
                                                    )}
                                                </span>
                                            </div>
                                        </div>
                                    </div>

                                    <div className="space-y-2.5">
                                        <div className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                                            {isEdgePush
                                                ? "推送与落盘状态"
                                                : "探测与落盘状态"}
                                        </div>
                                        <div className="grid grid-cols-2 gap-2.5">
                                            {isEdgePush ? (
                                                <TimeCell
                                                    label="最近推送"
                                                    value={node.last_report_at}
                                                />
                                            ) : (
                                                <TimeCell
                                                    label="最近心跳"
                                                    value={node.heartbeat_at}
                                                />
                                            )}
                                            <TimeCell
                                                label={
                                                    isEdgePush
                                                        ? "快照入库"
                                                        : "最近探测"
                                                }
                                                value={node.last_ok}
                                            />
                                            <TimeCell
                                                label="最新落盘"
                                                value={node.durable_at}
                                            />
                                            <div className="flex flex-col gap-0.5">
                                                <span className="text-[11px] text-muted-foreground">
                                                    上报版本
                                                </span>
                                                <span className="font-mono text-xs text-foreground">
                                                    {node.version ?? "—"}
                                                </span>
                                            </div>
                                        </div>
                                    </div>

                                    <div className="space-y-2.5 sm:col-span-2 lg:col-span-1">
                                        <div className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                                            网络与身份标识
                                        </div>
                                        <div className="grid grid-cols-1 gap-2">
                                            {isEdgePush ? (
                                                <div className="flex flex-col gap-0.5">
                                                    <span className="text-[11px] text-muted-foreground">
                                                        接入方式
                                                    </span>
                                                    <span className="font-mono text-xs text-foreground">
                                                        Bearer 推送令牌 (:8082
                                                        /ingest/v1)
                                                    </span>
                                                </div>
                                            ) : (
                                                <MonoCopyField
                                                    label="私网快照地址"
                                                    value={node.snapshot_addr}
                                                    truncate
                                                />
                                            )}
                                            <div className="grid grid-cols-2 gap-2">
                                                <MonoCopyField
                                                    label="服务 ID"
                                                    value={node.server_id}
                                                    truncate
                                                />
                                                <MonoCopyField
                                                    label="历史来源"
                                                    value={node.source_id}
                                                    truncate
                                                />
                                            </div>
                                        </div>
                                    </div>
                                </div>

                                <Separator className="my-3.5" />

                                <div className="grid gap-2.5 sm:grid-cols-2">
                                    {node.instance_id ? (
                                        <MonoCopyField
                                            label="实例 ID"
                                            value={node.instance_id}
                                        />
                                    ) : (
                                        <div className="flex flex-col gap-0.5">
                                            <span className="text-[11px] text-muted-foreground">
                                                实例 ID
                                            </span>
                                            <span className="text-xs text-muted-foreground">
                                                待首包审批后绑定
                                            </span>
                                        </div>
                                    )}
                                    {isEdgePush ? (
                                        <div className="flex flex-col gap-0.5">
                                            <span className="text-[11px] text-muted-foreground">
                                                认证凭证
                                            </span>
                                            <span className="text-xs text-foreground">
                                                一次性推送令牌（摘要不对外展示）
                                            </span>
                                        </div>
                                    ) : (
                                        <MonoCopyField
                                            label="证书指纹 (SHA-256)"
                                            value={node.auth_fp}
                                        />
                                    )}
                                </div>

                                {canWrite &&
                                    (nodeActions.length > 0 ||
                                        showIssueCert ||
                                        showIssueToken) && (
                                        <>
                                            <Separator className="my-3.5" />
                                            <div className="flex flex-wrap items-center gap-2">
                                                {showIssueToken && (
                                                    <Button
                                                        type="button"
                                                        size="sm"
                                                        variant="secondary"
                                                        onClick={() =>
                                                            onIssueToken(node)
                                                        }
                                                    >
                                                        <KeyRound className="size-3.5" />
                                                        {node.state ===
                                                        Status.Pending
                                                            ? "签发推送令牌"
                                                            : "轮换推送令牌"}
                                                    </Button>
                                                )}
                                                {showIssueCert && (
                                                    <Button
                                                        type="button"
                                                        size="sm"
                                                        variant="secondary"
                                                        onClick={() =>
                                                            onIssueCert(node)
                                                        }
                                                    >
                                                        <KeyRound className="size-3.5" />
                                                        签发 / 轮换证书
                                                    </Button>
                                                )}
                                                {nodeActions.map((action) => {
                                                    const isDanger =
                                                        action ===
                                                            Action.Retire ||
                                                        action ===
                                                            Action.Delete ||
                                                        action ===
                                                            Action.RevokeToken;
                                                    const isPrimary =
                                                        action ===
                                                            Action.Approve ||
                                                        action ===
                                                            Action.Resume;
                                                    const blockedReason =
                                                        action ===
                                                        Action.Approve
                                                            ? approveBlocker
                                                            : null;
                                                    const button = (
                                                        <Button
                                                            key={action}
                                                            type="button"
                                                            size="sm"
                                                            variant={
                                                                isPrimary
                                                                    ? "default"
                                                                    : isDanger
                                                                      ? "destructive"
                                                                      : "outline"
                                                            }
                                                            disabled={
                                                                blockedReason !==
                                                                null
                                                            }
                                                            title={
                                                                blockedReason ??
                                                                undefined
                                                            }
                                                            onClick={() => {
                                                                if (
                                                                    blockedReason !==
                                                                    null
                                                                ) {
                                                                    return;
                                                                }
                                                                onAction(
                                                                    node,
                                                                    action,
                                                                );
                                                            }}
                                                        >
                                                            {
                                                                ACTION_TITLES[
                                                                    action
                                                                ]
                                                            }
                                                        </Button>
                                                    );
                                                    if (blockedReason) {
                                                        return (
                                                            <Tooltip
                                                                key={action}
                                                            >
                                                                <TooltipTrigger
                                                                    asChild
                                                                >
                                                                    <span className="inline-flex">
                                                                        {button}
                                                                    </span>
                                                                </TooltipTrigger>
                                                                <TooltipContent>
                                                                    {
                                                                        blockedReason
                                                                    }
                                                                </TooltipContent>
                                                            </Tooltip>
                                                        );
                                                    }
                                                    return button;
                                                })}
                                            </div>
                                        </>
                                    )}
                            </div>
                        </motion.div>
                    </CollapsibleContent>
                )}
            </AnimatePresence>
        </Collapsible>
    );
}
