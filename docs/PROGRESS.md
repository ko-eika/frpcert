# FrpCert 进度与交接

> 更新：2026-12-29（**v0.4.1 修复非 root 运行并发布 v0.4.0/v0.4.1**：v0.4.0 包含后端事件英文文案（迁移 `migrations/0007_event_message_en.sql` 新增 `events.message_en`，`log_event` 同时写中英文并覆盖登录 / 域名 / 证书 / 同步目标 / frpc / nginx / 设置 / 通知 / 清理全链路，前端日志页与首页在英文界面优先显示英文、为空回退中文）、`ApiError::code()` 统一大写 `UPPER_SNAKE_CASE` 与容器非 root 运行；v0.4.0 首次部署失败：宿主 `image/ca-certificates.crt`、`Shanghai` 权限为 0700 被 `COPY` 进镜像导致非 root 读不到 CA 而 panic，修复后又在 EVO 宿主内核对 UID 10000–10002 的容器进程调用 `socket()` 返回 EPERM 无法监听端口；v0.4.1 将镜像内这两个文件显式 `chmod 0644`、运行用户改为 `uid/gid 9999`（根与 `image/Dockerfile`、`deploy.sh` 的 chown 与 `--user` 同步），数据目录迁移为 `9999:9999`；`cargo test --all-targets --locked` 239 项通过、clippy 0 告警、fmt 通过、`cd web && npm run build` 通过；v0.4.0 与 v0.4.1 均已推送 master + 附注标签并部署 evo，容器 `healthy`、`/api/healthz` 返回 `0.4.1`、frpcert / frpc / nginx 进程均为 `9999`）。2026-12-29（**v0.3.2 帮助页国际化补齐**：`Help.vue` 脚本内 7 组静态数据（目录、五步上手、页面导览、证书状态、环境变量速查、FAQ、配置在哪改）改为 `computed` + `t()`，配置引导的模板字符串改为 `t(key, [args])` 插值，模板残留中文标点与 `<pre>` 代码块注释包 `$t`，`en.ts` 新增 136 条词条；本地实测英文界面帮助页**零中文残留**、中文界面文案与代码注释原样保留，`vue-tsc` / `npm run build` 通过）。2026-12-29（**v0.3.1 侧栏对齐 EikaBill 与移动端适配**：抽出 `web/src/components/AppSidebar.vue`（品牌 + 菜单 + 底部账号卡片与外观二级菜单 + 自定义色弹窗）与 `components/icons.ts`，`MainLayout.vue` 改为 grid 外壳；桌面侧栏 248px / 收起 64px 且收起态持久化 `fc-sidebar-collapsed`，`≤768px` 隐藏侧栏并以顶栏菜单按钮打开 `n-drawer` 抽屉导航、路由切换自动收起；域名相关抽屉 / 弹窗固定宽度改为 `min(Npx, 100vw)`，`vue-tsc` / `npm run build` 通过，本地实测桌面展开 / 收起 / 深色 / 英文与 390px 窄视口下首页、域名、设置、帮助页）。2026-12-29（**v0.3.0 外观与国际化对齐 EikaBill**：主题模式（浅色 / 深色 / 跟随系统）、8 组预设主题色 + 自定义 hex、`vue-i18n`（中文原文为键，`zh-CN` / `en` 共 790+ 词条）、顶栏用户菜单外观入口与自定义主题色弹窗、首屏内联脚本防闪烁；全量模板与脚本提示接入 `$t` / `t`，深色令牌与 `--fc-*` 变量双套输出；本地实测登录页、首页、域名、穿透服务、反代服务、系统设置、日志与帮助页的浅 / 深 / 英文 / 多主题色渲染）。2026-12-29（**v0.2.0 规范化与工程门禁**：`cargo fmt` 全量格式化并接入 CI 门禁（fmt + clippy `-D warnings`）；API 安全响应头（`X-Content-Type-Options: nosniff`、`X-Frame-Options: DENY`、`Referrer-Policy: no-referrer`）与集成测试；两处 Dockerfile 增加 `HEALTHCHECK`；前端主题 token 化（`web/src/theme.ts` + `style.css` 输出 `--fc-*` 变量，组件去掉硬编码色）、`unplugin-vue-components` 自动引入、`Domains` / `Settings` / `Frpc` / `Nginx` 大视图拆分为 `components/<domain>/` 子组件与共享 store（单文件 ≤624 行，`Help.vue` 内容除外）；版本 `0.2.0`，已在 evo 部署并推送 GitHub）。2026-12-29（README 重组为面向使用者的手册：简介、功能特性、快速开始、迁移、备份恢复、环境变量、故障排查、安全提示与开发摘要；计划 / 进度 / 状态从 README 移除，仅保留在文档区链接；端口重新分配：面板默认与生产监听 `8090 → 8100`，同机 EikaBill `3000 → 8101`，两者连续且 frpcert < ebill；代码默认值、`.env.example`、前端开发代理、帮助页与文档同步，evo `.env` 与内置 nginx 反代上游已更新）。2026-12-28（文档重整：验证流水归档，进度只保留当前状态 / 已完成 / 已知限制 / 下一步；同日早前：nginx 托管版本管理、下载源、菜单调整、反代服务页间距优化，多 DNS 服务商、云平台证书同步、内置 Nginx、云凭证与检查间隔迁入系统设置、frpc 热重载、DNS-01 传播检查修复与首次真实 Let's Encrypt 签发）。
>
> 配套文档：[PLAN.md](./PLAN.md)（计划与架构）、[STANDARDS.md](./STANDARDS.md)（开发标准）、[PITFALLS.md](./PITFALLS.md)（踩坑）、[DEPLOY.md](./DEPLOY.md)（部署手册）、[README.md](../README.md)（使用说明）、[CONTRIBUTING.md](../CONTRIBUTING.md)（Git 规范）。
>
> 历史详细记录：2026-12-27 ~ 12-28 验证流水见 [archive/PROGRESS-2026-12.md](./archive/PROGRESS-2026-12.md)；2026-12-26 及之前见 [archive/PROGRESS-2026-12-26-full.md](./archive/PROGRESS-2026-12-26-full.md)。

