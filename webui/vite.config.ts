import { defineConfig } from "vite";
import { fileURLToPath } from "node:url";
import { tanstackStart } from "@tanstack/react-start/plugin/vite";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
    base: "/admin/ui/",
    build: {
        assetsInlineLimit: 0,
    },
    resolve: {
        alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) },
    },
    plugins: [
        tailwindcss(),
        tanstackStart({ spa: { enabled: true } }),
        react(),
    ],
});
