import { useRef } from "react";
import { useForm } from "@tanstack/react-form";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import {
    AlertCircle,
    AlertTriangle,
    KeyRound,
    Loader2,
    ShieldAlert,
} from "lucide-react";
import { toast } from "sonner";
import { CopyButton } from "@/components/copy-button";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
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
    FieldContent,
    FieldDescription,
    FieldError,
    FieldLabel,
} from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import {
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
} from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import {
    Action,
    approveFormSchema,
    commit,
    createFormSchema,
    editFormSchema,
    generatePlaceholderFingerprint,
    listGapsQueryKey,
    listNodesQueryKey,
    listTargetsQueryKey,
    listWatermarksQueryKey,
    Mode,
    reasonFormSchema,
    retireFormSchema,
    rotateFormSchema,
    type Mutation,
    type NodeRow,
} from "@/lib/api";
import { ACTION_TITLES, ACTION_WARNINGS, MODE_LABELS } from "@/lib/format";

export type Selection = { action: Action; node?: NodeRow };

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

function ActionWarningBanner({ action }: { action: Action }) {
    const warn = ACTION_WARNINGS[action];
    if (!warn) return null;

    return (
        <Alert variant={warn.destructive ? "destructive" : "default"}>
            {warn.destructive ? (
                <ShieldAlert className="size-4" />
            ) : (
                <AlertTriangle className="size-4" />
            )}
            <AlertTitle>{warn.title}</AlertTitle>
            <AlertDescription>{warn.body}</AlertDescription>
        </Alert>
    );
}

function SubmissionErrorBanner({ message }: { message: string }) {
    if (!message) return null;
    return (
        <Alert variant="destructive">
            <AlertCircle className="size-4" />
            <AlertTitle>提交失败</AlertTitle>
            <AlertDescription>{message}</AlertDescription>
        </Alert>
    );
}

function DialogActionFooter({
    action,
    busy,
    onCancel,
}: {
    action: Action;
    busy: boolean;
    onCancel: () => void;
}) {
    const isDanger = action === Action.Retire || action === Action.Delete;
    return (
        <DialogFooter className="pt-2">
            <Button
                type="button"
                variant="outline"
                disabled={busy}
                onClick={onCancel}
            >
                取消
            </Button>
            <Button
                type="submit"
                variant={isDanger ? "destructive" : "default"}
                disabled={busy}
            >
                {busy && <Loader2 className="size-4 animate-spin" />}
                {busy ? "提交中…" : ACTION_TITLES[action]}
            </Button>
        </DialogFooter>
    );
}

interface InnerFormProps {
    node?: NodeRow;
    caIssuerEnabled?: boolean;
    busy: boolean;
    errorMessage: string;
    onCancel: () => void;
    onSubmitMutation: (mutation: Mutation) => Promise<void>;
}

