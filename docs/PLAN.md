# FrpCert 项目计划

> 更新：2026-12-27（重整版；同日补充多 DNS 服务商与云平台证书同步）。原始规划稿归档在 [archive/PLAN-2026-12-24-original.md](./archive/PLAN-2026-12-24-original.md)。
> 当前实际进度与验证证据见 [PROGRESS.md](./PROGRESS.md)；部署与发版步骤见 [DEPLOY.md](./DEPLOY.md)。

## 1. 目标与非目标

**一句话**：给 frpc 用的域名、证书与 HTTPS 代理管理面板——在页面上添加域名和后端地址，自动申请 / 续签 Let's Encrypt 证书（DNS-01，阿里云云解析或腾讯云 DNSPod），证书更新后自动同步到阿里云 / 腾讯云 CDN、SLB、CLB，自动生成 `frpc.toml` 并守护 frpc。

### 目标

1. 单管理员登录的管理面板（内网使用，不默认暴露公网）。
2. 域名管理：主域名 + 附加 SAN（含泛域名）、后端 `localAddr`、可选 Host 改写、可选自定义 frpc 代理名称（默认 `web-<id>`）、DNS 服务商（阿里云云解析 / 腾讯云 DNSPod）。
3. 证书两种来源：Let's Encrypt 自动签发 / 续签（所选 DNS 服务商的 DNS-01）；或自定义上传（校验 PEM、有效期、SAN 覆盖、公私钥匹配，不自动续签）。
4. 证书同步目标：按域名配置多个部署目标（`aliyun_cdn`、`aliyun_slb`、`tencent_cdn`、`tencent_clb`），签发 / 续签 / 上传成功后自动上传并绑定证书，写回同步状态与事件，可手动触发同步。
5. 自动生成 `frpc.toml`：`frpc verify` 校验 → 原子替换（保留 `.bak`）→ 仅代理变化时 `frpc reload` 热重载、客户端通用配置或证书内容变化时重启 frpc；失败回滚、进程意外退出按退避重启。
6. 自定义代理：用完整 `[[proxies]]` TOML 块配置域名代理之外的类型（`tcp` / `udp` / `tcpmux` / `https` + `https2http` 自带证书等），与受管代理统一渲染、统一冲突校验。
7. frpc 版本管理：支持任意 `x.y.z`，下载走多源按序回退 + SHA-256 校验 + `frpc -v` 核对 + 原子安装。
8. 单容器部署（`network_mode: host`），数据统一放在 `/data`。

### 非目标（当前阶段不做）

- 多用户 / RBAC / 多租户。
- 阿里云云解析、腾讯云 DNSPod 之外的 DNS 服务商（`DnsChallenge` trait 与 `DnsProviderKind` 已抽象，后续可扩展）。
- 阿里云 CDN/SLB、腾讯云 CDN/CLB 之外的证书同步平台；不推送到云厂商「证书中心 / 证书管理」托管列表，不面向 nginx / OSS。
- 管理 frps、流量统计。
- 把管理页默认暴露到公网。
- 从零实现 ACME 协议。

## 2. 已确定的技术方案