## 1. 当前状态

- **代码状态**：v1 功能 + 阶段二增强 + 阶段三（多 DNS 服务商、云平台证书同步、云凭证与检查间隔迁入系统设置）+ 环境变量整理（移除 `FRPC_VERSION` / `FRP_DOWNLOAD_BASE` / `FRP_RELEASES_API`，镜像不再预装 frpc）+ frpc 热重载 + Webhook 通知与事件保留 + 内置 Nginx（HTTP 站点 / TCP 端口代理）+ nginx 托管版本管理（下载源 / 下载安装 / 切换）+ 菜单顺序与名称调整；v0.4.0 新增后端事件英文文案（`events.message_en`）与错误码大写统一，v0.4.1 起容器以非 root（uid/gid 9999）运行，均已在 evo 验证。
- **验证结果（2026-12-29，v0.4.1）**：`cargo test --all-targets --locked` **239 passed / 0 failed**（150 单元 + 29 API 集成 + 8 证书 + 8 云同步/部署 + 15 frpc 行为 + 15 frpc 版本 + 10 nginx 行为 + 4 nginx 版本管理；新增 `message_en` 迁移 0007、事件英文文案全链路、错误码大写断言与前端英文事件回退）；`cargo clippy --all-targets --locked -- -D warnings` 0 告警；`cargo fmt --all -- --check` 通过；`cd web && npm run build`（含 `vue-tsc --noEmit`）通过；部署验证：`master` 已发布 `v0.4.0`（`d75cc14`）与 `v0.4.1`（修复 CA 权限与运行 UID），evo 容器 `healthy`、`Config.User=9999:9999`、`docker top` 中 frpcert / nginx / frpc 进程均为 uid 9999、`/api/healthz` → `{"status":"ok","version":"0.4.1"}`、`/frpcert/` 200（`assets/index-ll5Qq8YF.js`）、安全响应头生效、直连与 `https://app.koeika.cn/frpcert/` 均 200；**未验证**：旧事件 `message_en` 为空时英文界面回退中文仅由代码 / 单测覆盖（属预期行为），Webhook 正文仍为中文。
- **验证结果（2026-12-29，v0.3.2）**：`npm run typecheck` 与 `npm run build` 通过；本地启动后无头 Chrome 抓取英文界面 DOM：帮助页中文片段数 **0**（含目录、五步上手、配置引导、FAQ、代码块注释与路径占位符 `<domain>` / `<version>`），关键译文与 `{0}` 插值渲染正确；中文界面文案与 `<pre>` 注释原样显示、无键泄漏。**未验证**：后端写入事件表的中文文案（属服务端数据，英文界面仍显示中文）。
- **验证结果（2026-12-29，v0.3.1）**：`npm run typecheck` 与 `npm run build` 通过；本地启动后无头 Chrome / 浏览器实测：桌面侧栏展开与收起（64px 图标栏）、收起态与抽屉态底部用户面板（账号卡片 + 界面语言 / 主题模式 / 主题配色 + 退出）、菜单点击跳转（首页 → 穿透服务）、浅 / 深 / 英文 / 多主题色渲染；390px 窄视口下首页、域名管理、系统设置、帮助页无横向溢出，抽屉导航与外观子菜单正常。**未验证**：真机触摸交互与 iOS Safari 安全区（`100dvh` 已在布局使用）。
- **验证结果（2026-12-29，v0.3.0）**：`cd web && npm run typecheck`（`vue-tsc --noEmit`）通过；`npm run build` 通过；本地启动 `frpcert serve` 并用无头 Chrome 实际截图验证登录页与 7 个主页面在浅色 / 深色 / 跟随系统、森林绿 / 海洋蓝 / 紫罗兰 / 中国红、简体中文 / English 下的渲染；**未验证**：英文界面下后端事件文案与帮助页脚本内 FAQ / 引导数据仍回退中文，自定义颜色弹窗仅代码走查未逐色点选。
- **验证结果（2026-12-29，v0.2.0）**：`cargo test --all-targets --locked` **239 passed / 0 failed**（150 单元 + 29 API 集成 + 8 证书 + 8 云同步/部署 + 15 frpc 行为 + 15 frpc 版本 + 10 nginx 行为 + 4 nginx 版本管理，新增 `responses_include_security_headers`）；`cargo clippy --all-targets --locked -- -D warnings` 0 告警；`cargo fmt --all -- --check` 通过；`cd web && npm run build`（`vue-tsc --noEmit && vite build`）通过。GitHub Actions CI（`.github/workflows/ci.yml`）已包含前端 `typecheck` + `build`、`cargo fmt --check`、`cargo clippy --all-targets --locked -- -D warnings` 与 `cargo test --release --locked --all-targets`。
- **远端 CI（2026-12-29，GitHub Actions）**：`CI` 工作流（`.github/workflows/ci.yml`，push 到 `master` / `preview` 触发）已注册为 active；推送 `v0.2.0` 后仓库 Actions 页暂无运行记录，持续为空时需在 GitHub 仓库 Settings → Actions 确认启用。本地已用与工作流等价命令全部通过（见上）。
- **环境变量**：`.env` 只有 7 项——必需（`ADMIN_USER`、`ADMIN_PASSWORD`、`SESSION_SECRET`）+ 启动参数（`LISTEN_ADDR`、`DATA_DIR`、`BASE_PATH` 默认 `/frpcert`、`TZ`），顺序见 `.env.example`；其余配置全部在系统设置里，没有环境变量兜底。`frpc.version` 为空表示尚未选择版本，首次由用户在「穿透服务」页版本下拉里挑选并下载。
- **分支与提交**：`master` 现有 7 条正式发布提交——`v0.1.0`（`d9e44f2`：域名证书管理、云平台同步、frpc 与内置 Nginx 功能，含 MIT `LICENSE`、`.gitattributes`、CI 与 PR 模板）、`v0.2.0`（规范化与工程门禁，附注标签 `v0.2.0`，2026-12-29）、`v0.3.0`（外观与国际化对齐 EikaBill，附注标签 `v0.3.0`，2026-12-29）、`v0.3.1`（侧栏对齐与移动端适配，附注标签 `v0.3.1`，2026-12-29）、`v0.3.2`（帮助页国际化补齐，附注标签 `v0.3.2`，2026-12-29）、`v0.4.0`（事件英文文案 / 错误码大写 / 非 root 代码，附注标签 `v0.4.0`，2026-12-29）与 `v0.4.1`（修复非 root 下 CA 权限与运行 UID，附注标签 `v0.4.1`，2026-12-29）；`preview` 已同步至 `v0.4.1` 发布提交并推送 `origin`（`https://github.com/ko-eika/frpcert.git`，默认分支 `master`）。原 `v0.1.0` 之前的 22 条开发提交保留在本地备份分支 `dev/pre-normalization-2026-12`（未推送）；Git 规范见 [CONTRIBUTING.md](../CONTRIBUTING.md)，提交人统一为 `KOEIKA <eika.xiao@outlook.com>`。
- **线上状态（evo）**：`http://192.168.1.8:8100/frpcert/`，容器 `frpcert` healthy，运行 **v0.4.1**（2026-12-29 部署：`image/frpcert` 23,660,816 字节 musl 静态二进制、sha256 `ec5032555bd24bb560785e1e38b7a193340c558a39b468423d48479f104cab8f`，`/api/healthz` 返回 `{"status":"ok","version":"0.4.1"}`，安全响应头 `nosniff` / `X-Frame-Options: DENY` / `Referrer-Policy: no-referrer` 生效，`/frpcert/` 页面 200 且前端资源 `assets/index-ll5Qq8YF.js`，`frpcert --version` → 0.4.1；容器以 uid/gid `9999` 运行，`data/` 及 frpcert / frpc / nginx 进程均为 `9999`，`events` 已应用迁移 0007；部署前备份 `data.bak-20261229-v040.tar.gz`），frpc `0.72.1` 与内置 nginx 托管版本 `1.30.9` 运行中，经 `https://app.koeika.cn/frpcert/` 访问 200；细节见 §3。
- **发布方式（2026-12-28 统一）**：与 EikaBill 统一为「本机交叉编译 `x86_64-unknown-linux-musl` 静态二进制 + `image/Dockerfile` 轻量镜像」；`image/Dockerfile` 已入库（`image/.gitignore` 仅放行 Dockerfile 与自身），`deploy.sh` 仓库根优先用根 `Dockerfile`、部署目录用 `image/Dockerfile`；仓库根 `Dockerfile` 保留为标准源码构建备选。
- **真实签发（2026-12-27 19:44）**：evo 上用真实阿里云云解析 AK/SK 完成 `app.koeika.cn` 的 Let's Encrypt 生产环境 DNS-01 签发（TXT 自动增删、证书落盘、frpc 热重载新增代理成功）。**尚未验证**：续签（到期前调度器 / 手动续签）、腾讯云 DNSPod 真实流程、云平台证书同步（CDN/SLB/CDN/CLB 仍只有 Mock）、标准 `Dockerfile` 全量构建。