function CreateNodeForm({
    caIssuerEnabled = false,
    busy,
    errorMessage,
    onCancel,
    onSubmitMutation,
}: InnerFormProps) {
    const form = useForm({
        defaultValues: {
            node_id: "",
            server_id: "",
            source_id: "",
            snapshot_addr: "",
            instance_id: "",
            auth_fp: "",
            name: "",
            region: "",
            mode: Mode.EdgePush as Mode,
            weight: 1,
            public: false,
            reason: "",
        },
        validators: { onSubmit: createFormSchema },
        onSubmit: async ({ value }) => {
            const parsed = createFormSchema.parse(value);
            await onSubmitMutation({ action: Action.Create, data: parsed });
        },
    });

    return (
        <form
            noValidate
            onSubmit={(e) => {
                e.preventDefault();
                e.stopPropagation();
                void form.handleSubmit();
            }}
            className="space-y-4"
        >
            <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
                <form.Field name="node_id">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field data-invalid={invalid}>
                                <FieldLabel htmlFor="create-node-id">
                                    节点 ID
                                </FieldLabel>
                                <Input
                                    id="create-node-id"
                                    className="font-mono"
                                    placeholder="n01"
                                    aria-invalid={invalid}
                                    value={field.state.value}
                                    onBlur={field.handleBlur}
                                    onChange={(e) =>
                                        field.handleChange(e.target.value)
                                    }
                                />
                                {invalid && <FieldError errors={errs} />}
                            </Field>
                        );
                    }}
                </form.Field>

                <form.Field name="server_id">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field data-invalid={invalid}>
                                <FieldLabel htmlFor="create-server-id">
                                    服务 ID
                                </FieldLabel>
                                <Input
                                    id="create-server-id"
                                    className="font-mono"
                                    placeholder="tw01"
                                    aria-invalid={invalid}
                                    value={field.state.value}
                                    onBlur={field.handleBlur}
                                    onChange={(e) =>
                                        field.handleChange(e.target.value)
                                    }
                                />
                                {invalid && <FieldError errors={errs} />}
                            </Field>
                        );
                    }}
                </form.Field>

                <form.Field name="source_id">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field data-invalid={invalid}>
                                <FieldLabel htmlFor="create-source-id">
                                    历史来源
                                </FieldLabel>
                                <Input
                                    id="create-source-id"
                                    className="font-mono"
                                    placeholder="disk-01"
                                    aria-invalid={invalid}
                                    value={field.state.value}
                                    onBlur={field.handleBlur}
                                    onChange={(e) =>
                                        field.handleChange(e.target.value)
                                    }
                                />
                                {invalid && <FieldError errors={errs} />}
                            </Field>
                        );
                    }}
                </form.Field>

                <form.Field name="snapshot_addr">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field data-invalid={invalid}>
                                <FieldLabel htmlFor="create-snapshot-addr">
                                    私网快照地址
                                </FieldLabel>
                                <Input
                                    id="create-snapshot-addr"
                                    className="font-mono"
                                    placeholder="10.24.0.1:9443"
                                    aria-invalid={invalid}
                                    value={field.state.value}
                                    onBlur={field.handleBlur}
                                    onChange={(e) =>
                                        field.handleChange(e.target.value)
                                    }
                                />
                                {invalid && <FieldError errors={errs} />}
                            </Field>
                        );
                    }}
                </form.Field>

                <form.Field name="instance_id">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field
                                data-invalid={invalid}
                                className="sm:col-span-2"
                            >
                                <div className="flex items-center justify-between">
                                    <FieldLabel htmlFor="create-instance-id">
                                        实例 ID
                                    </FieldLabel>
                                    <span className="font-mono text-[11px] tabular-nums text-muted-foreground">
                                        {field.state.value.trim().length} / 32
                                    </span>
                                </div>
                                <Input
                                    id="create-instance-id"
                                    className="font-mono"
                                    placeholder="32 位小写十六进制"
                                    maxLength={32}
                                    aria-invalid={invalid}
                                    value={field.state.value}
                                    onBlur={field.handleBlur}
                                    onChange={(e) =>
                                        field.handleChange(e.target.value)
                                    }
                                />
                                {invalid && <FieldError errors={errs} />}
                            </Field>
                        );
                    }}
                </form.Field>

                <form.Field name="auth_fp">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field
                                data-invalid={invalid}
                                className="sm:col-span-2"
                            >
                                <div className="flex flex-wrap items-center justify-between gap-2">
                                    <FieldLabel htmlFor="create-auth-fp">
                                        证书指纹 · SHA-256
                                    </FieldLabel>
                                    <div className="flex items-center gap-2">
                                        {caIssuerEnabled && (
                                            <Button
                                                type="button"
                                                size="xs"
                                                variant="outline"
                                                onClick={() => {
                                                    void generatePlaceholderFingerprint()
                                                        .then((fp) => {
                                                            field.handleChange(
                                                                fp,
                                                            );
                                                            toast.success(
                                                                "已生成临时占位指纹",
                                                            );
                                                        })
                                                        .catch(() => {
                                                            toast.error(
                                                                "当前环境无法生成随机指纹",
                                                            );
                                                        });
                                                }}
                                            >
                                                <KeyRound className="size-3" />
                                                生成临时占位指纹
                                            </Button>
                                        )}
                                        <span className="font-mono text-[11px] tabular-nums text-muted-foreground">
                                            {field.state.value.trim().length} /
                                            64
                                        </span>
                                    </div>
                                </div>
                                <Input
                                    id="create-auth-fp"
                                    className="font-mono"
                                    placeholder="64 位小写十六进制"
                                    maxLength={64}
                                    aria-invalid={invalid}
                                    value={field.state.value}
                                    onBlur={field.handleBlur}
                                    onChange={(e) =>
                                        field.handleChange(e.target.value)
                                    }
                                />
                                {caIssuerEnabled && (
                                    <FieldDescription>
                                        新建节点尚无证书时，可先生成临时占位指纹；创建后点「签发
                                        / 轮换证书」即可自动替换为真实指纹。
                                    </FieldDescription>
                                )}
                                {invalid && <FieldError errors={errs} />}
                            </Field>
                        );
                    }}
                </form.Field>

                <form.Field name="name">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field data-invalid={invalid}>
                                <FieldLabel htmlFor="create-name">
                                    名称
                                </FieldLabel>
                                <Input
                                    id="create-name"
                                    placeholder="台北 · 中心节点"
                                    maxLength={96}
                                    aria-invalid={invalid}
                                    value={field.state.value}
                                    onBlur={field.handleBlur}
                                    onChange={(e) =>
                                        field.handleChange(e.target.value)
                                    }
                                />
                                {invalid && <FieldError errors={errs} />}
                            </Field>
                        );
                    }}
                </form.Field>

                <form.Field name="region">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field data-invalid={invalid}>
                                <FieldLabel htmlFor="create-region">
                                    区域
                                </FieldLabel>
                                <Input
                                    id="create-region"
                                    placeholder="TW"
                                    maxLength={96}
                                    aria-invalid={invalid}
                                    value={field.state.value}
                                    onBlur={field.handleBlur}
                                    onChange={(e) =>
                                        field.handleChange(e.target.value)
                                    }
                                />
                                {invalid && <FieldError errors={errs} />}
                            </Field>
                        );
                    }}
                </form.Field>

                <form.Field name="mode">
                    {(field) => (
                        <Field>
                            <FieldLabel htmlFor="create-mode">
                                采集模式
                            </FieldLabel>
                            <Select
                                value={field.state.value}
                                onValueChange={(v) =>
                                    field.handleChange(v as Mode)
                                }
                            >
                                <SelectTrigger
                                    id="create-mode"
                                    className="w-full"
                                >
                                    <SelectValue />
                                </SelectTrigger>
                                <SelectContent>
                                    <SelectItem value={Mode.EdgePush}>
                                        {MODE_LABELS[Mode.EdgePush]}
                                    </SelectItem>
                                    <SelectItem value={Mode.CentralScrape}>
                                        {MODE_LABELS[Mode.CentralScrape]}
                                    </SelectItem>
                                </SelectContent>
                            </Select>
                        </Field>
                    )}
                </form.Field>

                <form.Field name="weight">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field data-invalid={invalid}>
                                <FieldLabel htmlFor="create-weight">
                                    调度权重
                                </FieldLabel>
                                <Input
                                    id="create-weight"
                                    type="number"
                                    className="font-mono tabular-nums"
                                    min={1}
                                    max={65535}
                                    aria-invalid={invalid}
                                    value={field.state.value}
                                    onBlur={field.handleBlur}
                                    onChange={(e) =>
                                        field.handleChange(
                                            Number(e.target.value),
                                        )
                                    }
                                />
                                {invalid && <FieldError errors={errs} />}
                            </Field>
                        );
                    }}
                </form.Field>

                <form.Field name="public">
                    {(field) => (
                        <Field
                            orientation="horizontal"
                            className="sm:col-span-2 rounded-lg border bg-muted/25 px-3 py-2.5"
                        >
                            <Checkbox
                                id="create-public"
                                checked={field.state.value}
                                onCheckedChange={(checked) =>
                                    field.handleChange(checked === true)
                                }
                            />
                            <FieldContent>
                                <FieldLabel htmlFor="create-public">
                                    在公开统计中显示
                                </FieldLabel>
                                <FieldDescription>
                                    勾选后该节点数据会纳入公开状态页统计汇总。
                                </FieldDescription>
                            </FieldContent>
                        </Field>
                    )}
                </form.Field>

                <form.Field name="reason">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field
                                data-invalid={invalid}
                                className="sm:col-span-2"
                            >
                                <FieldLabel htmlFor="create-reason">
                                    操作理由
                                </FieldLabel>
                                <Input
                                    id="create-reason"
                                    maxLength={240}
                                    placeholder="填写工单号或变更原因，计入审计日志"
                                    aria-invalid={invalid}
                                    value={field.state.value}
                                    onBlur={field.handleBlur}
                                    onChange={(e) =>
                                        field.handleChange(e.target.value)
                                    }
                                />
                                {invalid && <FieldError errors={errs} />}
                            </Field>
                        );
                    }}
                </form.Field>
            </div>

            <SubmissionErrorBanner message={errorMessage} />
            <DialogActionFooter
                action={Action.Create}
                busy={busy}
                onCancel={onCancel}
            />
        </form>
    );
}

