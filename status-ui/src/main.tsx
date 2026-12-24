import { StrictMode } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MotionConfig } from "motion/react";
import { ThemeProvider } from "next-themes";
import { createRoot } from "react-dom/client";
import { TooltipProvider } from "@/components/ui/tooltip";
import { App } from "./App";
import "./styles.css";

const queryClient = new QueryClient({
    defaultOptions: {
        queries: {
            staleTime: 5_000,
            refetchOnWindowFocus: false,
        },
    },
});

const container = document.getElementById("root");
if (container) {
    createRoot(container).render(
        <StrictMode>
            <ThemeProvider
                attribute="class"
                defaultTheme="system"
                enableSystem
                disableTransitionOnChange
            >
                <QueryClientProvider client={queryClient}>
                    <MotionConfig reducedMotion="user">
                        <TooltipProvider delayDuration={200}>
                            <App />
                        </TooltipProvider>
                    </MotionConfig>
                </QueryClientProvider>
            </ThemeProvider>
        </StrictMode>,
    );
}