## 2. 已完成功能

| 模块 | 状态 | 关键位置 |
|---|---|---|
| 登录与会话（argon2id、HttpOnly 签名 Cookie、CSRF、限速） | ✅ | `src/auth.rs`、`src/api/auth.rs`、`web/src/views/Login.vue` |
| 域名管理：增删改、启停、附加 SAN、Host 改写、自定义代理名 `proxy_name`、DNS 服务商 `dns_provider` | ✅ | `src/domains.rs`、`src/api/domains.rs`、`web/src/views/Domains.vue`、`migrations/0004_domain_proxy_name.sql`、`0005_dns_provider_and_deploy_targets.sql` |
| 证书自动签发 / 续签（DNS-01；阿里云云解析与腾讯云 DNSPod，Mock 验证） | ✅ | `src/certs.rs`、`src/acme/*`（`DnsChallenge` trait、`alidns.rs`、`dnspod.rs`）、`src/tencent.rs`（TC3）、`tests/certs.rs`、`tests/deploy.rs` |
| 证书同步目标：阿里云 CDN / SLB、腾讯云 CDN / CLB（签发 / 续签 / 上传成功后自动同步 + 手动同步 + 结果回写，Mock 验证） | ✅ | `src/deploy/*`、`src/api/deploy.rs`、`web/src/views/Domains.vue`、`migrations/0005_dns_provider_and_deploy_targets.sql`、`tests/deploy.rs`、`tests/api.rs` |
| 自定义上传证书（PEM / 有效期 / SAN / 公私钥匹配，不自动续签） | ✅ | `src/acme/certfile.rs`、`PUT /api/domains/{id}/cert`、`migrations/0003_domain_cert_source.sql` |
| frpc 配置渲染 / verify / 原子替换 / 回滚 / 进程守护 / 热重载（代理变化走 `frpc reload`，其余重启） | ✅ | `src/frpc.rs`、`tests/frpc.rs` |
| 自定义代理（完整 `[[proxies]]` 块、冲突校验、CRUD） | ✅ | `src/custom_proxies.rs`、`src/api/frpc.rs`、`tests/api.rs`、`migrations/0002_custom_proxies.sql` |
| frpc 客户端配置（`loginFailExit`、`user`、`transport.*`、`log.*`） | ✅ | `src/settings.rs`、`src/frpc.rs`、`web/src/views/Frpc.vue` |
| `frpc.toml` 弹窗查看 / 编辑 / 反向解析同步 | ✅ | `src/frpc_config.rs`、`PUT /api/frpc/config`、`Frpc.vue` |
| frpc 版本管理（多源回退、SHA-256、`frpc -v` 核对、自动安装、界面配置下载源；无 frp 相关环境变量，首次不预装由面板挑选下载） | ✅ | `src/frpc_versions.rs`、`tests/frpc_versions.rs`、`FrpcVersionSelect.vue` |
| 穿透服务页「代理配置」：自动生成 + 自定义同一列表，标签与类型同排，启停同步域名记录 | ✅ | `web/src/views/Frpc.vue`、`PUT /api/domains/{id}/enabled` |
| 系统设置页：云平台 API 凭证（只写不读、保存后热生效）、启动配置（.env，只读）、ACME / 续签 / 检查间隔策略 | ✅ | `web/src/views/Settings.vue`、`src/settings.rs`、`src/api/settings.rs` |
| 日志列表（筛选、`before_id` 分页）、使用帮助页 | ✅ | `web/src/views/Events.vue`、`web/src/views/Help.vue` |
| Webhook 通知（企业微信 / 钉钉 / 飞书群机器人 + 通用 JSON，错误事件 / 签发成功 / 到期提醒；地址只写不读；测试通知接口）与事件保留清理（默认 90 天） | ✅（Mock 验证） | `src/notify.rs`、`src/events.rs`、`src/api/notify.rs`、`src/api/settings.rs`、`src/certs.rs`、`web/src/views/Settings.vue` |
| 内置 Nginx（可选开启，默认关闭）：HTTP 站点按域名 + 路径反代（去前缀 / WebSocket / Host 覆写）、TCP 端口代理（stream 模块）、`nginx -t` 校验 + 原子替换 + SIGHUP 平滑重载 + 失败回滚、进程守护与自动重启、nginx.conf 只读预览、三类日志 | ✅（本地假脚本行为测试 + evo 真实 nginx 验证） | `src/nginx.rs`、`src/api/nginx.rs`、`migrations/0006_nginx.sql`、`tests/nginx.rs`、`web/src/views/Nginx.vue` |
| nginx 托管版本与下载源：nginx.org 官方 Ubuntu 包目录（稳定版 / 主线版预设，可多条按序回退）、实时版本列表、下载 `.deb`（支持 `data.tar.zst` / `.xz` / `.gz` / `.tar`）解出二进制并用 `nginx -v` 核对版本后安装到 `<DATA_DIR>/nginx/versions/<版本>/nginx`、版本下拉切换 / 删除 / 系统 nginx 回退、内建 stream 模块判断（`nginx -V` 含独立 `--with-stream` 时不写 `load_module`）、切换失败自动回滚 | ✅（本地单测 + 集成测试 + evo 真实下载 / 切换 1.30.9 验证） | `src/nginx_versions.rs`、`src/api/nginx.rs`、`web/src/components/NginxVersionSelect.vue`、`tests/nginx_versions.rs` |
| 工程门禁与安全响应头（v0.2.0） | ✅ | `cargo fmt` / `clippy -D warnings` 纳入 CI；`src/api/mod.rs` 安全响应头中间件 + `tests/api.rs`；`Dockerfile` / `image/Dockerfile` HEALTHCHECK |
| 前端主题 token 与视图拆分（v0.2.0） | ✅ | `web/src/theme.ts`、`web/src/style.css`（`--fc-*` 变量）；`web/src/components/{domains,settings,frpc,nginx}/` 子组件与 `web/src/stores/{frpc,nginx}.ts`、`web/src/utils/format.ts`；`unplugin-vue-components` 自动引入（`web/vite.config.ts`） |
| 帮助页国际化补齐（v0.3.2） | ✅ | `web/src/views/Help.vue`（静态数据 `computed` + `t()`、引导插值、模板标点与代码注释 `$t`）；`web/src/i18n/en.ts`（新增 136 条） |
| 侧栏与移动端（v0.3.1） | ✅ | `web/src/components/AppSidebar.vue` + `components/icons.ts`（品牌 / 菜单 / 底部用户面板）；`web/src/layouts/MainLayout.vue`（grid 外壳、顶栏与内容滚动、移动端抽屉与自动收起）；`web/src/stores/app.ts`（`fc-sidebar-collapsed`）；`web/src/style.css` 全局用户面板样式；域名抽屉 / 弹窗窄屏宽度 |
| 外观与国际化（v0.3.0） | ✅ | `web/src/theme.ts`（8 组主题色 + 自定义色、浅 / 深中性色、`themeOverridesFor` / `cssVarsFor`）；`web/src/stores/app.ts`（`fc-theme-mode` / `fc-theme-color` / `fc-locale`）；`web/src/i18n/{index,zh-CN,en}.ts`（`vue-i18n`，中文原文为键）；`web/src/layouts/MainLayout.vue` 用户菜单外观入口、`web/index.html` 首屏防闪烁 |
| 子路径部署 `BASE_PATH` | ✅ | `src/config.rs`、`src/api/mod.rs` |
| 部署：直接运行镜像（`deploy.sh`，不用 docker compose） | ✅ | `deploy.sh`、`Dockerfile`、[DEPLOY.md](./DEPLOY.md) |

