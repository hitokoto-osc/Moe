import { useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { createFileRoute } from "@tanstack/react-router";
import {
    AlertCircle,
    KeyRound,
    Plus,
    RefreshCw,
    Search,
    ShieldCheck,
    X,
} from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { DiscoveryPreviewCard } from "@/components/discovery-preview-card";
import { HitokotoLogo } from "@/components/hitokoto-logo";
import { LedgerInspectionCard } from "@/components/ledger-inspection-card";
import { NodeCertificateIssueDialog } from "@/components/node-certificate-issue-dialog";
import {
    NodeMutationDialog,
    type Selection,
} from "@/components/node-mutation-dialog";
import { NodeRowItem } from "@/components/node-row-item";
import { NodeTokenIssueDialog } from "@/components/node-token-issue-dialog";
import {
    ALL_STATUS,
    StatusOverview,
    type StatusFilter,
} from "@/components/status-overview";
import { ThemeToggle } from "@/components/theme-toggle";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from "@/components/ui/tooltip";
import {
    Action,
    gapsQueryOptions,
    nodesQueryOptions,
    Role,
    sessionQueryOptions,
    states,
    Status,
    targetsQueryOptions,
    watermarksQueryOptions,
    type NodeRow,
} from "@/lib/api";
import {
    formatClockTime,
    getEdgePushApproveBlocker,
    STATUS_LABELS,
} from "@/lib/format";
import { cn } from "@/lib/utils";

export const Route = createFileRoute("/")({ component: Dashboard });

function Dashboard() {
    const [statusFilter, setStatusFilter] = useState<StatusFilter>(ALL_STATUS);
    const [query, setQuery] = useState("");
    const [edge, setEdge] = useState("");
    const [selection, setSelection] = useState<Selection>();
    const [issueTarget, setIssueTarget] = useState<NodeRow>();
    const [tokenTarget, setTokenTarget] = useState<NodeRow>();

    const sessionQuery = useQuery(sessionQueryOptions());
    const nodesQuery = useQuery(nodesQueryOptions());
    const watermarksQuery = useQuery(watermarksQueryOptions());
    const gapsQuery = useQuery(gapsQueryOptions());
    const targetsQuery = useQuery(targetsQueryOptions(edge));

    const user = sessionQuery.data;
    const nodes = nodesQuery.data ?? [];
    const primaryError =
        sessionQuery.error ??
        nodesQuery.error ??
        watermarksQuery.error ??
        gapsQuery.error;
    const hasInventoryError =
        sessionQuery.isError ||
        nodesQuery.isError ||
        watermarksQuery.isError ||
        gapsQuery.isError;
    const errorMessage =
        primaryError instanceof Error
            ? primaryError.message
            : hasInventoryError
              ? "刷新失败，当前显示旧数据"
              : "";
    const canWrite = user?.role === Role.Admin && !hasInventoryError;
    const canIssueCert = canWrite && user?.ca_issuer_enabled === true;
    const lastUpdated = formatClockTime(
        Math.max(
            sessionQuery.dataUpdatedAt,
            nodesQuery.dataUpdatedAt,
            watermarksQuery.dataUpdatedAt,
            gapsQuery.dataUpdatedAt,
        ),
    );
    const isRefreshing =
        sessionQuery.isFetching ||
        nodesQuery.isFetching ||
        watermarksQuery.isFetching ||
        gapsQuery.isFetching ||
        targetsQuery.isFetching;

    const liveSelection = useMemo<Selection | undefined>(() => {
        if (!selection) return undefined;
        if (!selection.node) return selection;
        const latest = nodes.find((n) => n.node_id === selection.node?.node_id);
        return latest ? { ...selection, node: latest } : selection;
    }, [nodes, selection]);

    const liveIssueTarget = useMemo(() => {
        if (!issueTarget) return undefined;
        return (
            nodes.find((n) => n.node_id === issueTarget.node_id) ?? issueTarget
        );
    }, [issueTarget, nodes]);

    const liveTokenTarget = useMemo(() => {
        if (!tokenTarget) return undefined;
        return (
            nodes.find((n) => n.node_id === tokenTarget.node_id) ?? tokenTarget
        );
    }, [nodes, tokenTarget]);

    const filtered = useMemo(() => {
        const needle = query.trim().toLowerCase();
        return nodes
            .filter(
                (n) =>
                    (statusFilter === ALL_STATUS || n.state === statusFilter) &&
                    (!needle ||
                        [n.name, n.region, n.node_id, n.snapshot_addr].some(
                            (field) => field.toLowerCase().includes(needle),
                        )),
            )
            .toSorted((a, b) => {
                // Surface offline active/draining nodes and pending approvals first
                const aAlert = a.offline && a.state !== Status.Retired ? 0 : 1;
                const bAlert = b.offline && b.state !== Status.Retired ? 0 : 1;
                if (aAlert !== bAlert) return aAlert - bAlert;
                const aPending = a.state === Status.Pending ? 0 : 1;
                const bPending = b.state === Status.Pending ? 0 : 1;
                return aPending - bPending;
            });
    }, [nodes, statusFilter, query]);

    const hasActiveFilters = statusFilter !== ALL_STATUS || query.trim() !== "";

    function handleRefresh() {
        void sessionQuery.refetch();
        void nodesQuery.refetch();
        void watermarksQuery.refetch();
        void gapsQuery.refetch();
        void targetsQuery.refetch();
    }

    return (
        <div className="min-h-dvh bg-background text-foreground">
            <header className="sticky top-0 z-30 border-b bg-card/90 backdrop-blur-md">
                <div className="mx-auto flex h-16 w-[94%] max-w-[1290px] items-center gap-3">
                    <div className="flex items-center gap-2.5">
                        <HitokotoLogo className="size-8 shrink-0" />
                        <span className="text-base font-bold tracking-tight">
                            Moe
                        </span>
                        <span className="hidden border-l pl-3 text-sm text-muted-foreground sm:inline">
                            管理控制台
                        </span>
                    </div>

                    <div className="ml-auto flex items-center gap-2">
                        {user?.ca_issuer_enabled && (
                            <Tooltip>
                                <TooltipTrigger asChild>
                                    <Badge
                                        variant="outline"
                                        className="hidden gap-1 border-[var(--status-active-fg)]/30 bg-[var(--status-active-bg)] px-2 py-0.5 text-[11px] font-medium text-[var(--status-active-fg)] md:inline-flex"
                                    >
                                        <KeyRound className="size-3" />
                                        内置 CA 已启用
                                    </Badge>
                                </TooltipTrigger>
                                <TooltipContent>
                                    已配置中间 CA，管理员可为待审批 / 运行中 /
                                    摘流中节点一键签发或轮换 mTLS 证书
                                </TooltipContent>
                            </Tooltip>
                        )}
                        {user && (
                            <div className="flex items-center gap-2 rounded-lg border bg-muted/40 px-2.5 py-1 text-xs">
                                <ShieldCheck className="size-3.5 text-primary" />
                                <span className="max-w-28 truncate font-medium sm:max-w-none">
                                    {user.subject}
                                </span>
                                <Badge
                                    variant={canWrite ? "secondary" : "outline"}
                                    className="hidden sm:inline-flex px-1.5 py-0 text-[11px]"
                                >
                                    {canWrite ? "操作员" : "只读"}
                                </Badge>
                            </div>
                        )}
                        <ThemeToggle />
                    </div>
                </div>
            </header>

            <main className="mx-auto w-[94%] max-w-[1290px] space-y-5 py-7">
                <div className="flex flex-wrap items-center justify-between gap-3">
                    <div>
                        <h1 className="text-2xl font-bold tracking-tight">
                            节点管理
                        </h1>
                        <p className="mt-1 text-xs text-muted-foreground tabular-nums">
                            每 30 秒自动同步 · 上次更新 {lastUpdated}
                        </p>
                    </div>
                    <div className="flex items-center gap-2">
                        <Button
                            type="button"
                            variant="outline"
                            onClick={handleRefresh}
                            disabled={isRefreshing}
                        >
                            <RefreshCw
                                className={cn(
                                    "size-4",
                                    isRefreshing && "animate-spin",
                                )}
                            />
                            刷新
                        </Button>
                        {canWrite && (
                            <Button
                                type="button"
                                onClick={() =>
                                    setSelection({ action: Action.Create })
                                }
                            >
                                <Plus className="size-4" />
                                添加节点
                            </Button>
                        )}
                    </div>
                </div>

                {errorMessage && (
                    <Alert variant="destructive">
                        <AlertCircle className="size-4" />
                        <AlertTitle>数据同步异常</AlertTitle>
                        <AlertDescription className="flex flex-wrap items-center justify-between gap-2">
                            <span>{errorMessage}</span>
                            <Button
                                type="button"
                                size="xs"
                                variant="outline"
                                onClick={handleRefresh}
                            >
                                重试
                            </Button>
                        </AlertDescription>
                    </Alert>
                )}

                <StatusOverview
                    nodes={nodes}
                    selected={statusFilter}
                    onSelect={setStatusFilter}
                />

                <div className="grid items-start gap-5 lg:grid-cols-[minmax(0,1fr)_370px]">
                    <Card className="gap-0 overflow-hidden py-0">
                        <CardHeader className="flex flex-col gap-3 px-4 py-4 sm:flex-row sm:items-center sm:justify-between sm:px-5">
                            <div className="flex items-center gap-2">
                                <CardTitle className="text-base">
                                    节点清单
                                </CardTitle>
                                <Badge
                                    variant="secondary"
                                    className="font-mono tabular-nums"
                                >
                                    {filtered.length} / {nodes.length}
                                </Badge>
                            </div>

                            <div className="flex w-full flex-col gap-2 sm:w-auto sm:flex-row sm:items-center">
                                <div className="relative flex-1 sm:w-52 sm:flex-initial">
                                    <Search className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground" />
                                    <Input
                                        type="search"
                                        className="pl-9"
                                        placeholder="名称、区域、ID 或地址"
                                        aria-label="搜索节点"
                                        value={query}
                                        onChange={(e) =>
                                            setQuery(e.target.value)
                                        }
                                    />
                                </div>

                                <div className="flex items-center gap-2">
                                    <Select
                                        value={statusFilter}
                                        onValueChange={(val) =>
                                            setStatusFilter(val as StatusFilter)
                                        }
                                    >
                                        <SelectTrigger
                                            className="w-full sm:w-32"
                                            aria-label="状态筛选"
                                        >
                                            <SelectValue />
                                        </SelectTrigger>
                                        <SelectContent>
                                            <SelectItem value={ALL_STATUS}>
                                                全部状态
                                            </SelectItem>
                                            {states.map((s) => (
                                                <SelectItem key={s} value={s}>
                                                    {STATUS_LABELS[s]}
                                                </SelectItem>
                                            ))}
                                        </SelectContent>
                                    </Select>

                                    {hasActiveFilters && (
                                        <Button
                                            type="button"
                                            variant="ghost"
                                            size="sm"
                                            className="shrink-0 text-muted-foreground"
                                            onClick={() => {
                                                setStatusFilter(ALL_STATUS);
                                                setQuery("");
                                            }}
                                        >
                                            <X className="size-3.5" />
                                            重置
                                        </Button>
                                    )}
                                </div>
                            </div>
                        </CardHeader>

                        <CardContent className="p-0">
                            {nodesQuery.isLoading && !nodesQuery.data ? (
                                <div className="divide-y border-t">
                                    {[1, 2, 3, 4].map((i) => (
                                        <div
                                            key={i}
                                            className="flex items-center gap-3 px-5 py-4"
                                        >
                                            <Skeleton className="size-9 rounded-lg" />
                                            <div className="flex-1 space-y-2">
                                                <Skeleton className="h-4 w-36" />
                                                <Skeleton className="h-3 w-24" />
                                            </div>
                                            <Skeleton className="h-6 w-16 rounded-full" />
                                        </div>
                                    ))}
                                </div>
                            ) : filtered.length > 0 ? (
                                <AnimatePresence initial={false}>
                                    {filtered.map((node) => (
                                        <motion.div
                                            key={node.node_id}
                                            initial={{ opacity: 0 }}
                                            animate={{ opacity: 1 }}
                                            exit={{ opacity: 0 }}
                                            transition={{ duration: 0.16 }}
                                        >
                                            <NodeRowItem
                                                node={node}
                                                canWrite={canWrite}
                                                canIssueCert={canIssueCert}
                                                onAction={(target, action) => {
                                                    if (
                                                        action ===
                                                            Action.Approve &&
                                                        getEdgePushApproveBlocker(
                                                            target,
                                                        ) !== null
                                                    ) {
                                                        return;
                                                    }
                                                    setSelection({
                                                        node: target,
                                                        action,
                                                    });
                                                }}
                                                onIssueCert={setIssueTarget}
                                                onIssueToken={setTokenTarget}
                                            />
                                        </motion.div>
                                    ))}
                                </AnimatePresence>
                            ) : (
                                <div className="flex flex-col items-center justify-center gap-2 border-t px-6 py-14 text-center">
                                    <p className="text-sm text-muted-foreground">
                                        {hasActiveFilters
                                            ? "没有符合当前筛选条件的节点"
                                            : "当前尚未注册任何节点"}
                                    </p>
                                    {hasActiveFilters && (
                                        <Button
                                            type="button"
                                            variant="outline"
                                            size="sm"
                                            onClick={() => {
                                                setStatusFilter(ALL_STATUS);
                                                setQuery("");
                                            }}
                                        >
                                            清除筛选条件
                                        </Button>
                                    )}
                                </div>
                            )}
                        </CardContent>
                    </Card>

                    <aside className="grid min-w-0 gap-5">
                        <DiscoveryPreviewCard
                            nodes={nodes}
                            edge={edge}
                            onEdgeChange={setEdge}
                            groups={targetsQuery.data}
                            isLoading={targetsQuery.isLoading}
                            isError={targetsQuery.isError}
                        />
                        <LedgerInspectionCard
                            marks={watermarksQuery.data}
                            gaps={gapsQuery.data}
                            isLoading={
                                watermarksQuery.isLoading || gapsQuery.isLoading
                            }
                        />
                    </aside>
                </div>
            </main>

            {liveSelection && user && (
                <NodeMutationDialog
                    selection={liveSelection}
                    caIssuerEnabled={user.ca_issuer_enabled}
                    csrf={user.csrf_token}
                    onClose={() => setSelection(undefined)}
                />
            )}

            {liveIssueTarget && user && canIssueCert && (
                <NodeCertificateIssueDialog
                    node={liveIssueTarget}
                    csrf={user.csrf_token}
                    onClose={() => setIssueTarget(undefined)}
                />
            )}

            {liveTokenTarget && user && canWrite && (
                <NodeTokenIssueDialog
                    node={liveTokenTarget}
                    csrf={user.csrf_token}
                    onClose={() => setTokenTarget(undefined)}
                />
            )}
        </div>
    );
}
