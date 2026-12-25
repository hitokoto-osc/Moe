import {
    Activity,
    AlertTriangle,
    BookOpen,
    Cpu,
    Globe,
    Radio,
    Server,
    Zap,
} from "lucide-react";
import { motion } from "motion/react";
import { Bar, BarChart, CartesianGrid, XAxis, YAxis } from "recharts";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import {
    Card,
    CardAction,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle,
} from "@/components/ui/card";
import {
    ChartContainer,
    ChartTooltip,
    ChartTooltipContent,
    type ChartConfig,
} from "@/components/ui/chart";
import { Progress } from "@/components/ui/progress";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from "@/components/ui/tooltip";
import { SCOPES, type Scope, type Statistic } from "@/lib/api";
import {
    formatAbsoluteTime,
    formatCompact,
    formatInteger,
    formatMemoryMb,
    formatRelativeTime,
    formatShanghaiClockShort,
    formatShanghaiWindow,
    HITOKOTO_CATEGORY_LABELS,
} from "@/lib/format";

const liveChartConfig = {
    requests: {
        label: "小时请求",
        color: "var(--chart-1)",
    },
} satisfies ChartConfig;

const fiveMinConfig = {
    requests: {
        label: "分钟请求",
        color: "var(--chart-1)",
    },
} satisfies ChartConfig;

function isKnownScope(key: string): key is Scope {
    return (SCOPES as readonly string[]).includes(key);
}