## 3. 部署现状（evo）

| 项 | 值 |
|---|---|
| 宿主机 | evo `192.168.1.8`，面板 `http://192.168.1.8:8100/frpcert/` |
| 部署目录 | `/vol1/1000/docker/frpcert`：`image/`（构建上下文）、`data/`（持久化数据）、`.env`（0600）、`deploy.sh`（构建 + `docker run --env-file` 启动；原 `docker-compose.yml` 已移除） |
| 镜像 | `frpcert:latest`（基于宿主已有的 `ubuntu:latest`，含 `frpcert` 二进制、CA 证书、时区文件、`nginx` + `libnginx-mod-stream`；不预装 frpc，`ENTRYPOINT ["/usr/local/bin/frpcert"]` `CMD ["serve"]`） |
| 当前版本 | **v0.4.1**（2026-12-29 部署：`image/frpcert` 为 23,660,816 字节 musl 静态二进制；`/api/healthz` → `{"status":"ok","version":"0.4.1"}`，`/frpcert/` 200 且前端资源 `assets/index-ll5Qq8YF.js`，安全响应头生效；`deploy.sh` 成功后容器 healthy，`frpcert 0.4.1`；容器与数据目录属主均为 `9999:9999`） |
| 运行方式 | `docker run` 直接启动（`--network host`，`./data:/data`，健康检查 `frpcert healthcheck`），不使用 docker compose |
| 运行时数据 | `data/app.db`、`data/certs/`、`data/acme/account-{staging,prod}.json`、`data/frpc.toml(.bak)`、`data/frpc/versions/`、`data/nginx/nginx.conf(.bak)`、`data/nginx/logs/`、`data/nginx/tmp/`、`data/nginx/versions/<x.y.z>/nginx`（托管 nginx 版本） |
| 内置 nginx | 已启用，当前使用**托管版本 nginx 1.30.9**（`/data/nginx/versions/1.30.9/nginx`，从 nginx.org 官方包下载）：HTTP `127.0.0.1:8443`（frpc 的 `https2http` 后端，站点 `app.koeika.cn`：`/frpcert` → `http://127.0.0.1:8100`、`/ebill` → `http://127.0.0.1:8101`），TCP `0.0.0.0:8389` → `192.168.1.5:3389`（`EVO-WIN-RDP`）；`nginx.conf` 无 `load_module`（官方包内建 stream）。旧独立 `nginx` 容器已停止（`restart=no`），配置目录 `/vol1/1000/docker/nginx` 保留；系统自带 nginx 1.28.3 仍在镜像内可随时在版本下拉切回 |
| 面板内数据 | 2 个域名：`www.koeika.cn`（代理名 `evo`，自定义上传证书）、`app.koeika.cn`（代理名 `web-2`，阿里云云解析自动签发，Let's Encrypt 生产证书有效期至 2027-03-27）；另 4 个自定义代理（`evo.ssh` / `evo.sni` / `evo.terraria` / `evo.mc`），合计 6 个代理写入 `/data/frpc.toml` |

