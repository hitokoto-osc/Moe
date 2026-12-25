# syntax=docker/dockerfile:1
FROM node:24-trixie-slim AS pnpm
RUN npm install --global pnpm@10.34.10

FROM pnpm AS admin
WORKDIR /src/webui
COPY webui/package.json webui/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY webui/ ./
# Keep Vite's preview listener and the prerender fetch on the same loopback address.
RUN NODE_OPTIONS=--dns-result-order=ipv4first pnpm run build

FROM pnpm AS status
WORKDIR /src/status-ui
COPY status-ui/package.json status-ui/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY status-ui/ ./
RUN pnpm run build

FROM rust:1.100.1-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY entity/ entity/
COPY migration/ migration/
COPY crates/ crates/
COPY --from=admin /src/webui/dist/client/ webui/dist/client/
COPY --from=status /src/status-ui/dist/ status-ui/dist/
RUN cargo build --release --locked --bin moe

FROM debian:trixie-slim
LABEL org.opencontainers.image.source="https://github.com/hitokoto-osc/Moe"
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --gid 10001 moe \
    && useradd --no-create-home --home-dir /data --uid 10001 --gid 10001 moe \
    && install -d -o 10001 -g 10001 /data
COPY --from=build /src/target/release/moe /usr/local/bin/moe
RUN ln -s /usr/local/bin/moe /usr/local/bin/moe-next
WORKDIR /data
USER 10001:10001
VOLUME ["/data"]
EXPOSE 8080 8081
HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
    CMD curl --fail --silent --show-error http://127.0.0.1:8080/healthz || exit 1
ENTRYPOINT ["/usr/local/bin/moe"]