function EditNodeForm({
    node,
    busy,
    errorMessage,
    onCancel,
    onSubmitMutation,
}: InnerFormProps) {
    const form = useForm({
        defaultValues: {
            name: node?.name ?? "",
            region: node?.region ?? "",
            weight: node?.weight ?? 1,
            public: node?.public ?? false,
            reason: "",
        },
        validators: { onSubmit: editFormSchema },
        onSubmit: async ({ value }) => {
            const parsed = editFormSchema.parse(value);
            await onSubmitMutation({ action: Action.Edit, data: parsed });
        },
    });

    return (
        <form
            noValidate
            onSubmit={(e) => {
                e.preventDefault();
                e.stopPropagation();
                void form.handleSubmit();
            }}
            className="space-y-4"
        >
            <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
                <form.Field name="name">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field data-invalid={invalid}>
                                <FieldLabel htmlFor="edit-name">
                                    名称
                                </FieldLabel>
                                <Input
                                    id="edit-name"
                                    maxLength={96}
                                    aria-invalid={invalid}
                                    value={field.state.value}
                                    onBlur={field.handleBlur}
                                    onChange={(e) =>
                                        field.handleChange(e.target.value)
                                    }
                                />
                                {invalid && <FieldError errors={errs} />}
                            </Field>
                        );
                    }}
                </form.Field>

                <form.Field name="region">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field data-invalid={invalid}>
                                <FieldLabel htmlFor="edit-region">
                                    区域
                                </FieldLabel>
                                <Input
                                    id="edit-region"
                                    maxLength={96}
                                    aria-invalid={invalid}
                                    value={field.state.value}
                                    onBlur={field.handleBlur}
                                    onChange={(e) =>
                                        field.handleChange(e.target.value)
                                    }
                                />
                                {invalid && <FieldError errors={errs} />}
                            </Field>
                        );
                    }}
                </form.Field>

                <form.Field name="weight">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field data-invalid={invalid}>
                                <FieldLabel htmlFor="edit-weight">
                                    调度权重
                                </FieldLabel>
                                <Input
                                    id="edit-weight"
                                    type="number"
                                    className="font-mono tabular-nums"
                                    min={1}
                                    max={65535}
                                    aria-invalid={invalid}
                                    value={field.state.value}
                                    onBlur={field.handleBlur}
                                    onChange={(e) =>
                                        field.handleChange(
                                            Number(e.target.value),
                                        )
                                    }
                                />
                                {invalid && <FieldError errors={errs} />}
                            </Field>
                        );
                    }}
                </form.Field>

                <form.Field name="public">
                    {(field) => (
                        <Field
                            orientation="horizontal"
                            className="sm:col-span-2 rounded-lg border bg-muted/25 px-3 py-2.5"
                        >
                            <Checkbox
                                id="edit-public"
                                checked={field.state.value}
                                onCheckedChange={(checked) =>
                                    field.handleChange(checked === true)
                                }
                            />
                            <FieldContent>
                                <FieldLabel htmlFor="edit-public">
                                    在公开统计中显示
                                </FieldLabel>
                            </FieldContent>
                        </Field>
                    )}
                </form.Field>

                <form.Field name="reason">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field
                                data-invalid={invalid}
                                className="sm:col-span-2"
                            >
                                <FieldLabel htmlFor="edit-reason">
                                    操作理由
                                </FieldLabel>
                                <Input
                                    id="edit-reason"
                                    maxLength={240}
                                    placeholder="填写工单号或变更原因，计入审计日志"
                                    aria-invalid={invalid}
                                    value={field.state.value}
                                    onBlur={field.handleBlur}
                                    onChange={(e) =>
                                        field.handleChange(e.target.value)
                                    }
                                />
                                {invalid && <FieldError errors={errs} />}
                            </Field>
                        );
                    }}
                </form.Field>
            </div>

            <SubmissionErrorBanner message={errorMessage} />
            <DialogActionFooter
                action={Action.Edit}
                busy={busy}
                onCancel={onCancel}
            />
        </form>
    );
}