| 项 | 选择 |
|---|---|
| 后端 | Rust（edition 2024）：axum 0.8 + SQLite / sqlx 0.9 + instant-acme 0.8 + rcgen + rustls（ring） |
| 证书路径 | B1：`instant-acme` + 多 DNS 服务商 DNS-01：`DnsChallenge` trait（`src/acme/mod.rs`）+ 阿里云云解析（`src/acme/alidns.rs`）+ 腾讯云 DNSPod（`src/acme/dnspod.rs`，基于 `src/tencent.rs` 的 TC3-HMAC-SHA256 客户端）+ DNS-01 传播检查（`src/acme/dns01.rs`） |
| 证书同步 | `CloudDeployer` trait（`src/deploy/mod.rs`）+ `DeployManager`（结果写回 `deploy_targets` 并记事件，同步失败不影响本地证书与 frpc）；阿里云 RPC 客户端（`src/deploy/aliyun.rs`）、腾讯云 TC3 客户端（`src/deploy/tencent.rs`）；目标类型 `aliyun_cdn` / `aliyun_slb` / `tencent_cdn` / `tencent_clb` |
| 前端 | Vue 3 + Vite + TypeScript + Naive UI + Vue Router + Pinia + Axios；产物 `web/dist` 由 `rust-embed` 嵌入二进制 |
| 部署 | 单容器 `frpcert`，`network_mode: host`，`./data:/data`，默认监听 `0.0.0.0:8100`，支持 `BASE_PATH` 子路径部署 |
| frpc | 从托管目录 `<DATA_DIR>/frpc/versions/<x.y.z>/frpc` 运行（无 `FRPC_BIN`）；首次启动不预装也不自动下载任何版本，需在「穿透服务」页版本下拉里挑选并下载（选中未安装版本后 apply / 重启会自动下载安装）；`frpc.toml` 内置 127.0.0.1 的 `webServer.*` 供 `frpc reload` 热重载，密码由 `SESSION_SECRET` 派生 |
| nginx | 可选内置、默认关闭；系统 apt 版 nginx（`nginx` + `libnginx-mod-stream`）或从 nginx.org Ubuntu 包目录托管下载的版本（`<DATA_DIR>/nginx/versions/<x.y.z>/nginx`，界面可配多条下载源，官方包内建 stream 时自动免 `load_module`，切换失败回滚） |
| 数据 | SQLite `app.db` + `certs/<domain>/` + `acme/` + `frpc.toml`(.bak) + `nginx/nginx.conf`(.bak) + `frpc/versions/` + `nginx/versions/`，全部在 `/data` |

## 3. 总体架构

```
┌──────────────── 单个容器：frpcert（network_mode: host）────────────────┐
│  Rust 后端 + 内嵌 Vue3 前端（rust-embed）          :8100               │
│  ├─ 管理 UI / REST API（登录、CSRF）                                   │
│  ├─ SQLite（/data/app.db）：settings / domains / custom_proxies / events│
│  ├─ 证书管理器 CertManager（/data/certs/<domain>/）                    │
│  │    ├─ Let's Encrypt DNS-01（阿里云云解析 / 腾讯云 DNSPod）           │
│  │    └─ 自定义上传证书校验                                             │
│  ├─ 证书同步 DeployManager：阿里云 CDN/SLB、腾讯云 CDN/CLB              │
│  ├─ 调度器（每 12h 检查，剩余天数 ≤ 阈值自动续签）                       │
│  ├─ frpc 配置渲染（/data/frpc.toml）                                   │
│  ├─ frpc 版本管理（/data/frpc/versions/<x.y.z>/frpc）                   │
│  └─ frpc 进程守护：生成 → verify → 原子替换 → 重启 → 失败回滚           │
└───────────────────────────────┬────────────────────────────────────────┘
                                │ /data 持久化目录
          app.db · frpc.toml(.bak) · certs/ · acme/ · frpc/versions/
```

运行约束：

- `network_mode: host`：frpc 需要访问宿主机 `127.0.0.1:<port>` 上的后端服务；管理页由宿主机防火墙限制为内网访问。
- frps 在阿里云 ECS（`vhostHTTPSPort = 443`），域名 A 记录指向 frps。
- 管理页不通过 frpc 暴露到公网；远程访问走 VPN 或另行反向代理。

## 4. 数据模型（SQLite）

迁移文件按序执行：`migrations/0001_init.sql` → `0002_custom_proxies.sql` → `0003_domain_cert_source.sql` → `0004_domain_proxy_name.sql` → `0005_dns_provider_and_deploy_targets.sql` → `0006_nginx.sql` → `0007_event_message_en.sql`。

