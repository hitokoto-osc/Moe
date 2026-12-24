import { useMemo } from "react";
import { useQuery } from "@tanstack/react-query";
import {
    AlertTriangle,
    CheckCircle2,
    Database,
    Info,
    Lock,
    TrendingUp,
} from "lucide-react";
import {
    Area,
    AreaChart,
    CartesianGrid,
    ReferenceDot,
    XAxis,
    YAxis,
} from "recharts";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import {
    ChartContainer,
    ChartTooltip,
    type ChartConfig,
} from "@/components/ui/chart";
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from "@/components/ui/tooltip";
import {
    computeV2Window,
    GRAINS,
    PublicApiError,
    SCOPES,
    v2StatisticQueryOptions,
    type Grain,
    type Point,
    type RangePreset,
    type Scope,
} from "@/lib/api";
import {
    formatAbsoluteTime,
    formatBigDecimal,
    formatBucketRange,
    formatBucketTick,
    formatCompact,
    formatInteger,
    GAP_REASON_LABELS,
    GRAIN_LABELS,
    parseDecimalToNumber,
    PRESET_LABELS,
    PRESETS_BY_GRAIN,
    SCOPE_LABELS,
} from "@/lib/format";

const trendChartConfig = {
    delta: {
        label: "确认请求增量",
        color: "var(--chart-1)",
    },
} satisfies ChartConfig;

interface ChartDatum {
    tick: string;
    rangeLabel: string;
    from: number;
    to: number;
    delta: number | null;
    rawDelta: string | null;
    observedS: number;
    expectedS: number;
    coveragePct: number;
    sealed: boolean;
    gapMarkerY: number | null;
}

function TrendTooltip({
    active,
    payload,
}: {
    active?: boolean;
    payload?: ReadonlyArray<{ payload?: ChartDatum }>;
}) {
    const datum = payload?.[0]?.payload;
    if (!active || !datum) return null;

    return (
        <div className="min-w-52 space-y-1.5 rounded-lg border bg-popover px-3 py-2.5 text-xs text-popover-foreground shadow-lg">
            <div className="font-mono font-medium text-foreground">
                {datum.rangeLabel}
            </div>
            <div className="flex items-center justify-between gap-4">
                <span className="text-muted-foreground">请求增量</span>
                {datum.rawDelta != null ? (
                    <span className="font-mono font-semibold tabular-nums text-foreground">
                        {formatBigDecimal(datum.rawDelta)}
                    </span>
                ) : (
                    <span className="font-medium text-[var(--status-outage-fg)]">
                        存在采样缺口（未计零）
                    </span>
                )}
            </div>
            <div className="flex items-center justify-between gap-4">
                <span className="text-muted-foreground">采样覆盖率</span>
                <span className="font-mono tabular-nums text-foreground">
                    {datum.coveragePct.toFixed(1)}% ({datum.observedS}s /{" "}
                    {datum.expectedS}s)
                </span>
            </div>
            <div className="flex items-center justify-between gap-4">
                <span className="text-muted-foreground">账本状态</span>
                <span className="text-foreground">
                    {datum.sealed ? "已结账（不可变）" : "开放窗口（可重算）"}
                </span>
            </div>
        </div>
    );
}