function RotateNodeForm({
    busy,
    errorMessage,
    onCancel,
    onSubmitMutation,
}: InnerFormProps) {
    const form = useForm({
        defaultValues: { auth_fp: "", reason: "" },
        validators: { onSubmit: rotateFormSchema },
        onSubmit: async ({ value }) => {
            const parsed = rotateFormSchema.parse(value);
            await onSubmitMutation({ action: Action.Rotate, data: parsed });
        },
    });

    return (
        <form
            noValidate
            onSubmit={(e) => {
                e.preventDefault();
                e.stopPropagation();
                void form.handleSubmit();
            }}
            className="space-y-4"
        >
            <form.Field name="auth_fp">
                {(field) => {
                    const errs = toFieldErrors(field.state.meta.errors);
                    const invalid =
                        field.state.meta.isTouched && errs.length > 0;
                    return (
                        <Field data-invalid={invalid}>
                            <div className="flex items-center justify-between">
                                <FieldLabel htmlFor="rotate-auth-fp">
                                    新证书指纹 · SHA-256
                                </FieldLabel>
                                <span className="font-mono text-[11px] tabular-nums text-muted-foreground">
                                    {field.state.value.trim().length} / 64
                                </span>
                            </div>
                            <Input
                                id="rotate-auth-fp"
                                className="font-mono"
                                maxLength={64}
                                placeholder="64 位小写十六进制"
                                aria-invalid={invalid}
                                value={field.state.value}
                                onBlur={field.handleBlur}
                                onChange={(e) =>
                                    field.handleChange(e.target.value)
                                }
                            />
                            {invalid && <FieldError errors={errs} />}
                        </Field>
                    );
                }}
            </form.Field>

            <form.Field name="reason">
                {(field) => {
                    const errs = toFieldErrors(field.state.meta.errors);
                    const invalid =
                        field.state.meta.isTouched && errs.length > 0;
                    return (
                        <Field data-invalid={invalid}>
                            <FieldLabel htmlFor="rotate-reason">
                                操作理由
                            </FieldLabel>
                            <Input
                                id="rotate-reason"
                                maxLength={240}
                                placeholder="填写证书轮换工单号或原因"
                                aria-invalid={invalid}
                                value={field.state.value}
                                onBlur={field.handleBlur}
                                onChange={(e) =>
                                    field.handleChange(e.target.value)
                                }
                            />
                            {invalid && <FieldError errors={errs} />}
                        </Field>
                    );
                }}
            </form.Field>

            <SubmissionErrorBanner message={errorMessage} />
            <DialogActionFooter
                action={Action.Rotate}
                busy={busy}
                onCancel={onCancel}
            />
        </form>
    );
}

