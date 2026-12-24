import { AlertTriangle } from "lucide-react";
import { motion } from "motion/react";
import { Badge } from "@/components/ui/badge";
import { states, Status, type NodeRow } from "@/lib/api";
import { STATUS_LABELS, STATUS_STYLES } from "@/lib/format";
import { cn } from "@/lib/utils";

export const ALL_STATUS = "all" as const;
export type StatusFilter = Status | typeof ALL_STATUS;

export function StatusOverview({
    nodes,
    selected,
    onSelect,
}: {
    nodes: readonly NodeRow[];
    selected: StatusFilter;
    onSelect: (next: StatusFilter) => void;
}) {
    return (
        <div
            className="grid grid-cols-2 gap-3 md:grid-cols-4"
            role="group"
            aria-label="节点状态统计筛选"
        >
            {states.map((state) => {
                const active = selected === state;
                const count = nodes.filter((n) => n.state === state).length;
                const offlineCount =
                    state === Status.Active || state === Status.Draining
                        ? nodes.filter((n) => n.state === state && n.offline)
                              .length
                        : 0;
                const style = STATUS_STYLES[state];

                return (
                    <motion.button
                        key={state}
                        type="button"
                        aria-pressed={active}
                        whileHover={{ y: -1 }}
                        whileTap={{ scale: 0.99 }}
                        transition={{
                            type: "spring",
                            stiffness: 420,
                            damping: 30,
                        }}
                        onClick={() => onSelect(active ? ALL_STATUS : state)}
                        className={cn(
                            "relative flex flex-col gap-2 overflow-hidden rounded-xl border bg-card px-4 py-3.5 text-left shadow-xs transition-colors",
                            "hover:border-primary/40 focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none",
                            active && cn("ring-2 bg-accent/40", style.ring),
                        )}
                    >
                        {active && (
                            <motion.span
                                layoutId="status-overview-bar"
                                className="absolute inset-x-0 bottom-0 h-0.5 bg-primary"
                                transition={{
                                    type: "spring",
                                    stiffness: 450,
                                    damping: 34,
                                }}
                            />
                        )}
                        <div className="flex items-center justify-between gap-2">
                            <span className="inline-flex items-center gap-2 text-xs font-medium text-muted-foreground">
                                <span
                                    className={cn(
                                        "size-2 rounded-full",
                                        style.dot,
                                    )}
                                />
                                {STATUS_LABELS[state]}
                            </span>
                            {offlineCount > 0 && (
                                <Badge
                                    variant="outline"
                                    className="gap-1 border-transparent bg-[var(--status-offline-bg)] px-1.5 py-0 text-[11px] text-[var(--status-offline-fg)]"
                                >
                                    <AlertTriangle className="size-3" />
                                    {offlineCount} 离线
                                </Badge>
                            )}
                        </div>
                        <div className="flex items-baseline justify-between">
                            <span className="text-2xl font-semibold tracking-tight tabular-nums text-foreground">
                                {count}
                            </span>
                            {active && (
                                <span className="text-[11px] font-medium text-primary">
                                    已筛选
                                </span>
                            )}
                        </div>
                    </motion.button>
                );
            })}
        </div>
    );
}