**2026-12-27 清理内容**：删除 evo 上不再需要的源码副本 `/vol1/1000/docker/frpcert/app/`；删除 `image/frpcert.bak-*` 历史二进制（5 个）；删除 `frpcert:prev-*` 旧镜像标签（5 个）；删除 `/tmp` 下部署临时日志与临时 cookie 文件；同步移除远端 `docker-compose.yml` 中关于 `./app` 的过时注释。清理后 `image/` 约 37MB、`data/` 约 33MB。

## 4. 已知限制 / 待确认

1. **真实 API 验证进度**：阿里云云解析 DNS-01 的**真实生产签发**已跑通（`app.koeika.cn`，2026-12-27）；**尚未验证**：续签（到期前调度器 / 手动续签）、腾讯云 DNSPod 真实流程、云平台证书同步（阿里云 CDN/SLB、腾讯云 CDN/CLB，仍只有本地 Mock 服务测试；`app.koeika.cn` 的阿里云 CDN 目标实测返回 `InvalidDomain.NotFound：The domain [app.koeika.cn] does not belong to you.`，需确认该域名是否已添加到当前阿里云账号的 CDN）。
2. **云平台凭证**：阿里云 AK/SK 已配置在 evo 系统设置（只写不读，面板不显示）；腾讯云尚未配置。`app.koeika.cn` 实际签发时 DNS 记录在阿里云权威节点上约 1 分 45 秒后才在本地查询中全部变为新值（旧值 TTL 600 残留），期间界面显示「签发中」属正常。
3. **旧 frpc 收尾**：2026-12-27 17:13 复查：evo 的 `docker ps -a` 与主机进程里已无旧 frpc（仅 `frpcert` 容器及其子进程 `/data/frpc/versions/0.72.1/frpc`）；面板内代理均由 FrpCert 管理。旧配置目录 `/vol1/1000/docker/frpc`（`data/frpc.toml`、`data/frps.toml`、`docker-compose.yml`、`Dockerfile`、`install_frpc.sh`）仍在，是否归档/删除待用户确认。
4. **frpc 版本**：托管版本为 `0.72.1`（由面板下载安装）；镜像不再预置任何 frpc 版本。若清空数据库或全新部署，首次启动需要到「穿透服务」页版本下拉里挑选版本并「安装并使用」（或选好后应用/重启自动下载安装）；此时 `apply` 会提示「尚未选择 frpc 版本」。
5. **热重载范围**：仅代理 / 域名增删改走 `frpc reload`（不重启进程）；客户端通用配置（frps 地址 / token / transport / log 等）变化、证书内容变化（续签 / 重新上传，需要 `https2http` 插件重新加载证书）、切换 frpc 版本仍会重启 frpc（短暂断流）。热重载依赖 `frpc.toml` 中自动生成的 `webServer.*`（仅 127.0.0.1，端口存 `frpc.admin_port`，密码由 `SESSION_SECRET` 派生）；若 `SESSION_SECRET` 变更，下次重启后新密码才生效（重启前 `reload` 会失败并自动回退为重启）。
6. **内置 Nginx 迁移说明**：旧独立 `nginx` 容器的 `sni.conf` 实际只监听 `8443` 并默认转发到 `192.168.1.5:3389`（HTTP 一直由 frpc 直连 `127.0.0.1:80`，`conf.d` 只有默认站点备份）。已迁移为：启用内置 nginx、两个域名站点 `/ → http://127.0.0.1:80`、TCP 代理 `rdp` `0.0.0.0:8443 → 192.168.1.5:3389`。**回滚**：先在「反代服务」停用 nginx（或 `PUT /api/nginx/enabled {enabled:false}`，frpc 会恢复两域名直连 `127.0.0.1:80`），再 `docker update --restart=always nginx && docker start nginx` 恢复旧容器。若 RDP 主机不是 `192.168.1.5`，在页面改 `rdp` 的上游即可（旧配置里的 `vnc` / `terraria` / `minecraft` upstream 未迁移）。另注意 8443 现在由 `frpcert` 容器内 nginx 监听（host 网络），不要再同时启动旧 `nginx` 容器。
7. **标准 `Dockerfile` 未在 Docker 环境完整构建**：evo 使用本机 macOS 交叉编译 `x86_64-unknown-linux-musl` 二进制 + 轻量 `image/Dockerfile`（`FROM ubuntu:latest`），该方案已验证可运行。
8. **未验证项（近期）**：未在浏览器里实际点击「选用」切换 nginx 版本（通过 API 切换验证）；未实际下载主线版或 arm64 包；`xz` / `gz` 压缩的真实包只由单测合成包覆盖，真实包只验证了 zst。
9. **事件文案英文（v0.4.0 起）**：`events` 新增 `message_en`（迁移 `0007_event_message_en.sql`，已有库首次启动自动加列）；旧事件 `message_en` 为空时英文界面回退显示中文原文，Webhook 推送正文 / 标题仍为中文；`message` 中文原文继续保留（日志去重与兼容）。