export function LiveMetricsSection({
    v1Data,
    isLoading,
    onSelectScope,
}: {
    v1Data: Statistic | undefined;
    isLoading: boolean;
    onSelectScope: (scope: Scope) => void;
}) {
    if (isLoading && !v1Data) {
        return (
            <section className="space-y-4">
                <div className="grid grid-cols-2 gap-3.5 lg:grid-cols-4">
                    {[1, 2, 3, 4].map((i) => (
                        <Skeleton key={i} className="h-28 rounded-xl" />
                    ))}
                </div>
                <div className="grid gap-5 lg:grid-cols-12">
                    <Skeleton className="h-72 rounded-xl lg:col-span-7" />
                    <Skeleton className="h-72 rounded-xl lg:col-span-5" />
                </div>
            </section>
        );
    }

    if (!v1Data) {
        return (
            <Card>
                <CardContent className="flex flex-col items-center justify-center gap-2 py-12 text-center">
                    <Radio className="size-8 text-muted-foreground/50" />
                    <p className="text-sm font-medium text-foreground">
                        暂无实时数据
                    </p>
                    <p className="max-w-md text-xs text-muted-foreground">
                        节点完成上报后，将在此展示实时请求与在线状态。
                    </p>
                </CardContent>
            </Card>
        );
    }

    const children = v1Data.children ?? [];
    const childStatuses = v1Data.status.child_status ?? [];
    const downServers = v1Data.down_server;
    const allReq = v1Data.requests.all;
    const hostsEntries = v1Data.requests.hosts
        ? Object.entries(v1Data.requests.hosts).sort(
              (a, b) => b[1].past_day - a[1].past_day,
          )
        : [];
    const maxHostDay = Math.max(
        1,
        ...hostsEntries.map(([, series]) => series.past_day),
    );
    const categories = v1Data.status.hitokoto.category ?? [];

    // hitokoto-api returns rolling buckets newest-first (index 0 = most recent window).
    // Build chronological (oldest -> newest) series without mutating cached query arrays.
    const anchorMs = v1Data.last_updated;
    const hasAnchor = Number.isFinite(anchorMs) && anchorMs > 0;

    const fiveMinLen = allReq.five_minutes_map.length;
    const fiveMinData = Array.from({ length: fiveMinLen }, (_, pos) => {
        const age = fiveMinLen - 1 - pos;
        const startMs = anchorMs - (age + 1) * 60_000;
        const endMs = anchorMs - age * 60_000;
        return {
            slot: hasAnchor
                ? formatShanghaiWindow(startMs, endMs)
                : age === 0
                  ? "近 1 分钟"
                  : `${age + 1}–${age} 分钟前`,
            requests: allReq.five_minutes_map[age],
        };
    });

    const dayMapLen = allReq.day_map.length;
    const dayMapData = Array.from({ length: dayMapLen }, (_, pos) => {
        const age = dayMapLen - 1 - pos;
        const startMs = anchorMs - (age + 1) * 3_600_000;
        const endMs = anchorMs - age * 3_600_000;
        return {
            hour: hasAnchor
                ? formatShanghaiClockShort(endMs)
                : age === 0
                  ? "近1h"
                  : `-${age + 1}h`,
            rangeLabel: hasAnchor
                ? formatShanghaiWindow(startMs, endMs)
                : age === 0
                  ? "近 1 小时"
                  : `${age + 1}–${age} 小时前`,
            requests: allReq.day_map[age],
        };
    });

    return (
        <section className="space-y-5" aria-label="实时状态">
            <div className="flex flex-wrap items-baseline justify-between gap-2">
                <h2 className="flex items-center gap-2 text-base font-semibold tracking-tight text-foreground">
                    <Activity className="size-4 text-primary" />
                    实时状态
                </h2>
                <span className="text-xs text-muted-foreground">
                    每 6 秒同步
                </span>
            </div>

            <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2 lg:grid-cols-4">
                <motion.div
                    initial={{ opacity: 0, y: 6 }}
                    animate={{ opacity: 1, y: 0 }}
                    transition={{ duration: 0.22 }}
                >
                    <Card className="h-full gap-2 py-4">
                        <CardHeader className="px-4 pb-0">
                            <CardDescription className="flex items-center gap-1.5 text-xs">
                                <Zap className="size-3.5 text-primary" />近 1
                                分钟
                            </CardDescription>
                            <CardAction className="text-[11px] text-muted-foreground">
                                近 5 分钟
                            </CardAction>
                        </CardHeader>
                        <CardContent className="flex items-end justify-between gap-2 px-4">
                            <div className="text-2xl font-bold tracking-tight tabular-nums">
                                {formatInteger(allReq.past_minute)}
                            </div>
                            <ChartContainer
                                config={fiveMinConfig}
                                className="h-10 w-24 aspect-auto"
                            >
                                <BarChart data={fiveMinData}>
                                    <Bar
                                        dataKey="requests"
                                        fill="var(--color-requests)"
                                        radius={[2, 2, 0, 0]}
                                        isAnimationActive={false}
                                    />
                                </BarChart>
                            </ChartContainer>
                        </CardContent>
                    </Card>
                </motion.div>

                <motion.div
                    initial={{ opacity: 0, y: 6 }}
                    animate={{ opacity: 1, y: 0 }}
                    transition={{ duration: 0.22, delay: 0.04 }}
                >
                    <Card className="h-full gap-2 py-4">
                        <CardHeader className="px-4 pb-0">
                            <CardDescription className="text-xs">
                                近 1 小时
                            </CardDescription>
                        </CardHeader>
                        <CardContent className="px-4">
                            <div className="text-2xl font-bold tracking-tight tabular-nums">
                                {formatInteger(allReq.past_hour)}
                            </div>
                            <p className="mt-1 text-xs text-muted-foreground tabular-nums">
                                约 {formatCompact(allReq.past_hour)} 次
                            </p>
                        </CardContent>
                    </Card>
                </motion.div>

                <motion.div
                    initial={{ opacity: 0, y: 6 }}
                    animate={{ opacity: 1, y: 0 }}
                    transition={{ duration: 0.22, delay: 0.08 }}
                >
                    <Card className="h-full gap-2 py-4">
                        <CardHeader className="px-4 pb-0">
                            <CardDescription className="text-xs">
                                近 24 小时
                            </CardDescription>
                        </CardHeader>
                        <CardContent className="px-4">
                            <div className="text-2xl font-bold tracking-tight tabular-nums">
                                {formatInteger(allReq.past_day)}
                            </div>
                            <p className="mt-1 text-xs text-muted-foreground tabular-nums">
                                在线节点累计 {formatCompact(allReq.total)}
                            </p>
                        </CardContent>
                    </Card>
                </motion.div>

                <motion.div
                    initial={{ opacity: 0, y: 6 }}
                    animate={{ opacity: 1, y: 0 }}
                    transition={{ duration: 0.22, delay: 0.12 }}
                >
                    <Card className="h-full gap-2 py-4">
                        <CardHeader className="px-4 pb-0">
                            <CardDescription className="flex items-center gap-1.5 text-xs">
                                <Cpu className="size-3.5 text-primary" />
                                负载与内存
                            </CardDescription>
                        </CardHeader>
                        <CardContent className="px-4">
                            <div className="font-mono text-lg font-bold tracking-tight tabular-nums">
                                {v1Data.status.load
                                    .slice(0, 3)
                                    .map((v) => v.toFixed(2))
                                    .join(" / ")}
                            </div>
                            <p className="mt-1 text-xs text-muted-foreground tabular-nums">
                                内存占用 {formatMemoryMb(v1Data.status.memory)}
                            </p>
                        </CardContent>
                    </Card>
                </motion.div>
            </div>

            <div className="grid gap-5 lg:grid-cols-12">
                <Card className="min-w-0 gap-4 py-5 lg:col-span-7">
                    <CardHeader className="px-5">
                        <CardTitle className="flex items-center gap-2 text-base">
                            <Server className="size-4 text-primary" />
                            在线节点
                        </CardTitle>
                        <CardAction className="flex items-center gap-1.5">
                            <Badge
                                variant="outline"
                                className="border-transparent bg-[var(--status-healthy-bg)] font-mono tabular-nums text-[var(--status-healthy-fg)]"
                            >
                                {children.length} 在线
                            </Badge>
                            {downServers.length > 0 && (
                                <Badge
                                    variant="outline"
                                    className="border-transparent bg-[var(--status-outage-bg)] font-mono tabular-nums text-[var(--status-outage-fg)]"
                                >
                                    {downServers.length} 异常
                                </Badge>
                            )}
                        </CardAction>
                    </CardHeader>
                    <CardContent className="space-y-3 px-5">
                        {downServers.length > 0 && (
                            <Alert variant="destructive">
                                <AlertTriangle className="size-4" />
                                <AlertTitle>
                                    {downServers.length} 个节点暂不可达
                                </AlertTitle>
                                <AlertDescription>
                                    <ul className="mt-1.5 space-y-1.5 text-xs">
                                        {downServers.map((d) => (
                                            <li
                                                key={`${d.id}-${d.start_timestamp}`}
                                                className="flex flex-wrap items-center justify-between gap-2 rounded-md bg-destructive/10 px-2.5 py-1.5"
                                            >
                                                <span className="font-medium text-foreground">
                                                    {d.id}
                                                </span>
                                                <Tooltip>
                                                    <TooltipTrigger asChild>
                                                        <span className="cursor-default font-mono tabular-nums">
                                                            异常始于{" "}
                                                            {formatRelativeTime(
                                                                d.start_timestamp,
                                                                "ms",
                                                            )}
                                                        </span>
                                                    </TooltipTrigger>
                                                    <TooltipContent>
                                                        {formatAbsoluteTime(
                                                            d.start_timestamp,
                                                            "ms",
                                                        )}{" "}
                                                        (UTC+8)
                                                    </TooltipContent>
                                                </Tooltip>
                                            </li>
                                        ))}
                                    </ul>
                                </AlertDescription>
                            </Alert>
                        )}

                        {children.length > 0 ? (
                            <div className="divide-y rounded-xl border bg-muted/15">
                                {children.map((serverId, index) => {
                                    const detail = childStatuses[index];
                                    const memTotal = detail?.memory.total ?? 0;
                                    const memUsed = detail?.memory.usage ?? 0;
                                    const memPct =
                                        memTotal > 0
                                            ? Math.min(
                                                  100,
                                                  Math.round(
                                                      (memUsed / memTotal) *
                                                          100,
                                                  ),
                                              )
                                            : 0;
                                    return (
                                        <div
                                            key={serverId}
                                            className="flex flex-col gap-2.5 px-4 py-3 sm:flex-row sm:items-center sm:justify-between"
                                        >
                                            <div className="flex items-center gap-2.5 min-w-0">
                                                <span className="size-2 shrink-0 rounded-full bg-[var(--status-healthy-fg)]" />
                                                <div className="min-w-0">
                                                    <div className="truncate font-mono text-sm font-semibold text-foreground">
                                                        {serverId}
                                                    </div>
                                                    {detail && (
                                                        <div className="text-xs text-muted-foreground tabular-nums">
                                                            负载{" "}
                                                            {detail.load
                                                                .slice(0, 3)
                                                                .map((l) =>
                                                                    l.toFixed(
                                                                        2,
                                                                    ),
                                                                )
                                                                .join(" / ")}
                                                            {" · "}句库{" "}
                                                            {formatInteger(
                                                                detail.hitokoto
                                                                    .total,
                                                            )}{" "}
                                                            条
                                                        </div>
                                                    )}
                                                </div>
                                            </div>

                                            {detail && (
                                                <div className="w-full space-y-1 sm:w-44">
                                                    <div className="flex items-center justify-between text-[11px] text-muted-foreground tabular-nums">
                                                        <span>内存使用</span>
                                                        <span className="font-mono text-foreground">
                                                            {formatMemoryMb(
                                                                memUsed,
                                                            )}{" "}
                                                            /{" "}
                                                            {formatMemoryMb(
                                                                memTotal,
                                                            )}
                                                        </span>
                                                    </div>
                                                    <Progress
                                                        value={memPct}
                                                        className="h-1.5"
                                                    />
                                                </div>
                                            )}
                                        </div>
                                    );
                                })}
                            </div>
                        ) : (
                            <div className="rounded-xl border border-dashed px-4 py-8 text-center text-xs text-muted-foreground">
                                暂无在线节点
                            </div>
                        )}

                        <Separator />

                        <div className="space-y-2">
                            <div className="flex items-center justify-between text-xs text-muted-foreground">
                                <span>24 小时请求分布</span>
                                <span className="font-mono tabular-nums">
                                    峰值{" "}
                                    {formatInteger(
                                        Math.max(0, ...allReq.day_map),
                                    )}
                                </span>
                            </div>
                            <ChartContainer
                                config={liveChartConfig}
                                className="h-36 w-full aspect-auto"
                            >
                                <BarChart
                                    data={dayMapData}
                                    margin={{
                                        top: 4,
                                        right: 4,
                                        left: -16,
                                        bottom: 0,
                                    }}
                                >
                                    <CartesianGrid
                                        vertical={false}
                                        strokeDasharray="3 3"
                                    />
                                    <XAxis
                                        dataKey="hour"
                                        tickLine={false}
                                        axisLine={false}
                                        minTickGap={28}
                                        tick={{ fontSize: 11 }}
                                    />
                                    <YAxis
                                        tickLine={false}
                                        axisLine={false}
                                        tickFormatter={(v: number) =>
                                            formatCompact(v)
                                        }
                                        tick={{ fontSize: 11 }}
                                    />
                                    <ChartTooltip
                                        content={
                                            <ChartTooltipContent
                                                indicator="dot"
                                                labelFormatter={(_, items) => {
                                                    const payload = items?.[0]
                                                        ?.payload as
                                                        | {
                                                              rangeLabel?: string;
                                                          }
                                                        | undefined;
                                                    return (
                                                        payload?.rangeLabel ??
                                                        ""
                                                    );
                                                }}
                                            />
                                        }
                                    />
                                    <Bar
                                        dataKey="requests"
                                        fill="var(--color-requests)"
                                        radius={[3, 3, 0, 0]}
                                        isAnimationActive={false}
                                    />
                                </BarChart>
                            </ChartContainer>
                        </div>
                    </CardContent>
                </Card>

                <div className="grid min-w-0 gap-5 lg:col-span-5">
                    <Card className="min-w-0 gap-4 py-5">
                        <CardHeader className="px-5">
                            <CardTitle className="flex items-center gap-2 text-base">
                                <Globe className="size-4 text-primary" />
                                站点分布
                            </CardTitle>
                            <CardAction>
                                <Badge
                                    variant="secondary"
                                    className="font-mono text-[11px]"
                                >
                                    近 24 小时
                                </Badge>
                            </CardAction>
                        </CardHeader>
                        <CardContent className="space-y-2.5 px-5">
                            {hostsEntries.length > 0 ? (
                                hostsEntries.map(([host, series]) => {
                                    const pct = Math.max(
                                        3,
                                        Math.round(
                                            (series.past_day / maxHostDay) *
                                                100,
                                        ),
                                    );
                                    const clickable = isKnownScope(host);
                                    return (
                                        <button
                                            key={host}
                                            type="button"
                                            disabled={!clickable}
                                            onClick={() => {
                                                if (clickable) {
                                                    onSelectScope(host);
                                                }
                                            }}
                                            className="group w-full rounded-lg border border-transparent px-2.5 py-2 text-left transition-colors hover:border-border hover:bg-muted/40 disabled:cursor-default"
                                        >
                                            <div className="flex items-center justify-between gap-2 text-xs">
                                                <span className="truncate font-mono font-medium text-foreground group-hover:text-primary">
                                                    {host}
                                                </span>
                                                <span className="shrink-0 font-mono tabular-nums text-muted-foreground">
                                                    {formatCompact(
                                                        series.past_day,
                                                    )}{" "}
                                                    / 24h
                                                </span>
                                            </div>
                                            <div className="mt-1.5 flex items-center gap-2">
                                                <Progress
                                                    value={pct}
                                                    className="h-1.5 flex-1"
                                                />
                                                <span className="w-16 shrink-0 text-right font-mono text-[11px] tabular-nums text-muted-foreground">
                                                    {formatInteger(
                                                        series.past_minute,
                                                    )}
                                                    /m
                                                </span>
                                            </div>
                                        </button>
                                    );
                                })
                            ) : (
                                <div className="rounded-lg border border-dashed px-4 py-6 text-center text-xs text-muted-foreground">
                                    暂无站点数据
                                </div>
                            )}
                        </CardContent>
                    </Card>

                    <Card className="min-w-0 gap-3.5 py-5">
                        <CardHeader className="px-5">
                            <CardTitle className="flex items-center gap-2 text-base">
                                <BookOpen className="size-4 text-primary" />
                                句库
                            </CardTitle>
                            <CardAction>
                                <Badge
                                    variant="outline"
                                    className="font-mono tabular-nums"
                                >
                                    {formatInteger(
                                        v1Data.status.hitokoto.total,
                                    )}{" "}
                                    条
                                </Badge>
                            </CardAction>
                        </CardHeader>
                        <CardContent className="space-y-3 px-5">
                            <div className="flex items-center justify-between text-xs text-muted-foreground">
                                <span>最近句库同步</span>
                                <span className="font-mono tabular-nums text-foreground">
                                    {v1Data.status.hitokoto.last_updated
                                        ? formatAbsoluteTime(
                                              v1Data.status.hitokoto
                                                  .last_updated,
                                              "ms",
                                          )
                                        : "暂无记录"}
                                </span>
                            </div>

                            {categories.length > 0 ? (
                                <div className="flex flex-wrap gap-1.5">
                                    {categories.map((cat) => (
                                        <Badge
                                            key={cat}
                                            variant="secondary"
                                            className="gap-1 font-normal"
                                        >
                                            <span className="font-mono text-[11px] font-semibold text-primary">
                                                {cat}
                                            </span>
                                            <span>
                                                {HITOKOTO_CATEGORY_LABELS[
                                                    cat
                                                ] ?? cat}
                                            </span>
                                        </Badge>
                                    ))}
                                </div>
                            ) : (
                                <p className="text-xs text-muted-foreground">
                                    暂无分类
                                </p>
                            )}
                        </CardContent>
                    </Card>
                </div>
            </div>
        </section>
    );
}