function ApproveNodeForm({
    node,
    busy,
    errorMessage,
    onCancel,
    onSubmitMutation,
}: InnerFormProps) {
    const form = useForm({
        defaultValues: { source_verified: false, reason: "" },
        validators: { onSubmit: approveFormSchema },
        onSubmit: async ({ value }) => {
            const parsed = approveFormSchema.parse(value);
            await onSubmitMutation({ action: Action.Approve, data: parsed });
        },
    });

    return (
        <form
            noValidate
            onSubmit={(e) => {
                e.preventDefault();
                e.stopPropagation();
                void form.handleSubmit();
            }}
            className="space-y-4"
        >
            {node && (
                <div className="space-y-2 rounded-lg border bg-muted/30 p-3.5 text-xs">
                    <div className="grid grid-cols-[64px_minmax(0,1fr)_auto] items-center gap-x-2 gap-y-1.5">
                        <span className="text-muted-foreground">实例 ID</span>
                        <code className="truncate font-mono text-foreground">
                            {node.instance_id}
                        </code>
                        <CopyButton value={node.instance_id} label="实例 ID" />

                        <span className="text-muted-foreground">历史来源</span>
                        <code className="truncate font-mono text-foreground">
                            {node.source_id}
                        </code>
                        <CopyButton value={node.source_id} label="历史来源" />

                        <span className="text-muted-foreground">证书指纹</span>
                        <code className="break-all font-mono text-foreground">
                            {node.auth_fp}
                        </code>
                        <CopyButton value={node.auth_fp} label="证书指纹" />
                    </div>
                    <Separator />
                    <p className="text-muted-foreground">
                        提交时将连接{" "}
                        <code className="font-mono text-foreground">
                            {node.snapshot_addr}
                        </code>{" "}
                        校验快照与落盘回执。
                    </p>
                </div>
            )}

            <form.Field name="source_verified">
                {(field) => {
                    const errs = toFieldErrors(field.state.meta.errors);
                    const invalid =
                        field.state.meta.isTouched && errs.length > 0;
                    return (
                        <Field
                            orientation="horizontal"
                            data-invalid={invalid}
                            className="rounded-lg border bg-muted/20 px-3 py-2.5"
                        >
                            <Checkbox
                                id="approve-verified"
                                checked={field.state.value}
                                aria-invalid={invalid}
                                onCheckedChange={(checked) =>
                                    field.handleChange(checked === true)
                                }
                            />
                            <FieldContent>
                                <FieldLabel htmlFor="approve-verified">
                                    已核对历史来源与数据目录，无重复继承
                                </FieldLabel>
                                {invalid && <FieldError errors={errs} />}
                            </FieldContent>
                        </Field>
                    );
                }}
            </form.Field>

            <form.Field name="reason">
                {(field) => {
                    const errs = toFieldErrors(field.state.meta.errors);
                    const invalid =
                        field.state.meta.isTouched && errs.length > 0;
                    return (
                        <Field data-invalid={invalid}>
                            <FieldLabel htmlFor="approve-reason">
                                操作理由
                            </FieldLabel>
                            <Input
                                id="approve-reason"
                                maxLength={240}
                                placeholder="填写审批说明或工单号"
                                aria-invalid={invalid}
                                value={field.state.value}
                                onBlur={field.handleBlur}
                                onChange={(e) =>
                                    field.handleChange(e.target.value)
                                }
                            />
                            {invalid && <FieldError errors={errs} />}
                        </Field>
                    );
                }}
            </form.Field>

            <SubmissionErrorBanner message={errorMessage} />
            <DialogActionFooter
                action={Action.Approve}
                busy={busy}
                onCancel={onCancel}
            />
        </form>
    );
}