| 表 | 主要列 / 键 | 说明 |
|---|---|---|
| `settings` | `key` PK, `value` | `frps.server_addr` / `server_port` / `auth_token`（只写不读）/ `login_fail_exit`；`acme.email` / `acme.staging`；`renew.days_before`；`frpc.version`、`frpc.user`、`frpc.transport.*`、`frpc.log.*`；`frpc.download_bases`、`frpc.releases_apis`；内部键 `frpc.last_apply`（不进入 SettingsView） |
| `domains` | `id`, `domain`, `extra_domains`, `proxy_name`, `local_addr`, `host_header_rewrite`, `dns_provider`, `enabled`, `cert_source`, 证书解析缓存字段, `created_at`, `updated_at` | `cert_source`：`acme`（自动签发）/ `upload`（自定义上传、不自动续签）；`proxy_name` 空串表示默认 `web-<id>`；`dns_provider`：`aliyun`（默认）/ `tencent`，只在 `cert_source=acme` 时用于 DNS-01 |
| `deploy_targets` | `id`, `domain_id`, `kind`, `name`, `enabled`, `config`(JSON), `last_status`, `last_error`, `last_sync_at`, `created_at`, `updated_at` | 每个域名可配多个同步目标；`kind` ∈ `aliyun_cdn`（`{domain}`）/ `aliyun_slb`（`{region_id, load_balancer_id, listener_port}`）/ `tencent_cdn`（`{domain}`）/ `tencent_clb`（`{region, load_balancer_id, listener_id}`）；`last_status` ∈ `pending/ok/error`；删除域名时级联删除 |
| `custom_proxies` | `id`, `name` UNIQUE, `enabled`, `content`, `created_at`, `updated_at` | `content` 为完整 `[[proxies]]` TOML 块原文（保留注释）；无外键，靠冲突校验保证唯一 |
| `events` | `id`, `domain_id`, `level`, `message`, `message_en`, `created_at` | 时间统一 UTC ISO8601 秒精度；`message_en` 为英文文案（空则前端回退 `message`）；`GET /api/events?before_id=` 游标分页 |
| `nginx_sites` / `nginx_streams` | `id`, `domain` / `name`, 路径与前缀规则 / 监听地址与上游, `enabled`, 时间戳 | 迁移 `0006_nginx.sql`；内置 nginx 的 HTTP 站点与 TCP stream 代理；站点域名必须存在于 `domains`，改名同步、删除域名级联删除 |

## 5. 核心流程

### 5.1 域名与代理命名

- 域名校验：主域名必填、`extra_domains` 逗号分隔可含 `*.example.com`；`local_addr` 为 `host:port`；`host_header_rewrite` 可选。
- 生效代理名：`proxy_name` 非空用之，否则 `web-<id>`；规则 `[A-Za-z0-9_.-]{1,64}`，保留 `web-<数字>` 给自定义代理禁用；不可与其它域名或自定义代理重名。
- `PUT /api/domains/{id}/enabled` 只切换启用状态并触发重新应用，与「代理配置」卡片里的启用 / 停用按钮同步。

### 5.2 证书

- 自动签发（`cert_source=acme`）：`CertManager` 按域名互斥签发，写 `<DATA_DIR>/certs/<domain>/{fullchain,cert,chain,privkey}.pem`（目录 0700、私钥 0600）；DNS-01 按域名的 `dns_provider` 选 DNS 客户端（`aliyun` 云解析 / `tencent` DNSPod）；成功后更新证书信息、触发 frpc apply，并自动同步到该域名所有启用的同步目标；失败保留旧证书并写 `last_error` 与事件；调度器定期检查 `days_left ≤ renew_days` 自动续签。
- 自定义上传（`cert_source=upload`）：`prepare_uploaded_cert` 校验 PEM / 未过期 / SAN 覆盖主域名与附加域名 / 公私钥匹配（PKCS#8、PKCS#1、SEC1）；写文件前 `wait_idle(domain)` 避免与在途签发竞争；不自动续签，续签接口返回 400；可切回 `acme`；上传成功后同样自动同步到启用的同步目标。
- 签发只经 `CertProvider` trait（`src/acme/mod.rs`）；DNS 记录增删只经 `DnsChallenge` trait（`src/acme/mod.rs`）。

### 5.3 frpc 配置与守护

- `render_config(settings, domains, custom_proxies, data_dir)`：只包含「已启用且有 `fullchain.pem` + `privkey.pem`」的域名代理，后追加启用的自定义代理原文；字符串做 TOML 转义；未就绪域名写入 `skipped` 提示。
- `FrpcManager` actor 串行处理：渲染 → 写 `frpc.toml.tmp` → `frpc verify` → 备份 `.bak` → rename 替换；
  - 渲染时自动生成 `webServer.*`（仅监听 `127.0.0.1`，端口首次 apply 选空闲端口存 `frpc.admin_port`，密码由 `SESSION_SECRET` 派生、不落库、界面脱敏）供 `frpc reload` 使用；
  - 若 frpc 正在运行、二进制未切换、客户端通用配置（`[[proxies]]` 之前的部分）未变且已加载证书内容未变，则执行 `frpc reload -c frpc.toml` 热重载（不重启、不断连接）；否则重启 + 观察，启动失败恢复 `.bak` 并用旧配置重启；热重载失败自动回退为重启；verify 失败不动现有配置和进程；
  - 证书续签 / 重新上传会改变已加载证书内容，必须重启才能让 `https2http` 插件重新加载证书；切换 frpc 版本同样重启。
