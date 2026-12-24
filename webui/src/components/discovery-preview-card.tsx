import type { ReactNode } from "react";
import { Braces } from "lucide-react";
import { CopyButton } from "@/components/copy-button";
import { Badge } from "@/components/ui/badge";
import {
    Card,
    CardAction,
    CardContent,
    CardHeader,
    CardTitle,
} from "@/components/ui/card";
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { Mode, type DiscoveryGroup, type NodeRow } from "@/lib/api";

const CENTRAL_VALUE = "__central__";
const JSON_TOKEN_RE =
    /("(?:\\.|[^"\\])*"(?=\s*:))|("(?:\\.|[^"\\])*")|(\b(?:true|false|null)\b)|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)/g;

function highlightJson(source: string): ReactNode[] {
    const parts: ReactNode[] = [];
    let lastIndex = 0;
    let match: RegExpExecArray | null;
    JSON_TOKEN_RE.lastIndex = 0;

    while ((match = JSON_TOKEN_RE.exec(source)) !== null) {
        if (match.index > lastIndex) {
            parts.push(source.slice(lastIndex, match.index));
        }
        const [token, keyTok, strTok, boolNullTok, numTok] = match;
        const cls = keyTok
            ? "text-sky-300"
            : strTok
              ? "text-emerald-300"
              : boolNullTok
                ? "text-violet-300"
                : numTok
                  ? "text-amber-300"
                  : "";
        parts.push(
            <span key={match.index} className={cls}>
                {token}
            </span>,
        );
        lastIndex = match.index + token.length;
    }

    if (lastIndex < source.length) {
        parts.push(source.slice(lastIndex));
    }
    return parts;
}

export function DiscoveryPreviewCard({
    nodes,
    edge,
    onEdgeChange,
    groups,
    isLoading,
    isError,
}: {
    nodes: readonly NodeRow[];
    edge: string;
    onEdgeChange: (edgeId: string) => void;
    groups: readonly DiscoveryGroup[] | undefined;
    isLoading: boolean;
    isError: boolean;
}) {
    const edgeNodes = nodes.filter((n) => n.mode === Mode.EdgePush);
    const formatted = groups ? JSON.stringify(groups, null, 2) : "";
    const endpointHint = edge
        ? `GET /admin/api/v1/targets?node_id=${edge}`
        : "GET /internal/sd/targets";

    return (
        <Card className="min-w-0 gap-4 py-5">
            <CardHeader className="px-5">
                <CardTitle className="flex items-center gap-2 text-base">
                    <Braces className="size-4 text-primary" />
                    服务发现预览
                </CardTitle>
                <CardAction className="flex items-center gap-1.5">
                    {groups && (
                        <Badge
                            variant="outline"
                            className="font-mono tabular-nums"
                        >
                            {groups.length} 组
                        </Badge>
                    )}
                    <Badge variant="secondary">HTTP SD</Badge>
                </CardAction>
            </CardHeader>

            <CardContent className="space-y-3 px-5">
                <Select
                    value={edge || CENTRAL_VALUE}
                    onValueChange={(val) =>
                        onEdgeChange(val === CENTRAL_VALUE ? "" : val)
                    }
                >
                    <SelectTrigger className="w-full" aria-label="采集端视角">
                        <SelectValue placeholder="选择采集端视角" />
                    </SelectTrigger>
                    <SelectContent>
                        <SelectItem value={CENTRAL_VALUE}>
                            中心采集器（Central Scrape）
                        </SelectItem>
                        {edgeNodes.map((n) => (
                            <SelectItem key={n.node_id} value={n.node_id}>
                                边缘端 · {n.node_id}（{n.region}）
                            </SelectItem>
                        ))}
                    </SelectContent>
                </Select>

                <div className="relative overflow-hidden rounded-lg border border-slate-800 bg-slate-950 text-slate-200">
                    <div className="flex items-center justify-between border-b border-slate-800/80 px-3 py-1.5 text-[11px] text-slate-400">
                        <span className="truncate font-mono">
                            {endpointHint}
                        </span>
                        {formatted && (
                            <CopyButton
                                value={formatted}
                                label="服务发现 JSON"
                                className="text-slate-400 hover:bg-slate-800 hover:text-slate-100"
                            />
                        )}
                    </div>
                    {isLoading && !groups ? (
                        <div className="space-y-2 p-4">
                            <Skeleton className="h-3.5 w-3/4 bg-slate-800" />
                            <Skeleton className="h-3.5 w-1/2 bg-slate-800" />
                            <Skeleton className="h-3.5 w-2/3 bg-slate-800" />
                        </div>
                    ) : isError ? (
                        <div className="p-4 text-xs text-rose-300">
                            读取服务发现目标失败，请检查控制面连接状态。
                        </div>
                    ) : (
                        <pre className="max-h-80 overflow-auto p-3.5 font-mono text-xs leading-relaxed">
                            <code>{highlightJson(formatted || "[]")}</code>
                        </pre>
                    )}
                </div>
            </CardContent>
        </Card>
    );
}
