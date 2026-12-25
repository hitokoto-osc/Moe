import type { GapReason, Grain, RangePreset, Scope } from "@/lib/api";

export const SCOPE_LABELS: Record<Scope, string> = {
    all: "全部站点",
    "v1.hitokoto.cn": "v1.hitokoto.cn",
    "international.v1.hitokoto.cn": "international.v1.hitokoto.cn",
    "api.hitokoto.cn": "api.hitokoto.cn",
    "sslapi.hitokoto.cn": "sslapi.hitokoto.cn",
    "api.a632079.me": "api.a632079.me",
    "legacy.api.a632079.me": "legacy.api.a632079.me",
    other: "其他站点",
};

export const GRAIN_LABELS: Record<Grain, string> = {
    hour: "按小时",
    day: "按天",
    month: "按月",
};

export const PRESET_LABELS: Record<RangePreset, string> = {
    "24h": "近 24 小时",
    "7d": "近 7 天",
    "30d": "近 30 天",
    "90d": "近 90 天",
    "12m": "近 12 个月",
};

export const PRESETS_BY_GRAIN: Record<Grain, readonly RangePreset[]> = {
    hour: ["24h", "7d", "30d"],
    day: ["7d", "30d", "90d", "12m"],
    month: ["90d", "12m"],
};

export const GAP_REASON_LABELS: Record<GapReason, string> = {
    missing_evidence: "数据缺失",
    incomplete_coverage: "覆盖不足",
};

export const HITOKOTO_CATEGORY_LABELS: Record<string, string> = {
    a: "动画",
    b: "漫画",
    c: "游戏",
    d: "文学",
    e: "原创",
    f: "来自网络",
    g: "其他",
    h: "影视",
    i: "诗词",
    j: "网易云",
    k: "哲学",
    l: "抖机灵",
};

const integerFormatter = new Intl.NumberFormat("zh-CN");
const compactFormatter = new Intl.NumberFormat("zh-CN", {
    notation: "compact",
    maximumFractionDigits: 2,
});
const relativeFormatter = new Intl.RelativeTimeFormat("zh-CN", {
    numeric: "auto",
});

export function formatInteger(value: number): string {
    return integerFormatter.format(Math.round(value));
}

export function formatCompact(value: number): string {
    if (value < 10_000) return integerFormatter.format(Math.round(value));
    return compactFormatter.format(value);
}

export function formatBigDecimal(raw: string): string {
    try {
        return BigInt(raw).toLocaleString("zh-CN");
    } catch {
        return raw;
    }
}

export function parseDecimalToNumber(
    raw: string | null | undefined,
): number | null {
    if (raw == null) return null;
    const n = Number(raw);
    return Number.isFinite(n) ? n : null;
}

export function formatAbsoluteTime(
    timestamp: number | null | undefined,
    unit: "s" | "ms" = "s",
): string {
    if (!timestamp) return "暂无记录";
    const ms = unit === "ms" ? timestamp : timestamp * 1000;
    return new Date(ms).toLocaleString("zh-CN", {
        timeZone: "Asia/Shanghai",
        hour12: false,
    });
}

export function formatRelativeTime(
    timestamp: number | null | undefined,
    unit: "s" | "ms" = "s",
): string {
    if (!timestamp) return "暂无记录";
    const sec = unit === "ms" ? timestamp / 1000 : timestamp;
    const diff = Math.round(sec - Date.now() / 1000);
    const abs = Math.abs(diff);
    if (abs < 60) return relativeFormatter.format(diff, "second");
    if (abs < 3600)
        return relativeFormatter.format(Math.round(diff / 60), "minute");
    if (abs < 86400)
        return relativeFormatter.format(Math.round(diff / 3600), "hour");
    return relativeFormatter.format(Math.round(diff / 86400), "day");
}

export function formatClockTime(timestampMs: number): string {
    if (!timestampMs) return "—";
    return new Date(timestampMs).toLocaleTimeString("zh-CN", {
        timeZone: "Asia/Shanghai",
        hour12: false,
    });
}

const shanghaiClockShortFormatter = new Intl.DateTimeFormat("zh-CN", {
    timeZone: "Asia/Shanghai",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
});

const shanghaiDateTimeShortFormatter = new Intl.DateTimeFormat("zh-CN", {
    timeZone: "Asia/Shanghai",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
});

export function formatShanghaiClockShort(timestampMs: number): string {
    return shanghaiClockShortFormatter.format(new Date(timestampMs));
}

export function formatShanghaiWindow(startMs: number, endMs: number): string {
    const startFull = shanghaiDateTimeShortFormatter.format(new Date(startMs));
    const endFull = shanghaiDateTimeShortFormatter.format(new Date(endMs));
    const [startDate] = startFull.split(" ");
    const [endDate, endClock] = endFull.split(" ");
    if (startDate === endDate && endClock) {
        return `${startFull} – ${endClock}`;
    }
    return `${startFull} – ${endFull}`;
}

export function formatBucketTick(fromSec: number, grain: Grain): string {
    const date = new Date(fromSec * 1000);
    if (grain === "month") {
        return new Intl.DateTimeFormat("zh-CN", {
            timeZone: "Asia/Shanghai",
            year: "numeric",
            month: "2-digit",
        }).format(date);
    }
    if (grain === "day") {
        return new Intl.DateTimeFormat("zh-CN", {
            timeZone: "Asia/Shanghai",
            month: "2-digit",
            day: "2-digit",
        }).format(date);
    }
    return new Intl.DateTimeFormat("zh-CN", {
        timeZone: "Asia/Shanghai",
        month: "2-digit",
        day: "2-digit",
        hour: "2-digit",
        minute: "2-digit",
        hour12: false,
    }).format(date);
}

export function formatBucketRange(
    fromSec: number,
    toSec: number,
    grain: Grain,
): string {
    const start = formatBucketTick(fromSec, grain);
    if (grain === "month") return start;
    const end = formatBucketTick(toSec, grain);
    return `${start} – ${end}`;
}

export function formatMemoryMb(value: number): string {
    if (!Number.isFinite(value)) return "—";
    if (value >= 1024) {
        return `${(value / 1024).toFixed(2)} GiB`;
    }
    return `${value.toFixed(1)} MiB`;
}
