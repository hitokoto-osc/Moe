import { useEffect, useState } from "react";
import { useForm } from "@tanstack/react-form";
import { useQueryClient } from "@tanstack/react-query";
import {
    AlertCircle,
    Check,
    Copy,
    Download,
    FileCode2,
    Info,
    KeyRound,
    Loader2,
    ShieldAlert,
} from "lucide-react";
import { toast } from "sonner";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
    Dialog,
    DialogContent,
    DialogDescription,
    DialogFooter,
    DialogHeader,
    DialogTitle,
} from "@/components/ui/dialog";
import { Field, FieldError, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
    issueNodeTokenOnce,
    listGapsQueryKey,
    listNodesQueryKey,
    listTargetsQueryKey,
    listWatermarksQueryKey,
    reasonFormSchema,
    Status,
    type IssuedToken,
    type NodeRow,
} from "@/lib/api";

type TokenTab = "moe.token" | ".env";

function toFieldErrors(
    errors: readonly unknown[],
): Array<{ message?: string }> {
    return errors
        .filter((e): e is NonNullable<typeof e> => e != null)
        .map((e) => {
            if (typeof e === "string") return { message: e };
            if (typeof e === "object" && "message" in e) {
                const msg = (e as { message?: unknown }).message;
                return { message: typeof msg === "string" ? msg : String(msg) };
            }
            return { message: String(e) };
        });
}