- frpc 退出自动重启，指数退避 500ms → 上限 30s，稳定运行 60s 重置；frpc 输出与错误消息里的 token、admin 密码脱敏为 `<redacted>`。

### 5.4 自定义代理与反向解析

- 自定义代理以完整 `[[proxies]]` 块保存；类型白名单 `tcp/udp/http/https/tcpmux/stcp/sudp/xtcp`；拒绝全局键（防注入 `serverAddr` / `auth.token`）；单块 ≤ 32 KiB。
- 冲突校验：启用中的自定义代理之间（名称 / 域名 / 子域 / `(协议, remotePort)`）以及和受管域名双向校验；冲突返回 400/409 且不落库。
- `PUT /api/frpc/config` 反向解析 `frpc.toml`：白名单键 + 严格类型校验；`auth.token` 占位/留空不改已有 token；`webServer` 由系统自动生成（解析时接受并忽略、保存后重新渲染）；受管代理整表只提示不写回；其余 `[[proxies]]` 同步为自定义代理；响应只给 settings 键名、warnings 与增删改计数，不回显 token 或代理内容。

### 5.5 frpc 版本管理

- 源为仓库 releases 地址（默认 `https://github.com/fatedier/frp/releases`，界面可配多条有序回退）；`resolve_source` 自动推导下载前缀与 releases API。
- 下载：按源顺序回退 → SHA-256 校验和文件校验 → 解压 → `frpc -v` 核对版本 → 原子安装到 `<DATA_DIR>/frpc/versions/<x.y.z>/frpc`。
- 选中未安装版本后，apply / 重启会自动下载安装；失败写最近应用与事件，不回退到其他版本。

### 5.6 前端页面

| 路由 | 页面 | 要点 |
|---|---|---|
| `/login` | 登录 | 单管理员；失败限速 |
| `/` | 首页 | frpc 状态、域名统计、最近事件 |
| `/frpc` | 穿透服务 | frpc 进程卡片（版本下拉 / 应用 / 重启）、代理配置卡片（自动生成 + 自定义同一列表：标签与类型标签排在代理名右侧；自动生成可启用/停用与域名记录同步；自定义可启用/停用/编辑/删除）、`frpc.toml` 弹窗（查看 / 编辑 / 解析） |
| `/domains` | 域名管理 | 增删改、启用开关、代理名称、证书方式（自动签发 / 自定义上传）、DNS 服务商（阿里云云解析 / 腾讯云 DNSPod）、续签、证书详情；行内「同步」打开证书同步目标抽屉（列表状态、新增 / 编辑 / 删除 / 启停、立即同步与结果） |
| `/nginx` | 反代服务 | 内置 nginx 开关与运行状态、版本下拉（系统 nginx / 托管版本下载与切换、配置下载源）、HTTP 站点（域名 + 路径反代、层级/4 种模板）、TCP 端口代理（stream）、`nginx.conf` 预览与错误 / 访问 / TCP 代理日志 |
| `/settings` | 系统设置 | 配置引导（6 步）、云平台 API 凭证（阿里云 AK/SK、腾讯云 SecretId/SecretKey，只写不读、保存即生效）、ACME 与签发环境、续签天数与证书检查间隔（改后立即生效）、启动配置（.env，只读）、配置位置速查 |
| `/events` | 日志列表 | 级别 / 域名筛选、分页加载更早 |
| `/help` | 使用帮助 | 内置使用文档与常见问题 |

