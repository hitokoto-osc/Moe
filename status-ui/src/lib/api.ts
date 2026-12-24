import { z } from "zod";
import type {
    Aggregate,
    All,
    Down,
    EnvelopeV1StatisticData,
    Failure,
    GapReason,
    Grain,
    Health,
    Hitokoto,
    LedgerGap,
    Memory,
    Point,
    Scope,
    Series,
    ServerStatus,
    Site,
    Statistic,
    Status,
    V2StatisticResponse,
} from "@/generated/public";
import {
    getHealthzOptions,
    getV1StatisticOptions,
    getV2StatisticOptions,
} from "@/generated/public/@tanstack/react-query.gen";
import { client } from "@/generated/public/client.gen";
import { zFailure } from "@/generated/public/zod.gen";

export type {
    Aggregate,
    All,
    Down,
    EnvelopeV1StatisticData,
    Failure,
    GapReason,
    Grain,
    Health,
    Hitokoto,
    LedgerGap,
    Memory,
    Point,
    Scope,
    Series,
    ServerStatus,
    Site,
    Statistic,
    Status,
    V2StatisticResponse,
};

export const SCOPES: readonly Scope[] = [
    "all",
    "v1.hitokoto.cn",
    "international.v1.hitokoto.cn",
    "api.hitokoto.cn",
    "sslapi.hitokoto.cn",
    "api.a632079.me",
    "legacy.api.a632079.me",
    "other",
];

export const GRAINS: readonly Grain[] = ["hour", "day", "month"];

export type RangePreset = "24h" | "7d" | "30d" | "90d" | "12m";

export const HOUR_SEC = 3600;
const MAX_POINTS = 744;

export class PublicApiError extends Error {
    readonly status: number;
    readonly code?: string;

    constructor(message: string, status: number, code?: string) {
        super(message);
        this.name = "PublicApiError";
        this.status = status;
        this.code = code;
    }
}

const HTTP_ERRORS: Record<number, string> = {
    400: "查询参数超出统计窗口或粒度限制。",
    429: "当前查询人数较多，请稍后再试。",
    503: "已确认的账本统计尚未发布，当前仅展示实时集群数据。",
};

client.setConfig({
    baseUrl: "",
    cache: "no-store",
});

client.interceptors.error.use((error, response) => {
    if (error instanceof z.ZodError) {
        return new PublicApiError("服务端响应格式与公开协议契约不匹配。", 500);
    }
    if (response && !response.ok) {
        const parsed = zFailure.safeParse(error);
        const code = parsed.success ? parsed.data.code : undefined;
        return new PublicApiError(
            HTTP_ERRORS[response.status] ??
                `请求失败（HTTP ${response.status}）`,
            response.status,
            code,
        );
    }
    if (error instanceof Error) {
        return error;
    }
    return new PublicApiError("网络连接异常，请稍后重试。", 0);
});

export function isReadyV1Data(
    envelope: EnvelopeV1StatisticData | undefined,
): envelope is EnvelopeV1StatisticData & { data: Statistic } {
    return (
        envelope != null &&
        envelope.code === 200 &&
        typeof envelope.data === "object" &&
        envelope.data !== null &&
        "requests" in envelope.data &&
        "status" in envelope.data
    );
}

/**
 * Compute whole-UTC-hour [from, to) boundaries that strictly obey the v2 contract:
 * - non-negative whole UTC hours
 * - <= 12 calendar months span
 * - <= 744 returned points for the requested grain
 */
export function computeV2Window(
    grain: Grain,
    preset: RangePreset,
    nowSec: number = Math.floor(Date.now() / 1000),
): { from: number; to: number } {
    const to = Math.floor(nowSec / HOUR_SEC) * HOUR_SEC;
    let hours: number;
    if (grain === "hour") {
        hours =
            preset === "24h"
                ? 24
                : preset === "7d"
                  ? 24 * 7
                  : Math.min(24 * 30, MAX_POINTS);
    } else if (grain === "day") {
        hours =
            preset === "7d"
                ? 24 * 7
                : preset === "30d"
                  ? 24 * 30
                  : preset === "90d"
                    ? 24 * 90
                    : 24 * 365;
    } else {
        // 12 calendar months cap: use 360 days (8640h) to safely stay within any 12-month boundary.
        hours = preset === "90d" ? 24 * 90 : 24 * 360;
    }
    const maxHoursForGrain = grain === "hour" ? MAX_POINTS : 24 * 360;
    const clampedHours = Math.max(1, Math.min(hours, maxHoursForGrain));
    const from = Math.max(0, to - clampedHours * HOUR_SEC);
    return { from, to: Math.max(from + HOUR_SEC, to) };
}

export const healthQueryOptions = () => ({
    ...getHealthzOptions(),
    refetchInterval: 30_000,
    retry: 1,
});

export const v1StatisticQueryOptions = () => ({
    ...getV1StatisticOptions(),
    refetchInterval: 10_000,
    retry: 1,
});

export const v2StatisticQueryOptions = (params?: {
    site?: Scope;
    from?: number;
    to?: number;
    grain?: Grain;
}) => ({
    ...getV2StatisticOptions(params ? { query: params } : undefined),
    refetchInterval: 60_000,
    retry: (failureCount: number, error: unknown) => {
        if (error instanceof PublicApiError && error.status === 503) {
            return false;
        }
        return failureCount < 1;
    },
});
