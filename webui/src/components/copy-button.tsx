import { useState } from "react";
import { Check, Copy } from "lucide-react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import {
    Tooltip,
    TooltipContent,
    TooltipTrigger,
} from "@/components/ui/tooltip";

export function CopyButton({
    value,
    label = "复制",
    className,
}: {
    value: string;
    label?: string;
    className?: string;
}) {
    const [copied, setCopied] = useState(false);

    async function handleCopy() {
        try {
            await navigator.clipboard.writeText(value);
            setCopied(true);
            toast.success(`已复制${label}`);
            window.setTimeout(() => setCopied(false), 1500);
        } catch {
            toast.error("复制失败，请检查剪贴板权限");
        }
    }

    return (
        <Tooltip>
            <TooltipTrigger asChild>
                <Button
                    type="button"
                    variant="ghost"
                    size="icon-xs"
                    className={className}
                    aria-label={`复制${label}`}
                    onClick={() => void handleCopy()}
                >
                    {copied ? (
                        <Check className="size-3.5 text-[var(--status-active-fg)]" />
                    ) : (
                        <Copy className="size-3.5 text-muted-foreground" />
                    )}
                </Button>
            </TooltipTrigger>
            <TooltipContent>
                {copied ? "已复制" : `复制${label}`}
            </TooltipContent>
        </Tooltip>
    );
}
