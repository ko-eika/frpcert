# AGENTS.md — FrpCert 编码 agent 约定

> 本文件是 FrpCert 仓库内编码 agent 的唯一入口，**自包含**：不依赖仓库外的任何规范文档即可完成开发。
> 开发标准见 [`docs/STANDARDS.md`](docs/STANDARDS.md)；踩坑见 [`docs/PITFALLS.md`](docs/PITFALLS.md)；进度见 [`docs/PROGRESS.md`](docs/PROGRESS.md)；Git 规则见 [`CONTRIBUTING.md`](CONTRIBUTING.md)。

## 先读什么

| 要做什么 | 必读顺序 |
|---|---|
| 任何任务 | 本文件 → `docs/PROGRESS.md`（当前状态与未验证项） |
| 改功能 / 接口 / 数据模型 | `docs/PLAN.md` → `docs/STANDARDS.md` |
| 改前端 / 页面 / 样式 | `docs/STANDARDS.md` §4 → 本文件「前端」规则 |
| 构建 / 部署 / 发版 | `docs/DEPLOY.md` → `CONTRIBUTING.md` |
| 遇到怪问题 | `docs/PITFALLS.md` |

## 一句话

给 frpc 用的域名、证书与 HTTPS 代理管理面板：Rust（axum + SQLite/sqlx + instant-acme + rcgen）单二进制内嵌 Vue 3 / TypeScript / Naive UI 前端，单容器（`docker run --env-file`，不用 compose）。管理域名 → 自动签发 / 续签 Let's Encrypt 证书（DNS-01：阿里云云解析 / 腾讯云 DNSPod）→ 证书同步到阿里云 / 腾讯云 CDN、SLB、CLB → 生成 `frpc.toml` → `frpc verify` → 原子替换并守护 frpc（代理变化走 `frpc reload` 热重载）→ 可选内置 nginx 反代（HTTP 站点按域名 / 路径 + TCP stream 代理），frpc 与 nginx 都支持托管版本下载切换。

## 项目结构

```
frpcert/
├── Cargo.toml / Cargo.lock        # 根 crate（lib + bin frpcert + bin frpcert-spike）
├── src/                           # 后端：acme/ deploy/ api/ 与单文件模块
├── migrations/                    # 编号迁移 0001_init ~ 0006_nginx
├── tests/                         # 集成测试（api/certs/deploy/frpc/frpc_versions/nginx/nginx_versions）
├── web/                           # 前端（src/{api,stores,router,layouts,components,views}）
├── docs/                          # PLAN / PROGRESS / DEPLOY / STANDARDS / PITFALLS / archive
├── Dockerfile · deploy.sh · .dockerignore · .env.example
├── image/Dockerfile               # 轻量运行镜像（ubuntu:latest + 预编译二进制，evo 发布用；二进制不入库）
├── AGENTS.md · CONTRIBUTING.md · README.md
```

统一布局，不要新建 `server/`、`client/` 或 npm workspaces。

## 构建与测试（顺序有要求）

```bash
cd web && npm ci && npm run build && cd ..   # 必须先构建前端（rust-embed 嵌入 web/dist）
cargo test --all-targets --locked            # 当前 239 个测试
cargo clippy --all-targets --locked -- -D warnings   # 保持 0 告警
cargo fmt --all -- --check                   # 格式检查（已全量格式化）
cd web && npm run typecheck                  # vue-tsc（npm run build 已包含）
```

- 前端改完只需 `cd web && npm run build`（debug 二进制运行时从磁盘读 `web/dist`）；Rust 改完 `cargo build --bin frpcert`。
- 基线：Rust edition 2024 / 1.96+、Node 24+；无 Docker（本机 macOS arm64），frpc / nginx 行为测试用假脚本；`.cargo/config.toml` 用 rsproxy，npm 可用 `--registry=https://registry.npmmirror.com`。
- `cargo fmt --check` 与 `cargo clippy -D warnings` 均为 CI 门禁，提交前须保持全绿。

## 硬性规则

