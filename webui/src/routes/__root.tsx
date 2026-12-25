import { useState } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
    createRootRoute,
    HeadContent,
    Outlet,
    Scripts,
} from "@tanstack/react-router";
import { MotionConfig } from "motion/react";
import { ThemeProvider } from "next-themes";
import { Toaster } from "@/components/ui/sonner";
import { TooltipProvider } from "@/components/ui/tooltip";
import favicon from "../assets/hitokoto-icon.svg?url";
import styles from "../styles.css?url";

function RootDocument() {
    const [queryClient] = useState(
        () =>
            new QueryClient({
                defaultOptions: {
                    queries: {
                        refetchOnWindowFocus: false,
                        staleTime: 10_000,
                    },
                },
            }),
    );

    return (
        <html lang="zh-Hans" suppressHydrationWarning>
            <head>
                <HeadContent />
            </head>
            <body>
                <ThemeProvider
                    attribute="class"
                    defaultTheme="system"
                    enableSystem
                    disableTransitionOnChange
                >
                    <QueryClientProvider client={queryClient}>
                        <MotionConfig reducedMotion="user">
                            <TooltipProvider delayDuration={250}>
                                <Outlet />
                                <Toaster position="top-right" richColors />
                            </TooltipProvider>
                        </MotionConfig>
                    </QueryClientProvider>
                </ThemeProvider>
                <Scripts />
            </body>
        </html>
    );
}

export const Route = createRootRoute({
    head: () => ({
        meta: [
            { charSet: "utf-8" },
            {
                name: "viewport",
                content: "width=device-width, initial-scale=1",
            },
            { title: "Moe · 节点管理" },
        ],
        links: [
            { rel: "icon", type: "image/svg+xml", href: favicon },
            { rel: "stylesheet", href: styles },
        ],
    }),
    component: RootDocument,
});
