import { useQuery } from "@tanstack/react-query";
import {
    healthQueryOptions,
    isReadyV1Data,
    v1StatisticQueryOptions,
    v2StatisticQueryOptions,
} from "@/lib/api";

export function App() {
    const healthQuery = useQuery(healthQueryOptions());
    const v1Query = useQuery(v1StatisticQueryOptions());
    const v2Query = useQuery(v2StatisticQueryOptions({ site: "all" }));

    const v1Data = isReadyV1Data(v1Query.data) ? v1Query.data.data : undefined;

    return (
        <main className="mx-auto max-w-4xl space-y-4 px-6 py-10 font-sans text-slate-900">
            <header className="flex items-center justify-between border-b pb-4">
                <div>
                    <h1 className="text-xl font-semibold">一言 · 服务状态</h1>
                    <p className="text-xs text-slate-500">
                        Moe Next 公开只读状态接口预览（/healthz · /v1 · /v2）
                    </p>
                </div>
                <span className="rounded-full bg-slate-100 px-3 py-1 font-mono text-xs">
                    {healthQuery.data?.status ?? "checking"}
                </span>
            </header>

            <section className="grid gap-4 sm:grid-cols-2">
                <div className="rounded-lg border p-4">
                    <div className="text-xs text-slate-500">
                        实时集群（/v1）
                    </div>
                    <div className="mt-1 font-mono text-lg font-semibold">
                        {v1Data
                            ? `${v1Data.children?.length ?? 0} 在线 / ${v1Data.down_server.length} 异常`
                            : v1Query.isLoading
                              ? "加载中…"
                              : "暂未发布"}
                    </div>
                </div>
                <div className="rounded-lg border p-4">
                    <div className="text-xs text-slate-500">
                        永久确认总量（/v2）
                    </div>
                    <div className="mt-1 font-mono text-lg font-semibold">
                        {v2Query.data
                            ? `${v2Query.data.total} (gen ${v2Query.data.generation})`
                            : v2Query.isLoading
                              ? "加载中…"
                              : "尚未发布"}
                    </div>
                </div>
            </section>
        </main>
    );
}