1. **前端（用户明确要求）**：布局用 flex / grid 自适应，宽屏撑满内容区（`.page-container`，`max-width: 1800px` + `clamp()`），不写固定窄宽或左右两栏；**不用原生 HTML 标签**，用 Naive UI 组件（`n-grid`/`n-gi`/`n-flex`/`n-card`/`n-text`/`n-code` 等），容器 / 文本 / 表格 / 按钮用 `<n-el>`（`tag="span"` / `tag="table"`）模拟，图标 `<svg>` 保留；颜色一律用 Naive 主题变量（`--n-text-color-*`、`--n-border-color`、`--n-primary-color` 等），不硬编码颜色；长说明挂 `InfoTip.vue`；页面按菜单一页一文件放 `views/`。
2. **配置归属（用户明确要求）**：能在「系统设置」改的配置一律放系统设置，**不加环境变量、不提供环境变量兜底**。环境变量只允许 7 项：`ADMIN_USER`、`ADMIN_PASSWORD`、`SESSION_SECRET`、`LISTEN_ADDR`、`DATA_DIR`、`BASE_PATH`（默认 `/frpcert`）、`TZ`。旧 `ALI_KEY` / `TENCENT_*` / `ACME_*` / `RENEW_*` / `CHECK_INTERVAL` / `FRPC_VERSION` / `FRP_DOWNLOAD_BASE` / `FRP_RELEASES_API` / `FRPC_BIN` 均已移除，不要再引入。
3. **密钥与脱敏**：绝不在仓库、日志、测试、事件、对话或文档写入真实密钥、私钥、`.env` 内容；测试只用假值。云凭证、frps token、Webhook 地址、`webServer.password` 只写不读（API 只返回是否已设置 / 来源），`Settings` / `Config` / 云客户端手写 `Debug` 脱敏；`ParsedFrpcConfig` 不派生 `Debug`；私钥 0600、`DATA_DIR` 0700；错误与事件不含证书 / 私钥 / token。
4. **热生效**：保存 `cloud.*` 后 `state.apply_cloud_settings(&settings)` 重建 `CertProvider` 与 `DefaultCloudDeployer`（已注入 Mock 不替换）；`renew.check_interval_secs` 变化后 `CertManager::notify_settings_changed()` 唤醒调度器。`Settings.ali_key` 等 `Option<String>`：`None` 未写、`Some("")` 明确清除；`Settings::save` 跳过 `None`。不改云 API 的设置变更不触发 frpc apply。
5. **证书与同步**：签发只经 `CertProvider` trait（`src/acme/mod.rs`），不自己实现 ACME、不伪造成功（无真实域名用 mock provider，并在文档标「未验证」）。多 DNS 通过 `DnsChallenge` trait + `DnsProviderKind::{Aliyun, Tencent}`，新服务商实现 trait 并注册到 `api::build_provider`，不改 `CertProvider` 签名。同步目标 kind 白名单 `aliyun_cdn` / `aliyun_slb` / `tencent_cdn` / `tencent_clb`，配置 `deny_unknown_fields`，只经 `CloudDeployer` trait，测试用本地 mock；删除域名级联删目标。
6. **自定义上传证书**（`cert_source=upload`）：上传必须过 PEM / 未过期 / SAN 覆盖 / 公私钥匹配校验；写文件前 `CertManager::wait_idle(domain)`；`trigger` / `issue_domain` / `needs_issue` 三处跳过自动续签；`renew` 返回 400；测试不放真实私钥。
7. **`frpc.toml` 反向解析**（`src/frpc_config.rs`）：白名单键 + 严格校验；`auth.token` 为 `<redacted>` / 空 / 缺失表示保留现有 token；受管 `web-<id>` 不一致只 warning 不写回；其余 `[[proxies]]` 经 `custom_proxies::plan_sync` 同步；响应与事件只给键名与 `+a ~u -r` 计数；`PUT /api/frpc/config` 需登录 + CSRF。
8. **自定义代理**（`src/custom_proxies.rs`）：`content` 存完整 `[[proxies]]` 块原文；名称 `[A-Za-z0-9_.-]{1,64}` 且不能是 `web-<数字>`；类型白名单 `tcp/udp/http/https/tcpmux/stcp/sudp/xtcp`；冲突与全局键拒绝；名称 / 域名 / 端口冲突返回 400/409；写操作需登录 + CSRF。
9. **frpc 守护**：必须先 `frpc verify` 再原子替换（保留 `frpc.toml.bak`），启动失败回滚；不要绕开 `src/frpc.rs` 的 actor。所有 frpc 从 `<DATA_DIR>/frpc/versions/<x.y.z>/frpc` 运行，无 `FRPC_BIN`；`frpc.version` 为空表示未选择（apply / 重启报错不下载）；热重载仅在「运行中 + 二进制未切换 + 通用配置段相同 + 已加载证书内容未变」时走 `frpc reload`，否则重启。
10. **内置 nginx**：配置只由结构化字段渲染（不接受整段原始配置）；写 `DATA_DIR/nginx/nginx.conf`（0600）保留 `.bak`；`apply()` 生成 → `nginx -t` → 原子替换 → **运行中发 SIGHUP 平滑重载**并校验新 worker → 失败回滚；只有首次启动 / 进程已退出 / 重载失败才 spawn；`stream {}` 必须有 `log_format`；nginx 不接触证书。托管版本：`data.tar` 支持 zst / xz / gz / 明文，`nginx -v` 严格核对，stream 判断只认独立 token `--with-stream`。
11. **Webhook 与事件**：Webhook 地址只写不读；按 URL 识别企业微信 / 钉钉 / 飞书，其余走通用 JSON；失败只记平台类型与分类原因，不记地址 / token；只通知 error 事件、签发成功、到期提醒；首次运行不回放历史事件；改通知 / 保留设置不触发 frpc apply。
12. **契约**：API / 数据库结构以 `docs/PLAN.md` §4 / §6 为准，以代码与测试为最终事实；可新增字段 / 端点，不改已有字段语义；前端只依赖 HTTP JSON 契约（`web/src/api/types.ts`）。SQL 必须 `&'static str` 或 `QueryBuilder`（sqlx 0.9）；迁移只追加编号文件。
13. **路由安全**：新增 `/api/*` 路由必须走 `Authed` 提取器（登录 + 非 GET 的 `X-CSRF-Token`）；不新增绕过校验的处理器；不把管理面板默认通过 frpc 暴露公网。
14. **测试与验证闭环**：完成前实际运行构建 / 测试 / clippy 并给出真实结果；无真实环境验证的路径标「未验证」。mock / 假脚本测试不得访问真实云网络或真实 GitHub。
15. **文档节奏**：里程碑或实质改动后更新 `docs/PROGRESS.md`（状态、证据、偏差、未验证项），计划变化改 `docs/PLAN.md`，新坑补 `docs/PITFALLS.md`。不把进度流水写进 README。
16. **Git 统一分支模型**（详见 `CONTRIBUTING.md`）：日常提交与预发布标签（`vX.Y.Z-alpha.N` / `-beta.N`）只在 `preview`，格式 `<type>(<scope>): <subject>`（标题以动词开头：`feat` 写「新增 …」、`fix` 写「修复 …」，正文分条列新增功能 / 修复问题，详见 `CONTRIBUTING.md` §2）；`master` 只在里程碑转正时接收**一条**发布提交（`git cherry-pick --no-commit <上一正式标签>..preview` 或 `git merge --squash preview`，格式：MINOR / MAJOR 里程碑用 `feat(vX.Y.Z): 新增 <本版本主要新增能力>`，仅修复的 PATCH 里程碑用 `fix(vX.Y.Z): 修复 <本版本主要修复问题>`）并打附注标签 `vX.Y.Z`；`master` 禁止 alpha / beta / rc 提交或标签、禁止零碎提交与 merge commit；转正后 `preview` 同步 `master`。版本级别（不兼容 → MAJOR；向后兼容新功能 → MINOR；仅修复 → PATCH）见 `CONTRIBUTING.md` §0；当前正式基线 `v0.2.0`（`master` 2 条发布提交：`v0.1.0` `d9e44f2`、`v0.2.0` 发布提交，均带附注标签；`preview` 已同步 `v0.2.0`）。不 push、不改写已发布历史、不改 remote。
17. **不默认暴露公网**；仓库本地提交即可，未经用户明确要求不 push。