function RetireNodeForm({
    busy,
    errorMessage,
    onCancel,
    onSubmitMutation,
}: InnerFormProps) {
    const form = useForm({
        defaultValues: {
            traffic_stopped: false,
            tail_confirmed: false,
            reason: "",
        },
        validators: { onSubmit: retireFormSchema },
        onSubmit: async ({ value }) => {
            const parsed = retireFormSchema.parse(value);
            await onSubmitMutation({ action: Action.Retire, data: parsed });
        },
    });

    return (
        <form
            noValidate
            onSubmit={(e) => {
                e.preventDefault();
                e.stopPropagation();
                void form.handleSubmit();
            }}
            className="space-y-4"
        >
            <ActionWarningBanner action={Action.Retire} />

            <div className="space-y-2.5">
                <form.Field name="traffic_stopped">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field
                                orientation="horizontal"
                                data-invalid={invalid}
                                className="rounded-lg border bg-muted/20 px-3 py-2.5"
                            >
                                <Checkbox
                                    id="retire-traffic"
                                    checked={field.state.value}
                                    aria-invalid={invalid}
                                    onCheckedChange={(checked) =>
                                        field.handleChange(checked === true)
                                    }
                                />
                                <FieldContent>
                                    <FieldLabel htmlFor="retire-traffic">
                                        已确认负载均衡停止分发流量
                                    </FieldLabel>
                                    {invalid && <FieldError errors={errs} />}
                                </FieldContent>
                            </Field>
                        );
                    }}
                </form.Field>

                <form.Field name="tail_confirmed">
                    {(field) => {
                        const errs = toFieldErrors(field.state.meta.errors);
                        const invalid =
                            field.state.meta.isTouched && errs.length > 0;
                        return (
                            <Field
                                orientation="horizontal"
                                data-invalid={invalid}
                                className="rounded-lg border bg-muted/20 px-3 py-2.5"
                            >
                                <Checkbox
                                    id="retire-tail"
                                    checked={field.state.value}
                                    aria-invalid={invalid}
                                    onCheckedChange={(checked) =>
                                        field.handleChange(checked === true)
                                    }
                                />
                                <FieldContent>
                                    <FieldLabel htmlFor="retire-tail">
                                        尾批样本已入库，确认永久退役
                                    </FieldLabel>
                                    {invalid && <FieldError errors={errs} />}
                                </FieldContent>
                            </Field>
                        );
                    }}
                </form.Field>
            </div>

            <form.Field name="reason">
                {(field) => {
                    const errs = toFieldErrors(field.state.meta.errors);
                    const invalid =
                        field.state.meta.isTouched && errs.length > 0;
                    return (
                        <Field data-invalid={invalid}>
                            <FieldLabel htmlFor="retire-reason">
                                操作理由
                            </FieldLabel>
                            <Input
                                id="retire-reason"
                                maxLength={240}
                                placeholder="填写节点下线原因或工单号"
                                aria-invalid={invalid}
                                value={field.state.value}
                                onBlur={field.handleBlur}
                                onChange={(e) =>
                                    field.handleChange(e.target.value)
                                }
                            />
                            {invalid && <FieldError errors={errs} />}
                        </Field>
                    );
                }}
            </form.Field>

            <SubmissionErrorBanner message={errorMessage} />
            <DialogActionFooter
                action={Action.Retire}
                busy={busy}
                onCancel={onCancel}
            />
        </form>
    );
}

