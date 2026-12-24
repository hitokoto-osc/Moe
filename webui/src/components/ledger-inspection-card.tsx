import { AlertTriangle, CheckCircle2, Database } from "lucide-react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import {
    Card,
    CardAction,
    CardContent,
    CardHeader,
    CardTitle,
} from "@/components/ui/card";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import type { LedgerGap, Watermark } from "@/lib/api";
import { formatAbsoluteTime } from "@/lib/format";

export function LedgerInspectionCard({
    marks,
    gaps,
    isLoading,
}: {
    marks: readonly Watermark[] | undefined;
    gaps: readonly LedgerGap[] | undefined;
    isLoading: boolean;
}) {
    const gapCount = gaps?.length ?? 0;

    return (
        <Card className="min-w-0 gap-4 py-5">
            <CardHeader className="px-5">
                <CardTitle className="flex items-center gap-2 text-base">
                    <Database className="size-4 text-primary" />
                    账本巡检
                </CardTitle>
                <CardAction className="flex items-center gap-1.5">
                    {gapCount > 0 && (
                        <Badge variant="destructive" className="tabular-nums">
                            {gapCount} 处缺口
                        </Badge>
                    )}
                    <Badge variant="secondary">只读</Badge>
                </CardAction>
            </CardHeader>

            <CardContent className="space-y-3.5 px-5">
                {isLoading && !marks ? (
                    <div className="space-y-2">
                        <Skeleton className="h-10 w-full" />
                        <Skeleton className="h-10 w-full" />
                    </div>
                ) : (
                    <>
                        <div className="space-y-2">
                            <div className="text-[11px] font-semibold tracking-wide text-muted-foreground uppercase">
                                结账水位
                            </div>
                            {marks && marks.length > 0 ? (
                                <div className="divide-y rounded-lg border bg-muted/20">
                                    {marks.map((m) => (
                                        <div
                                            key={m.scope}
                                            className="flex items-center justify-between gap-2 px-3 py-2 text-xs"
                                        >
                                            <div className="min-w-0">
                                                <div className="truncate font-mono font-medium text-foreground">
                                                    {m.scope}
                                                </div>
                                                <div className="text-[11px] tabular-nums text-muted-foreground">
                                                    {formatAbsoluteTime(
                                                        m.sealed_before,
                                                    )}
                                                </div>
                                                {m.migration_id && (
                                                    <div className="mt-0.5 truncate font-mono text-[10px] text-muted-foreground/80">
                                                        迁移 {m.migration_id}
                                                    </div>
                                                )}
                                            </div>
                                            <Badge
                                                variant="outline"
                                                className="shrink-0 font-mono tabular-nums"
                                            >
                                                第 {m.generation} 代
                                            </Badge>
                                        </div>
                                    ))}
                                </div>
                            ) : (
                                <div className="flex items-center gap-2 rounded-lg border border-dashed px-3 py-2.5 text-xs text-muted-foreground">
                                    <CheckCircle2 className="size-3.5 shrink-0 text-muted-foreground/80" />
                                    <span>暂无已发布的结账水位</span>
                                </div>
                            )}
                        </div>

                        {gaps && gaps.length > 0 && (
                            <>
                                <Separator />
                                <Alert variant="destructive">
                                    <AlertTriangle className="size-4" />
                                    <AlertTitle>
                                        检测到 {gaps.length} 条小时账本缺口
                                    </AlertTitle>
                                    <AlertDescription>
                                        <ul className="mt-1.5 space-y-1 font-mono text-xs">
                                            {gaps.map((g) => (
                                                <li
                                                    key={`${g.node_id}-${g.site}-${g.hour_utc}`}
                                                >
                                                    {g.node_id} / {g.site} ·{" "}
                                                    {formatAbsoluteTime(
                                                        g.hour_utc,
                                                    )}{" "}
                                                    <span className="opacity-80">
                                                        ({g.observed_s}s /{" "}
                                                        {g.expected_s}s)
                                                    </span>
                                                </li>
                                            ))}
                                        </ul>
                                    </AlertDescription>
                                </Alert>
                            </>
                        )}
                    </>
                )}
            </CardContent>
        </Card>
    );
}