## 文件导览

| 位置 | 内容 |
|---|---|
| `src/lib.rs` `main.rs` `config.rs` | 导出、`init_crypto()`、CLI（serve / hash-password / healthcheck）、启动 apply、优雅退出、7 项环境变量解析 |
| `src/auth.rs` `src/api/auth.rs` | argon2 哈希与 `{argon2}` / `{noop}` / 明文前缀解析、会话 Cookie 签名、CSRF、限速 |
| `src/db.rs` `migrations/` `src/events.rs` | SQLite 连接与 `sqlx::migrate!`、`now_iso` / `log_event`、事件保留清理 |
| `src/domains.rs` `settings.rs` | 域名校验与 CRUD、DNS 服务商、证书状态；设置读写与 `SettingsView`（脱敏、来源、掩码） |
| `src/frpc.rs` `frpc_config.rs` `custom_proxies.rs` `frpc_versions.rs` | 配置渲染（含 nginx 联动）、verify / 原子替换 / 回滚、actor 守护与热重载、`webServer.*`；反向解析；自定义代理；版本解析与多源回退下载安装 |
| `src/acme/` | `mod.rs`（trait / `DnsChallenge` / `DnsProviderKind`）、`alidns.rs`、`dnspod.rs`、`dns01.rs`（传播检查）、`certfile.rs`（落盘与上传校验）、`instant.rs` |
| `src/certs.rs` `src/deploy/` `src/tencent.rs` | `CertManager`（签发 / 续签 / 调度 / 到期提醒）；`CloudDeployer` 与阿里云 CDN·SLB / 腾讯云 CDN·CLB；TC3 客户端 |
| `src/nginx.rs` `nginx_versions.rs` `src/api/nginx.rs` | 内置 nginx 模型 / 校验 / 渲染 / actor（SIGHUP）/ 状态与日志；托管版本下载安装切换 |
| `src/notify.rs` | Webhook 识别、发送、游标、事件保留任务 |
| `src/api/` | `mod.rs`（`AppState`、router、`ApiError`、`Authed`、`build_provider`）、各资源处理器、`static_assets.rs`（内嵌 `web/dist` + SPA 回退） |
| `web/src/` | `api/http.ts`（CSRF / 401 / baseURL）、`api/types.ts`、`stores/auth.ts`、`router/index.ts`、`layouts/MainLayout.vue`、`components/`（`CertStatusTag` `FrpcVersionSelect` `NginxVersionSelect` `InfoTip`）、`views/`（`Dashboard` `Domains` `Frpc` `Nginx` `Settings` `Events` `Help`） |
| `tests/` | 集成测试与假 frpc / 假 nginx 脚本、zstd 夹具 |
| `deploy.sh` `Dockerfile` `.env.example` | 直接运行镜像（不用 compose）、镜像不预装 frpc、7 项环境变量示例 |
| `docs/` | PLAN / PROGRESS / DEPLOY / STANDARDS / PITFALLS / archive |

## 高频踩坑（详见 `docs/PITFALLS.md`）

- 先构建前端再 `cargo build` / 容器构建；debug 二进制运行时读磁盘 `web/dist`。
- 任何新建 reqwest 客户端前先 `crate::init_crypto()`。
- SQL 不能是 `format!()` 出来的 `&String`。
- `Result<Json<T>, JsonRejection>` 必须是处理器最后一个参数。
- **DNS-01 传播检查**按 NS 主机名分组并发、同组任一 IP 可见即可，不要改回要求全部 IP 应答。
- **nginx 配置变更**必须 SIGHUP 平滑重载，不能停进程重启（会切断经 nginx 反代的面板请求返回 502）。
- 浏览器 e2e：无头 Chrome `--no-sandbox`；Naive UI 下拉 / popconfirm 用 CDP 真实鼠标事件。
- 部署用 `docker run --env-file`（`deploy.sh`），不要 docker compose。

## 当前状态

不在此维护。看 `docs/PROGRESS.md`（当前版本、分支、测试结果、已知限制、下一步）。