## 5. 下一步计划

按优先级（与 PLAN §9 一致）：

1. 继续验证 `app.koeika.cn` 的 HTTPS 端到端访问与手动续签；如需验证腾讯云 DNSPod，在系统设置填腾讯云凭证并用托管在 DNSPod 的测试域名跑一次。
2. 在测试域名上新增同步目标（阿里云 CDN / SLB、腾讯云 CDN / CLB），验证签发 / 续签 / 上传后自动同步、失败提示与手动同步（目前仅 Mock 验证）。
3. 确认后清理/归档旧 frpc 配置目录 `/vol1/1000/docker/frpc`（旧进程与容器已停用，仅剩旧配置备份）。
4. 工程规范化：已完成（v0.2.0）——rustfmt 全量格式化、CI 增加 fmt / clippy 门禁、安全响应头与测试、HEALTHCHECK、前端主题 token 与视图拆分；v0.4.0 / v0.4.1 补齐后端事件英文文案、错误码大写统一与容器非 root 运行（uid/gid 9999）。后续可选：`FrpcVersionSelect.vue` / `NginxVersionSelect.vue`（约 1100 行）与 `Help.vue`（内容页）进一步拆分，以及把剩余手动 Naive 组件 import 改为完全依赖自动引入。
5. 可选增强：更多 DNS 服务商与同步目标类型、真实群机器人 Webhook 验证。

