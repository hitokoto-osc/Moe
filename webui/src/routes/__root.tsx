import {
    HeadContent,
    Scripts,
    createRootRoute,
    Outlet,
} from "@tanstack/react-router";
import styles from "../styles.css?url";
export const Route = createRootRoute({
    head: () => ({
        meta: [
            { charSet: "utf-8" },
            {
                name: "viewport",
                content: "width=device-width, initial-scale=1",
            },
            { title: "Moe Next · 节点管理" },
        ],
        links: [{ rel: "stylesheet", href: styles }],
    }),
    component: () => (
        <html lang="zh-Hans">
            <head>
                <HeadContent />
            </head>
            <body>
                <Outlet />
                <Scripts />
            </body>
        </html>
    ),
});