function downloadTextFile(filename: string, content: string) {
    const blob = new Blob([content], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = filename;
    link.rel = "noopener";
    document.body.append(link);
    link.click();
    link.remove();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function NodeTokenIssueDialog({
    node,
    csrf,
    onClose,
}: {
    node: NodeRow;
    csrf: string;
    onClose: () => void;
}) {
    const queryClient = useQueryClient();
    const [busy, setBusy] = useState(false);
    const [errorMessage, setErrorMessage] = useState("");
    const [issued, setIssued] = useState<IssuedToken | null>(null);
    const [activeTab, setActiveTab] = useState<TokenTab>("moe.token");
    const [copiedTab, setCopiedTab] = useState<TokenTab | null>(null);
    const [savedTabs, setSavedTabs] = useState<ReadonlySet<TokenTab>>(
        () => new Set(),
    );

    useEffect(() => {
        return () => {
            setIssued(null);
        };
    }, []);

    function handleClose() {
        if (busy) return;
        setIssued(null);
        setCopiedTab(null);
        setSavedTabs(new Set());
        setErrorMessage("");
        onClose();
    }

    const form = useForm({
        defaultValues: {
            reason: "",
        },
        validators: { onSubmit: reasonFormSchema },
        onSubmit: async ({ value }) => {
            if (busy) return;
            const parsed = reasonFormSchema.parse(value);
            setBusy(true);
            setErrorMessage("");
            try {
                const res = await issueNodeTokenOnce(node, parsed, csrf);
                setIssued(res);
                setActiveTab("moe.token");
                setSavedTabs(new Set());
                toast.success("节点推送令牌签发成功", {
                    description: `${res.receipt.node_id} · 修订 ${res.receipt.revision}`,
                });
                void Promise.all([
                    queryClient.invalidateQueries({
                        queryKey: listNodesQueryKey(),
                    }),
                    queryClient.invalidateQueries({
                        queryKey: listWatermarksQueryKey(),
                    }),
                    queryClient.invalidateQueries({
                        queryKey: listGapsQueryKey(),
                    }),
                    queryClient.invalidateQueries({
                        predicate: (q) =>
                            Array.isArray(q.queryKey) &&
                            typeof q.queryKey[0] === "object" &&
                            q.queryKey[0] !== null &&
                            "_id" in q.queryKey[0] &&
                            q.queryKey[0]._id === listTargetsQueryKey()[0]._id,
                    }),
                ]);
            } catch (err) {
                const msg =
                    err instanceof Error
                        ? err.message
                        : "令牌签发失败，请稍后重试。";
                setErrorMessage(
                    `${msg} 如已触发服务端签发但响应丢失，请关闭窗口刷新修订版本后重新发起签发。`,
                );
            } finally {
                setBusy(false);
            }
        },
    });

    const isPending = node.state === Status.Pending;
    const actionHeading = isPending ? "签发节点推送令牌" : "轮换节点推送令牌";

    const envSnippet = issued
        ? [
              `# 1) 在「moe.token 明文」页签下载或复制一次性令牌，勿将明文写入 .env`,
              `# 2) 确保目录与令牌文件属主为 10001:10001（hitokoto-api UID 10001，vmagent 默认 root 均可读）：`,
              `#    install -d -o 10001 -g 10001 -m 0750 private`,
              `#    install -o 10001 -g 10001 -m 0600 moe.token private/moe.token.tmp && mv -f private/moe.token.tmp private/moe.token`,
              `HITOKOTO_SERVER_ID=${node.server_id}`,
              `MOE_PUSH_URL=https://ingest.example.invalid`,
          ].join("\n")
        : "";

    async function handleCopy(tab: TokenTab, content: string, label: string) {
        try {
            await navigator.clipboard.writeText(content);
            setCopiedTab(tab);
            setSavedTabs((prev) => new Set(prev).add(tab));
            toast.success(`已复制 ${label}`);
            window.setTimeout(() => {
                setCopiedTab((cur) => (cur === tab ? null : cur));
            }, 1500);
        } catch {
            toast.error("复制失败，请检查剪贴板权限");
        }
    }

    function handleDownloadToken() {
        if (!issued) return;
        downloadTextFile("moe.token", `${issued.token}\n`);
        setSavedTabs((prev) => new Set(prev).add("moe.token"));
        toast.success("已开始下载 moe.token");
    }

    return (
        <Dialog
            open
            onOpenChange={(open) => {
                if (!open) handleClose();
            }}
        >
            <DialogContent
                className={
                    issued
                        ? "max-h-[92dvh] overflow-y-auto sm:max-w-2xl"
                        : "max-h-[92dvh] overflow-y-auto sm:max-w-xl"
                }
                onInteractOutside={(e) => {
                    if (issued || busy) e.preventDefault();
                }}
                onEscapeKeyDown={(e) => {
                    if (issued || busy) e.preventDefault();
                }}
            >
                <DialogHeader>
                    <DialogTitle className="flex items-center gap-2">
                        <KeyRound className="size-4 text-primary" />
                        {issued ? "一次性推送令牌签发完成" : actionHeading}
                    </DialogTitle>
                    <DialogDescription>
                        <span className="inline-flex flex-wrap items-center gap-1.5">
                            <span>{node.name}</span>
                            <span>·</span>
                            <code className="font-mono text-xs">
                                {node.node_id}
                            </code>
                            <span>
                                / 修订{" "}
                                {issued
                                    ? issued.receipt.revision
                                    : node.revision}
                            </span>
                        </span>
                    </DialogDescription>
                </DialogHeader>

                {!issued ? (
                    <form
                        noValidate
                        onSubmit={(e) => {
                            e.preventDefault();
                            e.stopPropagation();
                            void form.handleSubmit();
                        }}
                        className="space-y-4"
                    >
                        <Alert>
                            <Info className="size-4" />
                            <AlertTitle>推送令牌生效与轮换策略</AlertTitle>
                            <AlertDescription>
                                {isPending ? (
                                    <p>
                                        当前节点处于<strong>待审批</strong>
                                        状态：签发或换钥会
                                        <strong>
                                            立即作废旧候选令牌与旧预检记录
                                        </strong>
                                        （无重叠过渡期）。部署后等待节点推送首包预检，即可点击「批准接入」。
                                    </p>
                                ) : (
                                    <p>
                                        当前节点已上线：轮换令牌后，旧令牌将保留{" "}
                                        <strong>300 秒（5 分钟）</strong>
                                        双令牌重叠过渡期，供节点平滑替换{" "}
                                        <code className="font-mono text-xs text-foreground">
                                            private/moe.token
                                        </code>{" "}
                                        文件而不中断上报。
                                    </p>
                                )}
                            </AlertDescription>
                        </Alert>

                        <form.Field name="reason">
                            {(field) => {
                                const errs = toFieldErrors(
                                    field.state.meta.errors,
                                );
                                const invalid =
                                    field.state.meta.isTouched &&
                                    errs.length > 0;
                                return (
                                    <Field data-invalid={invalid}>
                                        <FieldLabel htmlFor="token-issue-reason">
                                            操作理由
                                        </FieldLabel>
                                        <Input
                                            id="token-issue-reason"
                                            maxLength={240}
                                            placeholder="填写工单号或令牌签发 / 轮换原因，计入审计日志"
                                            aria-invalid={invalid}
                                            value={field.state.value}
                                            onBlur={field.handleBlur}
                                            onChange={(e) =>
                                                field.handleChange(
                                                    e.target.value,
                                                )
                                            }
                                        />
                                        {invalid && (
                                            <FieldError errors={errs} />
                                        )}
                                    </Field>
                                );
                            }}
                        </form.Field>

                        {errorMessage && (
                            <Alert variant="destructive">
                                <AlertCircle className="size-4" />
                                <AlertTitle>令牌签发失败</AlertTitle>
                                <AlertDescription>
                                    {errorMessage}
                                </AlertDescription>
                            </Alert>
                        )}

                        <DialogFooter className="pt-2">
                            <Button
                                type="button"
                                variant="outline"
                                disabled={busy}
                                onClick={handleClose}
                            >
                                取消
                            </Button>
                            <Button type="submit" disabled={busy}>
                                {busy ? (
                                    <Loader2 className="size-4 animate-spin" />
                                ) : (
                                    <KeyRound className="size-4" />
                                )}
                                {busy ? "签发中…" : "确认签发"}
                            </Button>
                        </DialogFooter>
                    </form>
                ) : (
                    <div className="space-y-4">
                        <Alert variant="destructive">
                            <ShieldAlert className="size-4" />
                            <AlertTitle>
                                一次性凭证：推送令牌仅展示这一次
                            </AlertTitle>
                            <AlertDescription>
                                <p>
                                    关闭此弹窗后，页面不再保留或再次展示令牌明文，且后端仅存摘要无法找回。请立即复制或下载{" "}
                                    <code className="font-mono text-xs">
                                        moe.token
                                    </code>{" "}
                                    并设属主与权限为{" "}
                                    <code className="font-mono text-xs">
                                        10001:10001 / 0600
                                    </code>
                                    ；若丢失请重新轮换签发。
                                </p>
                            </AlertDescription>
                        </Alert>

                        <div className="rounded-lg border bg-muted/30 px-3.5 py-2.5 text-xs text-muted-foreground">
                            生效策略（修订{" "}
                            <span className="font-mono text-foreground">
                                rev {issued.receipt.revision}
                            </span>
                            ）：
                            {isPending
                                ? "待审批节点旧候选令牌已立即失效；节点启动推送首包后 30 秒内可完成审批。"
                                : "旧令牌保留 300 秒双令牌重叠过渡，替换文件后无需重启容器。"}
                        </div>

                        <Tabs
                            value={activeTab}
                            onValueChange={(v) => setActiveTab(v as TokenTab)}
                            className="gap-3"
                        >
                            <TabsList className="grid w-full grid-cols-2">
                                <TabsTrigger
                                    value="moe.token"
                                    className="gap-1.5 font-mono text-xs"
                                >
                                    <span>moe.token 明文</span>
                                    <Badge
                                        variant="destructive"
                                        className="hidden px-1.5 py-0 text-[10px] sm:inline-flex"
                                    >
                                        仅一次
                                    </Badge>
                                    {savedTabs.has("moe.token") && (
                                        <Check className="size-3 text-[var(--status-active-fg)]" />
                                    )}
                                </TabsTrigger>
                                <TabsTrigger
                                    value=".env"
                                    className="gap-1.5 font-mono text-xs"
                                >
                                    <span>.env 配置片段</span>
                                    {savedTabs.has(".env") && (
                                        <Check className="size-3 text-[var(--status-active-fg)]" />
                                    )}
                                </TabsTrigger>
                            </TabsList>

                            <TabsContent
                                value="moe.token"
                                className="space-y-2.5"
                            >
                                <div className="flex flex-wrap items-center justify-between gap-2">
                                    <div className="flex items-center gap-2 text-sm font-medium">
                                        <KeyRound className="size-4 text-muted-foreground" />
                                        <span>Bearer 推送令牌</span>
                                    </div>
                                    <div className="flex items-center gap-1.5">
                                        <Button
                                            type="button"
                                            size="sm"
                                            variant="outline"
                                            onClick={() =>
                                                void handleCopy(
                                                    "moe.token",
                                                    issued.token,
                                                    "moe.token",
                                                )
                                            }
                                        >
                                            {copiedTab === "moe.token" ? (
                                                <Check className="size-3.5 text-[var(--status-active-fg)]" />
                                            ) : (
                                                <Copy className="size-3.5" />
                                            )}
                                            {copiedTab === "moe.token"
                                                ? "已复制"
                                                : "复制令牌"}
                                        </Button>
                                        <Button
                                            type="button"
                                            size="sm"
                                            variant="secondary"
                                            onClick={handleDownloadToken}
                                        >
                                            <Download className="size-3.5" />
                                            下载 moe.token
                                        </Button>
                                    </div>
                                </div>
                                <pre className="overflow-auto rounded-lg border bg-muted/40 p-3 font-mono text-xs leading-relaxed break-all text-foreground select-all">
                                    {issued.token}
                                </pre>
                            </TabsContent>

                            <TabsContent value=".env" className="space-y-2.5">
                                <div className="flex flex-wrap items-center justify-between gap-2">
                                    <div className="flex items-center gap-2 text-sm font-medium">
                                        <FileCode2 className="size-4 text-muted-foreground" />
                                        <span>节点 .env 参考片段</span>
                                    </div>
                                    <Button
                                        type="button"
                                        size="sm"
                                        variant="outline"
                                        onClick={() =>
                                            void handleCopy(
                                                ".env",
                                                envSnippet,
                                                ".env 片段",
                                            )
                                        }
                                    >
                                        {copiedTab === ".env" ? (
                                            <Check className="size-3.5 text-[var(--status-active-fg)]" />
                                        ) : (
                                            <Copy className="size-3.5" />
                                        )}
                                        {copiedTab === ".env"
                                            ? "已复制"
                                            : "复制片段"}
                                    </Button>
                                </div>
                                <pre className="max-h-52 overflow-auto rounded-lg border bg-muted/40 p-3 font-mono text-[11px] leading-relaxed whitespace-pre-wrap break-all text-foreground select-all">
                                    {envSnippet}
                                </pre>
                            </TabsContent>
                        </Tabs>

                        <DialogFooter className="border-t pt-3">
                            <Button type="button" onClick={handleClose}>
                                我已保存令牌并关闭
                            </Button>
                        </DialogFooter>
                    </div>
                )}
            </DialogContent>
        </Dialog>
    );
}