## 6. 常见坑与约定

只保留最常用摘要，完整列表见 [PITFALLS.md](./PITFALLS.md)：

- 构建顺序：先 `cd web && npm run build`，再 `cargo build`（后端用 `rust-embed` 嵌入 `web/dist`）；debug 二进制运行时从磁盘读 `web/dist`，前端改完不必重编 Rust。
- 所有 frpc 从 `<DATA_DIR>/frpc/versions/<x.y.z>/frpc` 运行，无 `FRPC_BIN` 与 frp 相关环境变量；`frpc.version` 为空表示尚未选择版本。
- SQL 必须为 `&'static str` 或 `QueryBuilder`（sqlx 0.9 限制）。
- 新增路由需登录 + CSRF；任何响应 / 事件 / 日志不得回显 token 或私钥。
- 下载 frpc / 创建 reqwest 客户端前必须 `crate::init_crypto()` 安装 ring provider。

## 7. 交接 / 复验命令

```bash
# 在仓库根目录（frpcert）
cd web && npm run build && cd ..          # 前端类型检查 + 构建
cargo test --all-targets --locked         # 239 个测试
cargo clippy --all-targets --locked -- -D warnings   # 0 告警
cargo fmt --all -- --check                # 格式检查

# 交叉编译 Linux 二进制（macOS → x86_64-unknown-linux-musl），见 DEPLOY.md
# 部署到 evo 后：
curl -fsS http://192.168.1.8:8100/api/healthz
ssh/MeatShell: docker ps --filter name=frpcert; /vol1/1000/docker/frpcert/deploy.sh（重建容器；顺序固定）
```

本地数据目录 `data/` 属于开发测试数据，已被 `.gitignore` 忽略；不要把 `.env`、`data/`、私钥提交到 git。
