import { createRouter } from "@tanstack/react-router";
import { routeTree } from "./routeTree.gen";
export function getRouter() {
    return createRouter({
        routeTree,
        basepath: "/admin/ui",
        defaultPreload: "intent",
    });
}
declare module "@tanstack/react-router" {
    interface Register {
        router: ReturnType<typeof getRouter>;
    }
}