export function LedgerTrendSection({
    site,
    grain,
    preset,
    onSiteChange,
    onGrainChange,
    onPresetChange,
}: {
    site: Scope;
    grain: Grain;
    preset: RangePreset;
    onSiteChange: (next: Scope) => void;
    onGrainChange: (next: Grain) => void;
    onPresetChange: (next: RangePreset) => void;
}) {
    const windowBounds = useMemo(
        () => computeV2Window(grain, preset),
        [grain, preset],
    );

    const v2Query = useQuery(
        v2StatisticQueryOptions({
            site,
            from: windowBounds.from,
            to: windowBounds.to,
            grain,
        }),
    );

    const data = v2Query.data;
    const isCold503 =
        v2Query.error instanceof PublicApiError && v2Query.error.status === 503;
    const validPresets = PRESETS_BY_GRAIN[grain];

    const { chartData, overallCoveragePct, sealedPointCount } = useMemo(() => {
        const pts: readonly Point[] = data?.points ?? [];
        let obsSum = 0;
        let expSum = 0;
        let sealedCount = 0;

        for (const p of pts) {
            obsSum += p.observed_s;
            expSum += p.expected_s;
            if (p.sealed) sealedCount += 1;
        }

        const mapped: ChartDatum[] = pts.map((p) => {
            const num = parseDecimalToNumber(p.delta);
            const cov =
                p.expected_s > 0
                    ? Math.min(100, (p.observed_s / p.expected_s) * 100)
                    : 100;
            return {
                tick: formatBucketTick(p.from, grain),
                rangeLabel: formatBucketRange(p.from, p.to, grain),
                from: p.from,
                to: p.to,
                delta: num,
                rawDelta: p.delta ?? null,
                observedS: p.observed_s,
                expectedS: p.expected_s,
                coveragePct: cov,
                sealed: p.sealed,
                gapMarkerY: num === null ? 0 : null,
            };
        });

        const coverage =
            expSum > 0 ? Math.min(100, (obsSum / expSum) * 100) : 100;

        return {
            chartData: mapped,
            overallCoveragePct: coverage,
            sealedPointCount: sealedCount,
        };
    }, [data, grain]);

    return (
        <section className="space-y-5" aria-label="历史趋势与永久总量">
            <div className="flex flex-wrap items-center justify-between gap-2">
                <div>
                    <h2 className="flex items-center gap-2 text-base font-semibold tracking-tight text-foreground">
                        <TrendingUp className="size-4 text-primary" />
                        历史趋势与永久 Total
                    </h2>
                    <p className="text-xs text-muted-foreground">
                        基于独立备份确认的不可变账本（/v2/statistic），按
                        Asia/Taipei (UTC+8) 聚合，缺口区间永不伪造为零
                    </p>
                </div>
                <Badge variant="outline" className="font-mono text-[11px]">
                    GET /v2/statistic
                </Badge>
            </div>

            {isCold503 ? (
                <Card>
                    <CardContent className="flex flex-col items-center justify-center gap-2.5 py-12 text-center">
                        <Database className="size-8 text-muted-foreground/50" />
                        <p className="text-sm font-medium text-foreground">
                            已确认账本统计尚未发布
                        </p>
                        <p className="max-w-lg text-xs leading-relaxed text-muted-foreground">
                            /v2/statistic
                            仅在收到独立备份权威确认的账本代际后开放公开读取，避免冷启动或未核验数据污染永久总量。实时集群状态区仍持续展示当前
                            /v1 快照。
                        </p>
                    </CardContent>
                </Card>
            ) : (
                <Card className="gap-5 py-5">
                    <CardHeader className="flex flex-col gap-4 px-5 lg:flex-row lg:items-start lg:justify-between">
                        <div className="space-y-2">
                            <div className="flex flex-wrap items-center gap-2">
                                <CardTitle className="flex items-center gap-2 text-base">
                                    <Lock className="size-4 text-primary" />
                                    已确认永久总量
                                </CardTitle>
                                {data && (
                                    <>
                                        <Badge
                                            variant="secondary"
                                            className="font-mono tabular-nums"
                                        >
                                            第 {data.generation} 代
                                        </Badge>
                                        <Badge
                                            variant="outline"
                                            className={
                                                data.gaps.length === 0
                                                    ? "border-transparent bg-[var(--status-healthy-bg)] font-mono tabular-nums text-[var(--status-healthy-fg)]"
                                                    : "border-transparent bg-[var(--status-degraded-bg)] font-mono tabular-nums text-[var(--status-degraded-fg)]"
                                            }
                                        >
                                            覆盖率{" "}
                                            {overallCoveragePct.toFixed(1)}%
                                        </Badge>
                                        {data.gaps.length > 0 && (
                                            <Badge
                                                variant="destructive"
                                                className="font-mono tabular-nums"
                                            >
                                                {data.gaps.length} 处缺口
                                            </Badge>
                                        )}
                                    </>
                                )}
                            </div>

                            {v2Query.isLoading && !data ? (
                                <Skeleton className="h-10 w-64" />
                            ) : data ? (
                                <div className="flex flex-wrap items-baseline gap-x-5 gap-y-1">
                                    <span className="font-mono text-3xl font-bold tracking-tight tabular-nums text-foreground sm:text-4xl">
                                        {formatBigDecimal(data.total)}
                                    </span>
                                    <span className="text-xs text-muted-foreground tabular-nums">
                                        含未结账估算{" "}
                                        <strong className="font-mono font-medium text-foreground">
                                            {formatBigDecimal(
                                                data.estimated_total,
                                            )}
                                        </strong>
                                    </span>
                                </div>
                            ) : null}

                            {data && (
                                <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-muted-foreground">
                                    <Tooltip>
                                        <TooltipTrigger asChild>
                                            <span className="cursor-default font-mono tabular-nums underline decoration-border decoration-dotted underline-offset-4">
                                                结账水位{" "}
                                                {formatAbsoluteTime(
                                                    data.sealed_before,
                                                )}
                                            </span>
                                        </TooltipTrigger>
                                        <TooltipContent>
                                            水位之前的分桶已不可变封印，共{" "}
                                            {sealedPointCount} /{" "}
                                            {chartData.length} 个已封印分桶
                                        </TooltipContent>
                                    </Tooltip>
                                    <span className="font-mono tabular-nums">
                                        统计截至{" "}
                                        {formatAbsoluteTime(data.as_of)}
                                    </span>
                                </div>
                            )}
                        </div>

                        <div className="flex w-full flex-col gap-2.5 sm:flex-row sm:flex-wrap sm:items-center lg:w-auto lg:justify-end">
                            <Select
                                value={site}
                                onValueChange={(v) => onSiteChange(v as Scope)}
                            >
                                <SelectTrigger
                                    className="w-full sm:w-60"
                                    aria-label="选择统计站点"
                                >
                                    <SelectValue />
                                </SelectTrigger>
                                <SelectContent>
                                    {SCOPES.map((s) => (
                                        <SelectItem key={s} value={s}>
                                            {SCOPE_LABELS[s]}
                                        </SelectItem>
                                    ))}
                                </SelectContent>
                            </Select>

                            <Tabs
                                value={grain}
                                onValueChange={(v) => onGrainChange(v as Grain)}
                            >
                                <TabsList aria-label="选择聚合粒度">
                                    {GRAINS.map((g) => (
                                        <TabsTrigger key={g} value={g}>
                                            {GRAIN_LABELS[g]}
                                        </TabsTrigger>
                                    ))}
                                </TabsList>
                            </Tabs>
                        </div>
                    </CardHeader>

                    <CardContent className="space-y-4 px-5">
                        <div className="flex flex-wrap items-center justify-between gap-2">
                            <div className="flex flex-wrap items-center gap-1.5">
                                {validPresets.map((p) => (
                                    <Button
                                        key={p}
                                        type="button"
                                        size="xs"
                                        variant={
                                            preset === p ? "default" : "outline"
                                        }
                                        onClick={() => onPresetChange(p)}
                                    >
                                        {PRESET_LABELS[p]}
                                    </Button>
                                ))}
                            </div>
                            <span className="flex items-center gap-1 font-mono text-[11px] tabular-nums text-muted-foreground">
                                <Info className="size-3" />
                                {chartData.length} 个时间桶（上限 744 点 / 12
                                个月）
                            </span>
                        </div>

                        {v2Query.isError && !isCold503 ? (
                            <Alert variant="destructive">
                                <AlertTriangle className="size-4" />
                                <AlertTitle>读取历史趋势失败</AlertTitle>
                                <AlertDescription>
                                    {v2Query.error instanceof Error
                                        ? v2Query.error.message
                                        : "请稍后重试。"}
                                </AlertDescription>
                            </Alert>
                        ) : v2Query.isLoading && !data ? (
                            <Skeleton className="h-72 w-full rounded-xl" />
                        ) : chartData.length > 0 ? (
                            <ChartContainer
                                config={trendChartConfig}
                                className="h-72 w-full aspect-auto"
                            >
                                <AreaChart
                                    data={chartData}
                                    margin={{
                                        top: 10,
                                        right: 12,
                                        left: -8,
                                        bottom: 0,
                                    }}
                                >
                                    <defs>
                                        <linearGradient
                                            id="v2DeltaFill"
                                            x1="0"
                                            y1="0"
                                            x2="0"
                                            y2="1"
                                        >
                                            <stop
                                                offset="5%"
                                                stopColor="var(--color-delta)"
                                                stopOpacity={0.32}
                                            />
                                            <stop
                                                offset="95%"
                                                stopColor="var(--color-delta)"
                                                stopOpacity={0.02}
                                            />
                                        </linearGradient>
                                    </defs>
                                    <CartesianGrid
                                        vertical={false}
                                        strokeDasharray="3 3"
                                    />
                                    <XAxis
                                        dataKey="tick"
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
                                    <ChartTooltip content={<TrendTooltip />} />
                                    <Area
                                        type="monotone"
                                        dataKey="delta"
                                        stroke="var(--color-delta)"
                                        strokeWidth={2}
                                        fill="url(#v2DeltaFill)"
                                        connectNulls={false}
                                        isAnimationActive={false}
                                        dot={chartData.length <= 48}
                                        activeDot={{ r: 4 }}
                                    />
                                    {chartData
                                        .filter((d) => d.delta === null)
                                        .map((d) => (
                                            <ReferenceDot
                                                key={d.from}
                                                x={d.tick}
                                                y={0}
                                                r={4}
                                                fill="var(--destructive)"
                                                stroke="var(--background)"
                                                strokeWidth={1.5}
                                            />
                                        ))}
                                </AreaChart>
                            </ChartContainer>
                        ) : (
                            <div className="flex h-48 items-center justify-center rounded-xl border border-dashed text-xs text-muted-foreground">
                                所选窗口内暂无可展示的趋势分桶。
                            </div>
                        )}

                        {data && (
                            <>
                                <Separator />
                                {data.gaps.length > 0 ? (
                                    <Alert variant="destructive">
                                        <AlertTriangle className="size-4" />
                                        <AlertTitle>
                                            当前窗口检测到 {data.gaps.length}{" "}
                                            段账本覆盖缺口
                                        </AlertTitle>
                                        <AlertDescription>
                                            <p className="text-xs">
                                                以下区间因证据缺失或节点采样覆盖不足未计入增量曲线（图中以红点标出断点）：
                                            </p>
                                            <ul className="mt-2 grid gap-1.5 sm:grid-cols-2">
                                                {data.gaps
                                                    .slice(0, 8)
                                                    .map((g) => (
                                                        <li
                                                            key={`${g.from}-${g.to}-${g.reason}`}
                                                            className="flex items-center justify-between gap-2 rounded-md bg-destructive/10 px-2.5 py-1 font-mono text-xs"
                                                        >
                                                            <span className="truncate">
                                                                {formatBucketRange(
                                                                    g.from,
                                                                    g.to,
                                                                    grain,
                                                                )}
                                                            </span>
                                                            <Badge
                                                                variant="outline"
                                                                className="shrink-0 border-destructive/30 text-[10px]"
                                                            >
                                                                {
                                                                    GAP_REASON_LABELS[
                                                                        g.reason
                                                                    ]
                                                                }
                                                            </Badge>
                                                        </li>
                                                    ))}
                                            </ul>
                                            {data.gaps.length > 8 && (
                                                <p className="mt-1.5 text-[11px] opacity-80">
                                                    其余{" "}
                                                    {formatInteger(
                                                        data.gaps.length - 8,
                                                    )}{" "}
                                                    段缺口已省略。
                                                </p>
                                            )}
                                        </AlertDescription>
                                    </Alert>
                                ) : (
                                    <div className="flex items-center gap-2 text-xs text-muted-foreground">
                                        <CheckCircle2 className="size-3.5 text-[var(--status-healthy-fg)]" />
                                        <span>
                                            当前查询窗口内所有分桶均通过全节点覆盖率校验，无账本缺口。
                                        </span>
                                    </div>
                                )}
                            </>
                        )}
                    </CardContent>
                </Card>
            )}
        </section>
    );
}