function ReasonNodeForm({
    action,
    busy,
    errorMessage,
    onCancel,
    onSubmitMutation,
}: InnerFormProps & {
    action: Action.Delete | Action.Drain | Action.Resume;
}) {
    const form = useForm({
        defaultValues: { reason: "" },
        validators: { onSubmit: reasonFormSchema },
        onSubmit: async ({ value }) => {
            const parsed = reasonFormSchema.parse(value);
            await onSubmitMutation({ action, data: parsed });
        },
    });

    return (
        <form
            noValidate
            onSubmit={(e) => {
                e.preventDefault();
                e.stopPropagation();
                void form.handleSubmit();
            }}
            className="space-y-4"
        >
            <ActionWarningBanner action={action} />

            <form.Field name="reason">
                {(field) => {
                    const errs = toFieldErrors(field.state.meta.errors);
                    const invalid =
                        field.state.meta.isTouched && errs.length > 0;
                    return (
                        <Field data-invalid={invalid}>
                            <FieldLabel htmlFor="reason-input">
                                操作理由
                            </FieldLabel>
                            <Input
                                id="reason-input"
                                maxLength={240}
                                placeholder="填写工单号或变更原因，计入审计日志"
                                aria-invalid={invalid}
                                value={field.state.value}
                                onBlur={field.handleBlur}
                                onChange={(e) =>
                                    field.handleChange(e.target.value)
                                }
                            />
                            {invalid && <FieldError errors={errs} />}
                        </Field>
                    );
                }}
            </form.Field>

            <SubmissionErrorBanner message={errorMessage} />
            <DialogActionFooter
                action={action}
                busy={busy}
                onCancel={onCancel}
            />
        </form>
    );
}

