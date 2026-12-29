# syntax=docker/dockerfile:1

# ── 阶段 1：构建前端（Vue3 + Vite + Naive UI）────────────────────────
FROM node:24-alpine AS web
WORKDIR /build/web
ARG NPM_REGISTRY=https://registry.npmmirror.com
COPY web/package.json web/package-lock.json ./
RUN npm ci --registry=${NPM_REGISTRY}
COPY web/ ./
RUN npm run build

# ── 阶段 2：编译 Rust 后端 ───────────────────────────────────────────
FROM rust:1-bookworm AS builder
WORKDIR /build

# ring 需要 C 编译器（rust 镜像自带 gcc）
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates \
 && rm -rf /var/lib/apt/lists/*

# .cargo/config.toml 里配了 rsproxy 镜像；Cargo.lock 锁定依赖版本
COPY Cargo.toml Cargo.lock ./
COPY .cargo ./.cargo
COPY src ./src
COPY migrations ./migrations
COPY --from=web /build/web/dist ./web/dist

RUN cargo build --release --locked --bin frpcert

# ── 阶段 3：运行镜像 ─────────────────────────────────────────────────
# 不再内置 frpc：首次使用请在「服务管理」页挑选合适版本并下载（SHA-256 校验 + frpc -v 核对）。
# 内置 nginx（可选功能，默认关闭）：需要 nginx 与 stream 动态模块（libnginx-mod-stream）支持 TCP 端口代理。
FROM debian:bookworm-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates tzdata nginx libnginx-mod-stream \
 && rm -rf /var/lib/apt/lists/* \
 && mkdir -p /data \
 && groupadd --gid 9999 frpcert \
 && useradd --uid 9999 --gid 9999 --create-home --home-dir /home/frpcert --shell /usr/sbin/nologin frpcert \
 && chown -R 9999:9999 /data

COPY --from=builder /build/target/release/frpcert /usr/local/bin/frpcert

EXPOSE 8100
VOLUME ["/data"]
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD ["/usr/local/bin/frpcert", "healthcheck"]

# 非 root 运行（uid/gid 9999）。宿主机挂载的 ./data 需属于 9999（首次可执行：
# docker run --rm -v "$(pwd)/data:/data" --entrypoint chown <镜像> -R 9999:9999 /data）。
USER 9999:9999
ENTRYPOINT ["/usr/local/bin/frpcert"]
CMD ["serve"]