## 6. API 一览

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/healthz` | 健康检查（免登录） |
| POST | `/api/auth/login` / `logout` | 登录 / 退出 |
| GET | `/api/auth/me` | 当前用户与 CSRF token |
| GET | `/api/overview` | 首页统计 |
| GET/POST | `/api/domains` | 列表 / 新增 |
| PUT/DELETE | `/api/domains/{id}` | 修改 / 删除（`?delete_certs=0|1`） |
| PUT | `/api/domains/{id}/enabled` | 启用 / 停用（与代理配置同步） |
| POST | `/api/domains/{id}/renew` | 手动续签 |
| GET | `/api/domains/{id}/cert` | 证书详情（不含私钥） |
| PUT | `/api/domains/{id}/cert` | 上传 / 替换自定义证书 |
| GET/POST | `/api/domains/{id}/targets` | 该域名的证书同步目标列表 / 新增（payload `{kind,name,enabled,config,sync?}`） |
| PUT/DELETE | `/api/domains/{id}/targets/{target_id}` | 修改 / 删除同步目标 |
| POST | `/api/domains/{id}/deploy` | 立即把当前证书同步到所有启用的目标，返回 `{results, targets}` |
| GET/PUT | `/api/settings` | 设置读取（token 掩码）/ 更新 |
| GET | `/api/events` | 事件列表（`before_id` 分页） |
| GET | `/api/frpc/status` | frpc 状态 |
| POST | `/api/frpc/apply` / `restart` | 应用配置 / 重启 |
| GET/PUT | `/api/frpc/config` | 配置脱敏预览 / 反向解析并应用 |
| GET/POST | `/api/frpc/proxies` | 自定义代理列表 / 新增 |
| PUT/DELETE | `/api/frpc/proxies/{id}` | 修改 / 删除（`?apply=`） |
| GET | `/api/frpc/versions` | 版本列表与当前选择 |
| GET | `/api/frpc/versions/available` | 可安装版本（多源） |
| POST | `/api/frpc/versions/download` | 下载安装指定版本 |
| DELETE | `/api/frpc/versions/{version}` | 卸载未使用版本 |
| GET/PUT | `/api/settings` 的 `notify` / `events` 字段 | Webhook 地址（只写不读，返回 `webhook_set` 与 `retention_days`）与事件保留天数 |
| POST | `/api/notify/test` | 发送测试通知（Webhook 地址不回显） |
| GET | `/api/nginx/status` | 内置 nginx 运行状态、版本、最近应用 |
| PUT | `/api/nginx/enabled` / `/api/nginx/http-port` | 启用 / 停用内置 nginx、修改 HTTP 端口（写操作先落库再 apply，失败回滚） |
| POST | `/api/nginx/apply` / `/api/nginx/restart` | 应用配置（SIGHUP 平滑重载）/ 重启 |
| GET | `/api/nginx/config` / `/api/nginx/logs` | `nginx.conf` 只读预览 / 日志内容（错误 / 访问 / stream） |
| GET/POST/PUT/DELETE | `/api/nginx/sites*` / `/api/nginx/streams*` | HTTP 站点与 TCP 端口代理 CRUD |
| GET | `/api/nginx/versions` / `/api/nginx/versions/available` | nginx 托管版本视图 / 可安装版本（下载源索引） |
| POST/DELETE | `/api/nginx/versions/download` / `/api/nginx/versions/{version}` | 下载安装 nginx 托管版本 / 卸载（使用中拒绝） |
| PUT | `/api/nginx/version` / `/api/nginx/download-bases` | 切换使用的 nginx 版本（失败回滚）/ 配置下载源列表 |

所有非 GET 的 `/api/*` 请求（除登录）需要登录 Cookie + `X-CSRF-Token`。

## 7. 安全基线

- 单管理员；密码 argon2id 哈希；会话为 HttpOnly + SameSite=Lax 的签名 Cookie；非 GET 带 CSRF；登录失败 5 次 / 5 分钟限速。
- 密钥约定：启动所需参数（`SESSION_SECRET`、管理员密码、`LISTEN_ADDR`、`DATA_DIR`、`BASE_PATH` 等）只从 7 个环境变量读取且 `.env` 不进 Git；其余配置（云平台 API 凭证、ACME、续签、检查间隔、frps、frpc、下载源、Webhook、事件保留）**只存 `settings` 表**（系统设置页填写），**无环境变量兜底**（旧 `ALI_KEY` / `ALI_SECRET` / `TENCENT_SECRET_ID` / `TENCENT_SECRET_KEY` 等已移除）；云凭证与检查间隔保存后热重建签发 / 同步客户端并唤醒调度器；凭证、frps token、Webhook 地址只写不读（API 只返回是否已设置 / 来源），`Settings` Debug 脱敏。
- 云 API 客户端（`TencentClient`、`AliyunDeployer`、`TencentDeployer`、`AliyunDns`、`TencentDns`）手写 `Debug` 脱敏密钥；同步目标 API 只返回 `last_status/last_error/last_sync_at`，事件与错误消息不包含证书或私钥内容；私钥只在服务端调用云 API 时上传。
- 同步目标的 `config` 用 `deny_unknown_fields` 严格校验（kind 白名单 + 字段类型 / 端口范围 / 域名格式）；`dns_provider` 只接受 `aliyun` / `tencent`（含别名归一）。
- `/data` 0700；`certs/<domain>/privkey.pem`、ACME 账户文件、`frpc.toml`/`.bak` 0600；任何 API 不返回私钥。
- frpc 输出、verify 报错和事件里的 token 与 admin 密码一律脱敏；`frpc.toml` 的 `webServer.*` 只绑定 `127.0.0.1`、密码由 `SESSION_SECRET` 派生不落库、配置预览里脱敏为 `<redacted>`；子进程用参数数组，不拼 shell。
- 配置变更先 `frpc verify` 再原子替换；启动失败回滚；`PUT /api/frpc/config` 与自定义代理接口只接受白名单字段。
- 下载源只允许 `http`/`https`、无 userinfo / query / fragment、数量 ≤ 8；下载强制 SHA-256 与 `frpc -v` 核对。

## 8. 里程碑与状态

> 计划与里程碑的完成状态在此维护；**实时验证证据、未验证项与下一步见 [`PROGRESS.md`](./PROGRESS.md)**（以代码、测试与 PROGRESS 为最终事实）。

### 正式版本与里程碑对应

| 正式版本 | 包含里程碑 | 级别 | 状态 |
|---|---|---|---|
| `v0.1.0` | M0–M6 与阶段二 / 阶段三全部现有功能（多 DNS 服务商、云平台证书同步、系统设置热生效、frpc 热重载、内置 Nginx、nginx / frpc 托管版本、Webhook 通知与事件保留）；含 MIT `LICENSE`、GitHub Actions CI 与 PR 模板 | MINOR（首个正式版） | ✅ 2026-12-28 已发布：`master` 单条提交 `d9e44f2` + 附注标签 `v0.1.0` |
| `v0.2.0` | 规范化与工程门禁：rustfmt、CI（fmt / clippy / test / 前端构建）、HEALTHCHECK、安全响应头、主题 token、视图拆分与组件自动引入 | MINOR | ✅ 2026-12-29 已发布：`master` 发布提交 + 附注标签 `v0.2.0`（`preview` 已同步） |
| `v0.3.0` | 外观与国际化对齐 EikaBill：主题模式（浅 / 深 / 跟随系统）、8 组主题色 + 自定义色、vue-i18n（zh-CN / en）与界面语言切换、用户菜单外观入口、首屏防闪烁 | MINOR | ✅ 2026-12-29 已发布（`preview` 开发 → `master` 发布提交 + 附注标签 `v0.3.0`） |
| `v0.3.1` | 侧栏对齐 EikaBill 与移动端适配：抽出 `components/AppSidebar.vue`（品牌 + 菜单 + 底部用户面板/外观菜单），桌面收起态持久化，≤768px 改抽屉导航，弹窗/抽屉窄屏自适应宽度 | PATCH | ✅ 2026-12-29 已发布（`preview` 开发 → `master` 发布提交 + 附注标签 `v0.3.1`） |
| `v0.3.2` | 帮助页国际化补齐：脚本内静态数据（目录 / 五步上手 / 页面导览 / 证书状态 / 环境变量 / FAQ / 配置引导）改为 `computed` + `t()`，模板残留标点与代码块注释包 `$t`，英文界面零中文残留 | PATCH | ✅ 2026-12-29 已发布（`preview` 开发 → `master` 发布提交 + 附注标签 `v0.3.2`） |
| `v0.4.0` | 事件英文文案（迁移 `0007_event_message_en.sql`，`events.message_en`，前端英文界面优先展示）、`ApiError` 错误码统一大写 `UPPER_SNAKE_CASE`、容器非 root 运行 | MINOR | ✅ 2026-12-29 已发布（`preview` → `master` 单条发布提交 + 附注标签 `v0.4.0`；部署时发现宿主 CA 文件权限与 UID 10000+ 网络受限，由 `v0.4.1` 修复） |
| `v0.4.1` | 修复非 root 运行：镜像内 `ca-certificates.crt` / `Shanghai` 显式 `chmod 0644`，运行用户由 10001 改为 9999（`Dockerfile` / `image/Dockerfile` / `deploy.sh` 同步），同步文档与踩坑记录 | PATCH | ✅ 2026-12-29 已发布（`master` 发布提交 + 附注标签 `v0.4.1`）并部署 evo |

> 版本级别判定（不兼容 → MAJOR；向后兼容新功能 → MINOR；仅修复 → PATCH）见 [`CONTRIBUTING.md`](../CONTRIBUTING.md) §0。

| 里程碑 | 状态 | 说明 |
|---|---|---|
| M0 方案确认 | ✅ | Rust（axum / instant-acme + 自写阿里云 DNS）+ Vue3 |
| M1 骨架 / 登录 / 前端 / 容器文件 | ✅ | 已在 evo 以预编译二进制方式部署运行 |
| M2 设置 / 域名 / 事件 | ✅ | 含 `proxy_name` 自定义、启停接口 |
| M3 证书签发 / 续签接入 | ✅（Mock 验证；2026-12-27 阿里云云解析真实生产签发已通过） | 真实续签待验证（见 §9） |
| M4 frpc 生成 / verify / 回滚 / 守护 | ✅ | 假 frpc 与真实 frpc 0.72.1 均验证 |
| M5 真实签发与端到端 HTTPS | ⏳ 部分完成 | 真实 Let's Encrypt 生产签发 + frpc 热重载已通过（`app.koeika.cn`，阿里云云解析）；HTTPS 实际访问、续签、腾讯云 DNSPod 与云同步待验证 |
| M6 收尾（文档 / 备份 / 安全 / 分页） | ✅ | 见安全自查记录 |
| 阶段二：frpc 版本管理、客户端配置完善 | ✅ | 多源回退、自动安装、`user` / `transport.*` / `log.*` |
| 阶段二：自定义代理 + 反向解析同步 | ✅ | 完整 TOML 块、冲突校验、`PUT /api/frpc/config` |
| 阶段二：自定义上传证书 | ✅ | PKCS#8 / PKCS#1 / SEC1 公私钥匹配校验 |
| 阶段二：代理配置合并卡片 / 标签同排 | ✅ | 自动生成 + 自定义同一列表，启停同步域名记录 |
| 阶段二：子路径部署 `BASE_PATH` | ✅ | 已实现并测试 |
| 阶段二：evo 部署与清理 | ✅ | 2026-12-27 清理旧源码副本、历史二进制与旧镜像标签 |
| 阶段三：多 DNS 服务商（阿里云云解析 / 腾讯云 DNSPod） | ✅（Mock 验证；阿里云真实签发已通过） | `DnsChallenge` trait + `TencentClient`（TC3）+ `dnspod.rs`；域名可选 `dns_provider`，腾讯云 DNSPod 真实账号待验证 |
| 阶段三：云平台证书同步（阿里云 CDN/SLB、腾讯云 CDN/CLB） | ✅（Mock 验证） | `src/deploy/*`、`deploy_targets` 表、目标 CRUD / 手动同步接口、签发 / 续签 / 上传成功后自动同步；真实账号待验证 |
| 阶段三：云凭证与检查间隔迁入系统设置 | ✅ | 云平台 API 凭证与检查间隔只存 `settings` 表（无环境变量兜底）、保存后热重建 `CertProvider`/`CloudDeployer`；默认（不调用云 API）的 `settings` 变更无需重启 |
| 阶段二增强：frpc 热重载 | ✅ | 仅代理 / 域名变化走 `frpc reload`，通用配置 / 证书内容变化 / 切换版本走重启 + 回滚 |
| 阶段二增强：Webhook 通知与事件保留 | ✅（Mock 验证；真实群机器人待验证） | 企业微信 / 钉钉 / 飞书 / 通用 JSON；地址只写不读；到期前 7 天提醒；默认保留 90 天 |
| 阶段三：内置 Nginx（反代服务） | ✅ | 可选开启；HTTP 站点按域名 + 路径反代、TCP stream 代理、`nginx -t` + SIGHUP 平滑重载 + 失败回滚、日志与只读配置预览 |
| 阶段三：nginx 托管版本与下载源 | ✅ | nginx.org 官方 Ubuntu 包，`.deb` 解包（zst / xz / gz / tar）、`nginx -v` 核对、切换 / 卸载 / 系统 nginx 回退、内建 stream 判断；evo 已切换 1.30.9 |
| 菜单与页面整理 | ✅ | 首页 → 域名管理 → 穿透服务 → 反代服务 → 系统设置 → 日志列表 → 使用帮助；反代服务页间距统一 |

## 9. 后续计划（按优先级）

1. **真实账号完整流程验证（M3 复验 + M5）**：阿里云云解析的真实生产 DNS-01 签发已通过（`app.koeika.cn`，2026-12-27）；继续验证 HTTPS 端到端访问、手动/到期续签（签发 / 续签后自动重载 frpc）、腾讯云 DNSPod 真实流程；在测试域名上配置同步目标（CDN / SLB / CLB）验证自动部署与结果回写。
2. **旧 frpc 迁移收尾**：旧进程 / 容器已停用（2026-12-27 复查仅 `frpcert` 在运行，面板内已有 1 条域名 + 4 个自定义代理共 5 个代理）；确认后清理或归档旧配置目录 `/vol1/1000/docker/frpc`。
3. **减少重启影响**：✅ 已完成（2026-12-27）——`frpc.toml` 自动带 `webServer.*`（仅 127.0.0.1 admin API），仅代理/域名变化时 `frpc reload` 热重载，热重载失败或通用配置/证书变化/切换版本时重启；证书续签仍需重启（`https2http` 插件重新加载证书）。
4. **体验与可观测性（可选）**：✅ 证书到期提醒（到期前 7 天内每天一条）/ Webhook 通知（企业微信、钉钉、飞书群机器人与通用 JSON，系统设置里配置，只写不读）/ 事件保留策略（默认 90 天，后台自动清理）已完成（2026-12-27）；✅ 内置 Nginx（可选开启：HTTP 站点按域名 + 路径反代、TCP 端口代理（stream 模块）、`nginx -t` 校验与失败回滚、进程守护、日志与配置预览）已完成并迁移 evo（2026-12-27）；✅ nginx 托管版本管理（下载源、从 nginx.org 下载/切换/卸载托管 nginx、内建 stream 自动适配、切换失败回滚）、菜单调整（域名管理置顶 / 穿透服务 / 反代服务）与反代服务页间距优化已完成并部署 evo（2026-12-28）；更多 DNS 服务商与同步目标类型待定。
5. **规范发版与工程化**：`v0.1.0` 正式基线已建立（`master` 单条提交 + 附注标签）；后续按 [`CONTRIBUTING.md`](../CONTRIBUTING.md) 统一分支模型（`preview` 日常、`master` 仅正式发布单条提交与 `vX.Y.Z` 标签，`v0.2.0` 已发布）；GitHub Actions CI（`.github/workflows/ci.yml`：前端 typecheck / build + fmt + clippy `-D warnings` + `cargo test --release --locked --all-targets`）已补齐门禁；以标准 `Dockerfile` 或整理后的交叉编译脚本构建镜像（当前 evo 为本机交叉编译 + 轻量镜像）。详见 `plans/05-normalization-plan.md`。

## 10. 验证标准

- 后端：`cargo test --all-targets` 全部通过、`cargo clippy --all-targets` 无告警。
- 前端：`cd web && npm run build`（含 `vue-tsc` 类型检查）通过。
- 端到端：无头浏览器或手工验证关键页面交互；部署后在 evo 上确认 `/api/healthz`、frpc 运行状态与「代理配置」列表正确。
- 真实签发：staging 与正式环境的证书链、SAN、到期时间经 `openssl x509` 核对，并且 HTTPS 访问正常。
