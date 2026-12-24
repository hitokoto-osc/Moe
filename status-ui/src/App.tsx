import { useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Radio, RefreshCw } from "lucide-react";
import { ClusterHealthBanner } from "@/components/cluster-health-banner";
import { LedgerTrendSection } from "@/components/ledger-trend-section";
import { LiveMetricsSection } from "@/components/live-metrics-section";
import { ThemeToggle } from "@/components/theme-toggle";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";
import {
    healthQueryOptions,
    isReadyV1Data,
    v1StatisticQueryOptions,
    type Grain,
    type RangePreset,
    type Scope,
} from "@/lib/api";
import { formatClockTime, PRESETS_BY_GRAIN } from "@/lib/format";
import { cn } from "@/lib/utils";

export function App() {
    const queryClient = useQueryClient();
    const ledgerRef = useRef<HTMLDivElement>(null);

    const [site, setSite] = useState<Scope>("all");
    const [grain, setGrain] = useState<Grain>("hour");
    const [preset, setPreset] = useState<RangePreset>("24h");

    const healthQuery = useQuery(healthQueryOptions());
    const v1Query = useQuery(v1StatisticQueryOptions());

    const v1Data = isReadyV1Data(v1Query.data) ? v1Query.data.data : undefined;
    const isRefreshing = v1Query.isFetching || healthQuery.isFetching;
    const lastSynced = formatClockTime(
        Math.max(v1Query.dataUpdatedAt, healthQuery.dataUpdatedAt),
    );

    function handleGrainChange(next: Grain) {
        setGrain(next);
        const allowed = PRESETS_BY_GRAIN[next];
        if (!allowed.includes(preset)) {
            setPreset(allowed[0]);
        }
    }

    function handleSelectScopeFromHost(target: Scope) {
        setSite(target);
        ledgerRef.current?.scrollIntoView({
            behavior: "smooth",
            block: "start",
        });
    }

    function handleRefreshAll() {
        void queryClient.invalidateQueries();
    }

    return (
        <div className="min-h-dvh bg-background text-foreground">
            <header className="sticky top-0 z-30 border-b bg-card/90 backdrop-blur-md">
                <div className="mx-auto flex h-16 w-[94%] max-w-[1240px] items-center gap-3">
                    <div className="flex items-center gap-2.5">
                        <span className="grid size-9 place-items-center rounded-xl bg-primary text-primary-foreground shadow-xs">
                            <Radio className="size-5" />
                        </span>
                        <span className="text-base font-bold tracking-tight">
                            Hitokoto Status
                        </span>
                        <span className="hidden border-l pl-3 text-sm text-muted-foreground sm:inline">
                            一言公开服务状态
                        </span>
                    </div>

                    <div className="ml-auto flex items-center gap-2">
                        <span className="hidden font-mono text-xs tabular-nums text-muted-foreground md:inline">
                            上次同步 {lastSynced}
                        </span>
                        <Button
                            type="button"
                            variant="outline"
                            size="sm"
                            onClick={handleRefreshAll}
                            disabled={isRefreshing}
                        >
                            <RefreshCw
                                className={cn(
                                    "size-3.5",
                                    isRefreshing && "animate-spin",
                                )}
                            />
                            刷新
                        </Button>
                        <ThemeToggle />
                    </div>
                </div>
            </header>

            <main className="mx-auto w-[94%] max-w-[1240px] space-y-8 py-7">
                <ClusterHealthBanner
                    v1Data={v1Data}
                    isLoading={v1Query.isLoading}
                    healthOk={healthQuery.data?.status === "ok"}
                />

                <LiveMetricsSection
                    v1Data={v1Data}
                    isLoading={v1Query.isLoading}
                    onSelectScope={handleSelectScopeFromHost}
                />

                <Separator />

                <div ref={ledgerRef} className="scroll-mt-20">
                    <LedgerTrendSection
                        site={site}
                        grain={grain}
                        preset={preset}
                        onSiteChange={setSite}
                        onGrainChange={handleGrainChange}
                        onPresetChange={setPreset}
                    />
                </div>
            </main>

            <footer className="border-t bg-card/50">
                <div className="mx-auto flex w-[94%] max-w-[1240px] flex-col items-center justify-between gap-2 py-5 text-xs text-muted-foreground sm:flex-row">
                    <span>
                        Moe Next 公开只读状态页 · 数据源 /healthz、/v1/statistic
                        与 /v2/statistic
                    </span>
                    <span className="font-mono">
                        统计时区 Asia/Taipei (UTC+8)
                    </span>
                </div>
            </footer>
        </div>
    );
}
