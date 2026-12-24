import { useEffect, useState } from "react";
import { useForm } from "@tanstack/react-form";
import { useQueryClient } from "@tanstack/react-query";
import {
    AlertCircle,
    Check,
    Copy,
    Download,
    FileKey2,
    Info,
    KeyRound,
    Loader2,
    ShieldAlert,
} from "lucide-react";
import { toast } from "sonner";
import { CopyButton } from "@/components/copy-button";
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
import {
    Field,
    FieldDescription,
    FieldError,
    FieldLabel,
} from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Separator } from "@/components/ui/separator";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
    issueFormSchema,
    issueNodeCertificateOnce,
    listGapsQueryKey,
    listNodesQueryKey,
    listTargetsQueryKey,
    listWatermarksQueryKey,
    Status,
    type IssuedCertificate,
    type NodeRow,
} from "@/lib/api";
import { formatAbsoluteTime } from "@/lib/format";

const VALIDITY_PRESETS = [90, 180, 365, 825] as const;

type ArtifactTab = "node.crt" | "node.key" | "ca.crt";

interface PemArtifact {
    id: ArtifactTab;
    filename: ArtifactTab;
    title: string;
    description: string;
    sensitive: boolean;
    content: string;
}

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

function downloadPemFile(filename: string, content: string) {
    const blob = new Blob([content], { type: "application/x-pem-file" });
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

export function NodeCertificateIssueDialog({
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
    const [issued, setIssued] = useState<IssuedCertificate | null>(null);
    const [activeTab, setActiveTab] = useState<ArtifactTab>("node.crt");
    const [copiedId, setCopiedId] = useState<ArtifactTab | null>(null);
    const [savedFiles, setSavedFiles] = useState<ReadonlySet<ArtifactTab>>(
        () => new Set(),
    );

    // Ensure one-time key material is explicitly cleared from component state on unmount.
    useEffect(() => {
        return () => {
            setIssued(null);
        };
    }, []);

    function handleClose() {
        if (busy) return;
        setIssued(null);
        setSavedFiles(new Set());
        setCopiedId(null);
        setErrorMessage("");
        onClose();
    }

    const form = useForm({
        defaultValues: {
            validity_days: 365,
            reason: "",
        },
        validators: { onSubmit: issueFormSchema },
        onSubmit: async ({ value }) => {
            if (busy) return;
            const parsed = issueFormSchema.parse(value);
            setBusy(true);
            setErrorMessage("");
            try {
                const cert = await issueNodeCertificateOnce(node, parsed, csrf);
                setIssued(cert);
                setActiveTab("node.crt");
                setSavedFiles(new Set());
                toast.success("节点证书签发成功", {
                    description: `${cert.receipt.node_id} · 修订 ${cert.receipt.revision}`,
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
                        : "证书签发失败，请稍后重试。";
                setErrorMessage(
                    `${msg} 如已触发服务端签发但响应丢失，请关闭窗口刷新修订版本后重新发起签发。`,
                );
            } finally {
                setBusy(false);
            }
        },
    });

    const artifacts: PemArtifact[] = issued
        ? [
              {
                  id: "node.crt",
                  filename: "node.crt",
                  title: "节点叶子证书",
                  description:
                      "安装至节点私网部署目录的 node.crt，包含节点 SPIFFE URI 与私网 IPv4 SAN。",
                  sensitive: false,
                  content: issued.certificate_pem,
              },
              {
                  id: "node.key",
                  filename: "node.key",
                  title: "节点私钥 (PKCS#8)",
                  description:
                      "未加密 PKCS#8 私钥，仅在当前窗口展示一次；请妥善写入受限权限文件（chmod 600）。",
                  sensitive: true,
                  content: issued.private_key_pem,
              },
              {
                  id: "ca.crt",
                  filename: "ca.crt",
                  title: "中间 CA 证书链",
                  description: "用于网关与节点校验的签发中间 CA 证书链 PEM。",
                  sensitive: false,
                  content: issued.ca_chain_pem,
              },
          ]
        : [];

    async function handleCopyArtifact(artifact: PemArtifact) {
        try {
            await navigator.clipboard.writeText(artifact.content);
            setCopiedId(artifact.id);
            setSavedFiles((prev) => new Set(prev).add(artifact.id));
            toast.success(`已复制 ${artifact.filename}`);
            window.setTimeout(() => {
                setCopiedId((current) =>
                    current === artifact.id ? null : current,
                );
            }, 1500);
        } catch {
            toast.error("复制失败，请检查剪贴板权限");
        }
    }

    function handleDownloadArtifact(artifact: PemArtifact) {
        downloadPemFile(artifact.filename, artifact.content);
        setSavedFiles((prev) => new Set(prev).add(artifact.id));
        toast.success(`已开始下载 ${artifact.filename}`);
    }

    const actionHeading =
        node.state === Status.Pending ? "签发节点证书" : "签发 / 轮换节点证书";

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
                        {issued ? "一次性凭证签发完成" : actionHeading}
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
                            <AlertTitle>内置中间 CA 签发说明</AlertTitle>
                            <AlertDescription>
                                <p>
                                    将为节点签发包含{" "}
                                    <code className="font-mono text-xs text-foreground">
                                        spiffe://moe/node/{node.node_id}
                                    </code>{" "}
                                    与私网地址{" "}
                                    <code className="font-mono text-xs text-foreground">
                                        {node.snapshot_addr.split(":")[0]}
                                    </code>{" "}
                                    的新证书，并自动更新注册指纹。签发后入站旧凭证保留
                                    5 分钟重叠过渡，快照指纹立即生效。
                                </p>
                            </AlertDescription>
                        </Alert>

                        <form.Field name="validity_days">
                            {(field) => {
                                const errs = toFieldErrors(
                                    field.state.meta.errors,
                                );
                                const invalid =
                                    field.state.meta.isTouched &&
                                    errs.length > 0;
                                return (
                                    <Field data-invalid={invalid}>
                                        <div className="flex flex-wrap items-center justify-between gap-2">
                                            <FieldLabel htmlFor="issue-validity-days">
                                                证书有效期（天）
                                            </FieldLabel>
                                            <div className="flex flex-wrap items-center gap-1">
                                                {VALIDITY_PRESETS.map(
                                                    (days) => (
                                                        <Button
                                                            key={days}
                                                            type="button"
                                                            size="xs"
                                                            variant={
                                                                field.state
                                                                    .value ===
                                                                days
                                                                    ? "secondary"
                                                                    : "ghost"
                                                            }
                                                            className="font-mono tabular-nums"
                                                            onClick={() =>
                                                                field.handleChange(
                                                                    days,
                                                                )
                                                            }
                                                        >
                                                            {days}d
                                                        </Button>
                                                    ),
                                                )}
                                            </div>
                                        </div>
                                        <Input
                                            id="issue-validity-days"
                                            type="number"
                                            className="font-mono tabular-nums"
                                            min={1}
                                            max={825}
                                            step={1}
                                            aria-invalid={invalid}
                                            value={
                                                Number.isNaN(field.state.value)
                                                    ? ""
                                                    : field.state.value
                                            }
                                            onBlur={field.handleBlur}
                                            onChange={(e) => {
                                                const raw = e.target.value;
                                                field.handleChange(
                                                    raw === ""
                                                        ? Number.NaN
                                                        : Number(raw),
                                                );
                                            }}
                                        />
                                        <FieldDescription>
                                            默认 365 天，允许范围 1–825
                                            天（受中间 CA 剩余有效期约束）。
                                        </FieldDescription>
                                        {invalid && (
                                            <FieldError errors={errs} />
                                        )}
                                    </Field>
                                );
                            }}
                        </form.Field>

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
                                        <FieldLabel htmlFor="issue-reason">
                                            操作理由
                                        </FieldLabel>
                                        <Input
                                            id="issue-reason"
                                            maxLength={240}
                                            placeholder="填写工单号或证书签发 / 轮换原因，计入审计日志"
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
                                <AlertTitle>证书签发失败</AlertTitle>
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
                                一次性凭证：私钥仅展示这一次
                            </AlertTitle>
                            <AlertDescription>
                                关闭此弹窗后，私钥将立即从浏览器内存中销毁且无法再次查看或找回。请立即复制或下载全部凭证文件；若不慎丢失，请重新签发轮换。
                            </AlertDescription>
                        </Alert>

                        <div className="space-y-2.5 rounded-lg border bg-muted/30 p-3.5 text-xs">
                            <div className="flex flex-col gap-1">
                                <span className="text-[11px] text-muted-foreground">
                                    新证书指纹 (SHA-256)
                                </span>
                                <div className="flex items-center gap-1.5">
                                    <code className="break-all font-mono text-xs text-foreground">
                                        {issued.fingerprint}
                                    </code>
                                    <CopyButton
                                        value={issued.fingerprint}
                                        label="新证书指纹"
                                        className="shrink-0"
                                    />
                                </div>
                            </div>

                            <Separator />

                            <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                                <div>
                                    <span className="block text-[11px] text-muted-foreground">
                                        生效时间 (not_before)
                                    </span>
                                    <span className="font-mono tabular-nums text-foreground">
                                        {formatAbsoluteTime(issued.not_before)}
                                    </span>
                                </div>
                                <div>
                                    <span className="block text-[11px] text-muted-foreground">
                                        到期时间 (not_after)
                                    </span>
                                    <span className="font-mono tabular-nums text-foreground">
                                        {formatAbsoluteTime(issued.not_after)}
                                    </span>
                                </div>
                            </div>

                            <p className="text-[11px] text-muted-foreground">
                                生效策略：入站旧凭证保留 5
                                分钟重叠过渡，快照指纹已立即切换至上述新指纹（修订{" "}
                                <span className="font-mono text-foreground">
                                    rev {issued.receipt.revision}
                                </span>
                                ）。
                            </p>
                        </div>

                        <Tabs
                            value={activeTab}
                            onValueChange={(value) =>
                                setActiveTab(value as ArtifactTab)
                            }
                            className="gap-3"
                        >
                            <TabsList className="grid w-full grid-cols-3">
                                {artifacts.map((artifact) => (
                                    <TabsTrigger
                                        key={artifact.id}
                                        value={artifact.id}
                                        className="gap-1.5 font-mono text-xs"
                                    >
                                        <span>{artifact.filename}</span>
                                        {artifact.sensitive && (
                                            <Badge
                                                variant="destructive"
                                                className="hidden px-1.5 py-0 text-[10px] sm:inline-flex"
                                            >
                                                仅一次
                                            </Badge>
                                        )}
                                        {savedFiles.has(artifact.id) && (
                                            <Check className="size-3 text-[var(--status-active-fg)]" />
                                        )}
                                    </TabsTrigger>
                                ))}
                            </TabsList>

                            {artifacts.map((artifact) => (
                                <TabsContent
                                    key={artifact.id}
                                    value={artifact.id}
                                    className="space-y-2.5"
                                >
                                    <div className="space-y-1">
                                        <div className="flex flex-wrap items-center justify-between gap-2">
                                            <div className="flex min-w-0 items-center gap-2 text-sm font-medium">
                                                <FileKey2 className="size-4 shrink-0 text-muted-foreground" />
                                                <span>{artifact.title}</span>
                                                <code className="font-mono text-xs text-muted-foreground">
                                                    {artifact.filename}
                                                </code>
                                            </div>

                                            <div className="flex shrink-0 items-center gap-1.5">
                                                <Button
                                                    type="button"
                                                    size="sm"
                                                    variant="outline"
                                                    onClick={() =>
                                                        void handleCopyArtifact(
                                                            artifact,
                                                        )
                                                    }
                                                >
                                                    {copiedId ===
                                                    artifact.id ? (
                                                        <Check className="size-3.5 text-[var(--status-active-fg)]" />
                                                    ) : (
                                                        <Copy className="size-3.5" />
                                                    )}
                                                    {copiedId === artifact.id
                                                        ? "已复制"
                                                        : "复制"}
                                                </Button>
                                                <Button
                                                    type="button"
                                                    size="sm"
                                                    variant="secondary"
                                                    onClick={() =>
                                                        handleDownloadArtifact(
                                                            artifact,
                                                        )
                                                    }
                                                >
                                                    <Download className="size-3.5" />
                                                    下载 {artifact.filename}
                                                </Button>
                                            </div>
                                        </div>
                                        <p className="text-xs text-muted-foreground">
                                            {artifact.description}
                                        </p>
                                    </div>

                                    <pre className="max-h-52 overflow-auto rounded-lg border bg-muted/40 p-3 font-mono text-[11px] leading-relaxed whitespace-pre-wrap break-all text-foreground select-all">
                                        {artifact.content}
                                    </pre>
                                </TabsContent>
                            ))}
                        </Tabs>

                        <DialogFooter className="flex-col gap-2 border-t pt-3 sm:flex-row sm:items-center sm:justify-between">
                            <div className="flex flex-wrap items-center gap-1.5">
                                {artifacts.map((artifact) => (
                                    <Button
                                        key={artifact.id}
                                        type="button"
                                        size="xs"
                                        variant="outline"
                                        className="font-mono"
                                        onClick={() =>
                                            handleDownloadArtifact(artifact)
                                        }
                                    >
                                        {savedFiles.has(artifact.id) ? (
                                            <Check className="size-3 text-[var(--status-active-fg)]" />
                                        ) : (
                                            <Download className="size-3" />
                                        )}
                                        {artifact.filename}
                                    </Button>
                                ))}
                            </div>
                            <Button type="button" onClick={handleClose}>
                                我已保存凭证，关闭并销毁私钥
                            </Button>
                        </DialogFooter>
                    </div>
                )}
            </DialogContent>
        </Dialog>
    );
}