export function NodeMutationDialog({
    selection,
    caIssuerEnabled,
    csrf,
    onClose,
}: {
    selection: Selection;
    caIssuerEnabled: boolean;
    csrf: string;
    onClose: () => void;
}) {
    const { action, node } = selection;
    const queryClient = useQueryClient();
    const replayRef = useRef({ body: "", key: "" });

    const mutation = useMutation({
        mutationFn: async (change: Mutation) => {
            const body = JSON.stringify(change);
            if (replayRef.current.body !== body) {
                replayRef.current = { body, key: crypto.randomUUID() };
            }
            return commit(change, node, csrf, replayRef.current.key);
        },
        onSuccess: async (receipt) => {
            toast.success(`${ACTION_TITLES[action]}成功`, {
                description: `${receipt.node_id} · 修订 ${receipt.revision}`,
            });
            await Promise.all([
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
            onClose();
        },
    });

    const errorMessage =
        mutation.error instanceof Error
            ? mutation.error.message
            : mutation.error
              ? "操作失败"
              : "";

    const sharedProps: InnerFormProps = {
        node,
        caIssuerEnabled,
        busy: mutation.isPending,
        errorMessage,
        onCancel: onClose,
        onSubmitMutation: async (change) => {
            await mutation.mutateAsync(change);
        },
    };

    return (
        <Dialog
            open
            onOpenChange={(open) => {
                if (!open && !mutation.isPending) onClose();
            }}
        >
            <DialogContent className="max-h-[92dvh] overflow-y-auto sm:max-w-xl">
                <DialogHeader>
                    <DialogTitle>{ACTION_TITLES[action]}</DialogTitle>
                    <DialogDescription>
                        {node ? (
                            <span className="inline-flex flex-wrap items-center gap-1.5">
                                <span>{node.name}</span>
                                <span>·</span>
                                <code className="font-mono text-xs">
                                    {node.node_id}
                                </code>
                                <span>/ 修订 {node.revision}</span>
                            </span>
                        ) : (
                            "新节点通过快照预检和人工审批后才会进入采集清单。"
                        )}
                    </DialogDescription>
                </DialogHeader>

                {action === Action.Create && (
                    <CreateNodeForm {...sharedProps} />
                )}
                {action === Action.Edit && <EditNodeForm {...sharedProps} />}
                {action === Action.Rotate && (
                    <RotateNodeForm {...sharedProps} />
                )}
                {action === Action.Approve && (
                    <ApproveNodeForm {...sharedProps} />
                )}
                {action === Action.Retire && (
                    <RetireNodeForm {...sharedProps} />
                )}
                {(action === Action.Delete ||
                    action === Action.Drain ||
                    action === Action.Resume) && (
                    <ReasonNodeForm {...sharedProps} action={action} />
                )}
            </DialogContent>
        </Dialog>
    );
}
