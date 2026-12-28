# FrpCert 项目计划

> **项目名：FrpCert**（目录 / 二进制 / 镜像名：`frpcert`）
> **一句话**：给 frpc 用的域名、证书与 HTTPS 代理管理面板——在页面上添加域名和后端地址，自动申请/续签 Let's Encrypt 证书，自动生成 `frpc.toml` 并守护 frpc。
> **前端已定**：Vue 3 + Vite + TypeScript + Naive UI。
> **后端待定**：Go 或 Rust；执行前必须询问用户（见 §0）。

---

## 0. 执行前必须询问（硬性规则）

AI 在开始任何实现前，必须先向用户确认后端方案，**不得默认选择、不得先写后端代码**：

> 问题：FrpCert 后端使用哪套方案？
> - **A. Go（推荐）**：chi + SQLite + `go-acme/lego`（自带阿里云 `alidns` provider），生态最省事、编译和迭代快
> - **B. Rust**：axum + SQLite + `instant-acme`（DNS-01 需自己调阿里云 DNS，或用 `acme.sh` fallback），运行时更轻

规则：

- 用户选 A → 按 §5.1 执行。
- 用户选 B → 按 §5.2 执行，**先完成 staging 签发 spike**，再继续后面的里程碑。
- 未得到回答前，只允许做与语言无关的工作（需求确认、接口契约、前端页面原型），不创建 `go.mod` / `Cargo.toml`，不写后端实现。
- 前端栈已确定，不需要再问。
- 如果用户选择 Rust，AI 需要同时确认证书签发路径：
  - B1：`instant-acme` + 自写阿里云 DNS 客户端（推荐，纯 Rust）；
  - B2：Rust 管理面 + 调用现有 `acme.sh`（最省事，避开阿里云 SDK）。
  若用户不明确，默认 B1，并保留 B2 作为 fallback。

---

## 1. 目标与非目标

### 目标（v1）

1. 管理页登录（单管理员）。
2. 域名管理：新增、编辑、删除、启用/禁用；记录主域名、附加 SAN、后端 `localAddr`、可选 `hostHeaderRewrite`。
3. 自动申请证书：Let's Encrypt，DNS-01 验证，DNS 走阿里云云解析。
4. 自动续签：后台定时检查，证书剩余 ≤ 30 天自动续；失败保留旧证书并展示错误。
5. 自动配置 frpc：根据数据库生成 `frpc.toml`，`frpc verify` 校验后原子替换并重启 frpc。
6. 状态展示：frpc 运行状态、每个域名的证书颁发者/到期时间/剩余天数/最后错误。
7. 手动操作：立即续签、重试失败任务、手动应用/重启 frpc。
8. 单容器部署：管理面 + frpc 子进程 + SQLite + 证书文件，数据统一放 `/data`。
9. 可迁移现有 `public/frpc` 的 `frpc.toml` 和域名（至少支持手工重新录入）。

### 非目标（v1 不做）

- 多用户 / RBAC / 多租户。
- 阿里云以外的 DNS provider（预留接口，v1 只做阿里云）。
- 管理 frps；流量统计；frp 其他代理类型（stcp/xtcp 等）。
- 把管理页默认暴露到公网，或自带公网 HTTPS 管理域名。
- 部署证书到 nginx / 阿里云 CDN / SLB / OSS 等（后续可扩展）。
- 从零实现 ACME 协议。

---

## 2. 命名与标识

| 项 | 值 |
|---|---|
| 项目名 | **FrpCert** |
| 仓库 / 目录 | `frpcert` |
| Go 二进制 / Rust crate | `frpcert` |
| Docker 镜像 | `frpcert:latest` |
| 容器名 | `frpcert` |
| 管理页默认端口 | `8090` |
| 数据目录 | `/data` |
| 配置/状态文件 | `/data/app.db`、`/data/frpc.toml`、`/data/certs/`、`/data/acme/` |

备选名（不采用）：`frpc-panel`、`frp-certd`。`FrpCert` 更短，直接表达 frp + cert。

---

## 3. 总体架构

```
┌──────────────────── 单个容器：frpcert（network_mode: host）────────────────────┐
│                                                                               │
│  后端（Go 或 Rust，单二进制，内嵌 Vue3 构建产物）                                │
│  ├─ 管理 UI + REST API                  :8090                                  │
│  ├─ SQLite                              /data/app.db                           │
│  ├─ 证书管理器（CertProvider 接口）      /data/certs/<domain>/                   │
│  │    └─ Let's Encrypt + DNS-01（阿里云云解析）                                  │
│  ├─ 调度器                              每 12h 检查；≤30 天自动续签               │
│  ├─ frpc 配置生成器                      /data/frpc.toml                        │
│  └─ frpc 进程守护                        生成 → verify → 原子替换 → 重启 → 回滚   │
│                                                                               │
│  frpc 0.68.0 子进程（https2http，证书读取 /data/certs/<domain>/）                │
└───────────────────────────────────────────────────────────────────────────────┘
                                    │
                                   /data 持久化卷
                                   ├─ app.db
                                   ├─ frpc.toml
                                   ├─ certs/<domain>/{fullchain.pem,privkey.pem,cert.pem,chain.pem}
                                   └─ acme/（ACME 账户密钥/注册信息）
```

部署约束：

- 容器使用 `network_mode: host`（延续现有 frpc 部署方式），管理页监听 `0.0.0.0:8090`，由宿主机防火墙限制只允许内网访问。
- frpc 需要访问宿主机上的 `127.0.0.1:<port>` 后端服务。
- frps 仍在阿里云 ECS，`vhostHTTPSPort = 443`；域名 A 记录指向 frps。
- 管理页 **不默认** 通过 frpc 暴露到公网；需要远程访问时走 VPN，或后续单独做一个带 HTTPS 的管理域名。
- v1 为单容器；后续如需拆分，可变成 `frpcert` 管理容器 + `frpc` 容器共享 `/data`，管理器通过 frpc admin API 或重启信号应用配置。

---

## 4. 前端（固定方案）

**栈**：Vue 3 + Vite + TypeScript + Naive UI + Vue Router + Pinia + Axios。

- 构建产物：`web/dist`，由后端通过 `embed` / `rust-embed` 内嵌，不单独起前端服务。
- 开发模式：`npm run dev`，Vite 代理 `/api` → `http://127.0.0.1:8090`。
- UI 语言：中文；桌面优先，最小宽度 1024px。

### 页面

| 路由 | 页面 | 内容 |
|---|---|---|
| `/login` | 登录 | 用户名/密码，错误提示 |
| `/` | 总览 | frpc 运行状态/版本、域名数、即将过期/异常证书数、最近事件、到期列表 |
| `/domains` | 域名管理 | 表格：域名、后端地址、证书状态、剩余天数、启用开关、操作（续签/编辑/删除）；新增/编辑用 Drawer 或 Modal |
| `/settings` | 设置 | frps 地址/端口/token（token 只写不读）、ACME 邮箱、staging 开关、提前续签天数、应用并重启 frpc |
| `/events` | 事件日志 | 按时间倒序的事件/错误，可按域名、级别筛选（可放 v1.1） |

### 关键组件 / 交互

- `CertStatusTag`：有效 / 即将过期 / 已过期 / 未签发 / 错误，使用 Naive UI `n-tag`。
- `DomainForm`：域名格式校验、`localAddr` 校验、`extra_domains` 可选、`hostHeaderRewrite` 可选；提交后提示“证书签发中”。
- 表格操作：立即续签（带确认）、启用/禁用（开关）、删除（二次确认，提示是否保留证书文件）。
- Axios 拦截器：401 → 跳转 `/login`；统一错误提示 `n-message`。
- 轮询：总览/域名列表每 10–15 秒刷新一次；后续可换 SSE。
- 不展示私钥；证书详情只显示 subject / issuer / notBefore / notAfter / serial / SAN。

---

## 5. 后端方案（二选一，执行前必须询问）

### 5.1 方案 A：Go（推荐）

| 组件 | 选型 |
|---|---|
| 语言 | Go 1.26 |
| HTTP | `chi`（或标准库 + 少量中间件） |
| 数据库 | SQLite + `modernc.org/sqlite`（纯 Go，无 CGO） |
| ACME | `github.com/go-acme/lego/v4`，`providers/dns/alidns` |
| TOML | `github.com/pelletier/go-toml/v2` |
| 前端嵌入 | `embed.FS` |
| 密码 | `golang.org/x/crypto/bcrypt`（或 argon2） |
| 会话 | 签名 Cookie（HMAC）+ 内存 CSRF token |
| 日志 | `log/slog` |
| 进程 | `os/exec` 启动/守护 frpc；`syscall` 处理 SIGTERM |
| 构建 | node → golang (`CGO_ENABLED=0`) → alpine 运行镜像 |

优点：lego 直接支持阿里云 DNS-01，生态最省事；编译快；CRUD/进程管理代码直接。

目录建议：

```
cmd/frpcert/main.go
internal/config/
internal/db/
internal/acme/       # lego provider 封装，CertProvider 接口
internal/frpc/       # 配置渲染、verify、进程守护、重启/回滚
internal/api/
internal/auth/
internal/events/
web/                 # Vue3 前端
```

### 5.2 方案 B：Rust

| 组件 | 选型 |
|---|---|
| 语言 | Rust stable |
| HTTP | `axum` 0.8 + `tokio` + `tower-http` |
| 数据库 | `sqlx`（SQLite）或 `rusqlite` + `spawn_blocking` |
| ACME | `instant-acme`（协议层，DNS-01 需自己处理 TXT 记录） |
| 阿里云 DNS | `reqwest`（rustls）+ 手写 RPC 签名；或调用 `acme.sh` 作为 fallback |
| TOML | `toml` + `serde` |
| 前端嵌入 | `rust-embed`（或 `include_dir`） |
| 密码 | `argon2` |
| 会话 | `tower-sessions`（或签名 Cookie） |
| 日志 | `tracing` + `tracing-subscriber` |
| 进程 | `tokio::process::Command` + `tokio::signal` |
| 构建 | node → rust:bookworm (cargo-chef 缓存) → debian:bookworm-slim |

风险与前置验证：

- **先做 staging spike**：用 `instant-acme` 给测试域名签一张 Let's Encrypt staging 证书，DNS-01 的 TXT 记录通过阿里云 DNS API 增删，确认能跑通。
- 把签发逻辑抽成 `CertProvider` trait：
  - `InstantAcmeProvider`：纯 Rust；
  - `AcmeShProvider`：调用现有 `acme.sh`，复用已验证的 `dns_ali` 流程。
- crates 镜像：`.cargo/config.toml` 配 `rsproxy.cn`，避免 crates.io 慢。
- 若选 Rust，优先 B1（instant-acme）；spike 不顺立即切 B2（acme.sh），不要卡住整体进度。

目录建议：

```
src/main.rs
src/{config,db,acme,frpc,api,auth,events}.rs
migrations/
web/
```

### 5.3 两套方案必须保持的共同约束

- 同一套 REST API 与 JSON 结构（见 §8），前端不感知后端语言。
- 同一套 SQLite schema 与迁移（见 §6）。
- 同样的 frpc 配置输出格式（见 §7.3）。
- 同样的 `CertProvider` 抽象：v1 只实现阿里云 DNS-01，接口预留未来 provider。
- 都支持 staging 开关、手动续签、失败保留旧证书、frpc 失败回滚。
- 都使用 frpc 0.68.0（或后续固定版本），配置校验必须调用 `frpc verify`。

---

## 6. 数据模型

SQLite，文件 `/data/app.db`；启动时自动执行迁移。时间统一存 UTC ISO8601 字符串。

```sql
CREATE TABLE settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE domains (
  id                  INTEGER PRIMARY KEY AUTOINCREMENT,
  domain              TEXT NOT NULL UNIQUE,
  extra_domains       TEXT NOT NULL DEFAULT '',   -- 逗号分隔：附加 SAN / 精确域名
  local_addr          TEXT NOT NULL,              -- 如 127.0.0.1:8080
  host_header_rewrite TEXT NOT NULL DEFAULT '',   -- 可选，空则不改写 Host
  enabled             INTEGER NOT NULL DEFAULT 1,
  cert_not_after      TEXT,                       -- 从证书文件解析
  last_renew_at       TEXT,
  last_error          TEXT,
  created_at          TEXT NOT NULL,
  updated_at          TEXT NOT NULL
);

CREATE TABLE events (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  domain_id  INTEGER,
  level      TEXT NOT NULL,                       -- info | warn | error
  message    TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE INDEX idx_events_created_at ON events(created_at DESC);
CREATE INDEX idx_events_domain_id ON events(domain_id);
```

`settings` 建议键：

- `frps.server_addr`、`frps.server_port`、`frps.auth_token`、`frps.login_fail_exit`
- `acme.email`、`acme.staging`、`renew.days_before`（默认 30）
- `admin.username`（密码哈希可放环境变量）

敏感信息约定：

- 阿里云 AK/SK **v1 只从环境变量读取**（`ALI_KEY` / `ALI_SECRET`），不进数据库。
- frps token 存 `settings`，API 返回时掩码（如只返回是否已设置），更新时留空表示不修改。
- 证书私钥只写磁盘，任何 API 都不返回。

---

## 7. 核心流程

### 7.1 域名创建/编辑

1. 校验域名格式（小写、合法 DNS 名、不含协议/路径）、唯一性；
2. 校验 `local_addr`（`host:port`）；
3. 写入/更新 `domains`，记录事件；
4. 触发一次异步任务：签发证书 → 应用 frpc 配置；
5. 删除域名时：默认只删数据库记录并重新生成 frpc 配置；证书文件可选保留（默认保留，页面二次确认可勾选删除）。

### 7.2 证书签发与续签

状态机：

```
Missing → Issuing → Valid → Expiring → Renewing → Valid
                         ↘ Error（保留旧证书，记录 last_error）
```

规则：

- 每个域名一把互斥锁，避免重复签发。
- 无证书或剩余 ≤ `renew.days_before` 天时触发签发/续签。
- 使用 DNS-01（frps 占用 443，HTTP-01 不可用；DNS-01 也支持泛域名）。
- 阿里云 DNS 权限：专用 RAM 用户，至少允许 `DescribeDomainRecords`、`AddDomainRecord`、`DeleteDomainRecord`。
- 写入策略：先写临时文件，再**原子 rename** 覆盖 `fullchain.pem` / `privkey.pem` / `cert.pem` / `chain.pem`；失败时保留旧文件。
- 成功后解析证书（x509）得到 `NotBefore` / `NotAfter` / `Issuer` / `Serial` / `SAN`，更新 `cert_not_after`、`last_renew_at`，清空 `last_error`。
- 后台调度：启动时检查一次，之后每 12 小时检查一次；支持手动“立即续签”（强制重新签发，不受阈值限制）。
- 失败：记录 `last_error` 和事件；下一轮继续重试或用户手动重试；**绝不删除旧证书**。
- staging 开关：全局设置；切换 staging/生产后需明确提示“强制重新签发”才能换回正式证书。
- 泛域名：`extra_domains` 可包含 `*.example.com`，证书 SAN 同时包含主域名；frpc 的 `customDomains` 使用具体域名（泛域名是否作为 frpc customDomains 需在实现时验证）。

### 7.3 frpc 配置生成与守护

v1 由 FrpCert **完全接管** `/data/frpc.toml`；修改前备份为 `/data/frpc.toml.bak`。

生成模板（每个启用域名一个 proxy）：

```toml
serverAddr = "<settings.frps.server_addr>"
serverPort = <settings.frps.server_port>
loginFailExit = false

auth.method = "token"
auth.token = "<settings.frps.auth_token>"

[[proxies]]
name = "web-<id>"
type = "https"
customDomains = ["<domain>", "<extra_domains...>"]

[proxies.plugin]
type = "https2http"
localAddr = "<local_addr>"
crtPath = "/data/certs/<domain>/fullchain.pem"
keyPath = "/data/certs/<domain>/privkey.pem"
# 仅当 host_header_rewrite 非空时输出：
# hostHeaderRewrite = "<host_header_rewrite>"
requestHeaders.set.x-from-where = "frp"
```

应用流程：

1. 渲染到 `/tmp/frpc.toml.tmp`；
2. 执行 `frpc verify -c /tmp/frpc.toml.tmp`，非 0 则中止并记录错误（不影响现有 frpc）；
3. 备份当前 `/data/frpc.toml`，原子替换；
4. 重启 frpc 子进程；
5. 短时间观察子进程是否保持运行；若启动失败，恢复 `.bak` 并再次重启，记录错误；
6. 页面展示 frpc 状态、版本、最近一次应用结果。

进程守护：

- 后端启动时拉起 frpc；退出码非 0 时记录并重启（限制重启频率，避免 crash loop 刷屏）；
- 容器收到 SIGTERM 时先优雅停止 frpc；
- frpc 日志输出到容器 stdout，同时保留最近 N 行给页面/事件（可选）。

### 7.4 首次启动

1. 初始化 `/data` 目录与 SQLite；
2. 从环境变量读取管理员账号密码哈希（或首次启动设置）；
3. 无域名时页面引导去“设置”填 frps 信息，再添加第一个域名；
4. 无证书时域名状态显示“未签发”，自动触发签发。

---

## 8. API 草案

统一约定：

- JSON 请求/响应；时间用 UTC ISO8601。
- 登录后使用 HttpOnly + SameSite=Lax 的会话 Cookie；所有非 GET 请求带 `X-CSRF-Token`。
- 错误格式：`{"error":{"code":"...","message":"..."}}` + 合适的 HTTP 状态码。
- 所有写操作要求已登录；私钥不通过任何 API 返回。

| 方法 | 路径 | 说明 |
|---|---|---|
| POST | `/api/auth/login` | 登录 `{username,password}`，成功后下发 Cookie |
| POST | `/api/auth/logout` | 退出 |
| GET | `/api/auth/me` | 当前登录用户 |
| GET | `/api/overview` | frpc 状态、域名数、即将过期/异常证书数、最近事件 |
| GET | `/api/domains` | 域名列表（含证书状态） |
| POST | `/api/domains` | 新增域名 `{domain, extra_domains?, local_addr, host_header_rewrite?, enabled?}` |
| PUT | `/api/domains/{id}` | 编辑域名 |
| DELETE | `/api/domains/{id}?delete_certs=0` | 删除域名；`delete_certs=1` 同时删证书目录 |
| POST | `/api/domains/{id}/renew` | 强制续签/重签 |
| GET | `/api/domains/{id}/cert` | 证书元信息（subject/issuer/notBefore/notAfter/serial/SAN），不含私钥 |
| GET | `/api/settings` | 读取设置（frps token 掩码） |
| PUT | `/api/settings` | 更新设置；token 留空表示不修改 |
| GET | `/api/frpc/status` | frpc 运行状态、版本、最近应用结果 |
| POST | `/api/frpc/apply` | 重新渲染配置并应用（校验 + 重启） |
| POST | `/api/frpc/restart` | 重启 frpc 进程 |
| GET | `/api/events?limit=100&domain_id=&level=` | 事件日志 |
| GET | `/api/healthz` | 健康检查（无需登录） |

域名 JSON 示例：

```json
{
  "id": 1,
  "domain": "app.example.com",
  "extra_domains": "",
  "local_addr": "127.0.0.1:8080",
  "host_header_rewrite": "",
  "enabled": true,
  "cert": {
    "status": "valid",
    "not_before": "2026-12-01T00:00:00Z",
    "not_after": "2027-03-01T00:00:00Z",
    "days_left": 67,
    "issuer": "Let's Encrypt",
    "serial": "...",
    "san": ["app.example.com"],
    "last_error": null
  }
}
```

`cert.status` 取值：`missing` / `issuing` / `valid` / `expiring`（≤30 天）/ `expired` / `error`。

---

## 9. 配置、构建与部署

### 环境变量

| 变量 | 默认值 | 说明 |
|---|---|---|
| `LISTEN_ADDR` | `0.0.0.0:8090` | 管理页/API 监听地址 |
| `DATA_DIR` | `/data` | SQLite、证书、frpc.toml 根目录 |
| `FRPC_BIN` | `/usr/local/bin/frpc` | frpc 可执行文件 |
| `FRPC_VERSION` | `0.68.0` | 镜像内 frpc 版本 |
| `ADMIN_USER` | `admin` | 管理员用户名 |
| `ADMIN_PASSWORD_HASH` | 必填（或 `ADMIN_PASSWORD`） | bcrypt/argon2 哈希；开发可临时用 `ADMIN_PASSWORD` |
| `SESSION_SECRET` | 必填 | ≥32 字节随机串，用于签名 Cookie / CSRF |
| `ALI_KEY` | 必填 | 阿里云 RAM AccessKey（DNS 权限） |
| `ALI_SECRET` | 必填 | 阿里云 RAM AccessKey Secret |
| `ACME_EMAIL` | 空 | 可选，Let's Encrypt 账户邮箱 |
| `ACME_STAGING` | `false` | 调试用 staging |
| `RENEW_DAYS` | `30` | 剩余天数低于该值自动续签 |
| `CHECK_INTERVAL` | `12h` | 证书检查间隔 |
| `TZ` | `Asia/Shanghai` | 时区 |
| `FRP_DOWNLOAD_BASE` | GitHub | 构建 frpc 时的下载前缀，可换镜像 |

### 构建

- 多阶段 Dockerfile：
  1. `node:24-alpine`：`npm ci && npm run build` 生成 `web/dist`；
  2. `golang:1.26-alpine` 或 `rust:bookworm`：编译后端并内嵌前端产物；
  3. 运行镜像：`alpine:3.20`（或 `debian:bookworm-slim`）+ frpc 固定版本 + `ca-certificates` + `tzdata`。
- frpc 在**构建时**下载并写入镜像，不再运行时下载；支持 `ARG FRP_VERSION` / `ARG FRP_DOWNLOAD_BASE`，并校验版本。
- 运行用户：建议非 root（UID 1000）；若 `/data` 为 root 挂载，需 `chown` 或 v1 先以 root 运行并在文档注明。

### compose 示例

```yaml
services:
  frpcert:
    build: .
    image: frpcert:latest
    container_name: frpcert
    restart: unless-stopped
    network_mode: host
    env_file: .env
    volumes:
      - ./data:/data
    healthcheck:
      test: ["CMD", "wget", "-qO-", "http://127.0.0.1:8090/api/healthz"]
      interval: 30s
      timeout: 3s
      retries: 3
```

- 管理页：`http://<宿主机内网IP>:8090`，由防火墙限制来源。
- 数据卷：`./data:/data`；备份 `data/` 即可（`app.db` + `certs/` + `acme/`）。
- 从现有 `public/frpc` 迁移：可沿用 `./data` 目录，备份原 `frpc.toml` 和 `certs/`；在新页面重新录入域名后由 FrpCert 重新签发证书。

---

## 10. 安全清单

- 管理员：单账号；密码只存 bcrypt/argon2 哈希；支持 `ADMIN_PASSWORD_HASH`。
- 会话：HttpOnly + SameSite=Lax + 过期时间；`SESSION_SECRET` 足够随机；登录接口简单限速/失败延迟。
- CSRF：非 GET 请求校验 `X-CSRF-Token` 或严格同源；CORS 默认关闭。
- 管理页默认只在内网/本机开放，不默认通过 frpc 暴露；如果远程访问，走 VPN 或单独管理域名 + HTTPS。
- AK/SK 仅环境变量注入；日志中不打印；`.env` 不进 Git。
- frps token 存 DB 但 API 掩码；更新时留空不覆盖。
- 私钥文件权限 0600，`/data` 目录 0700；证书 API 不返回私钥。
- 所有子进程使用参数数组（禁止把域名/地址拼进 shell 字符串），防命令注入。
- frpc 配置先 `verify` 再替换；保留 `.bak` 回滚。
- 事件日志记录关键操作（签发、续签、frpc 应用、登录失败），不记录密钥。
- 依赖版本锁定（frpc、crate/npm/go module lock 文件）。

---

## 11. 里程碑与验收

### M0：方案确认（必须先做）

- [ ] AI 用 AskUserQuestion 询问后端：Go（推荐）还是 Rust。
- [ ] 若 Rust，确认证书路径：B1 instant-acme 或 B2 acme.sh fallback。
- [ ] 收集用户输入：测试域名、阿里云 AK/SK（RAM DNS 权限）、frps 地址/端口/token、后端 `localAddr`。
- 验收：用户明确回答；此前不写后端代码。

### M1：项目骨架

- [ ] 按选择创建 Go 或 Rust 工程、SQLite 迁移、健康检查、登录/登出接口。
- [ ] Vue3 + Vite + TS + Naive UI：登录页、主布局、路由守卫。
- [ ] 多阶段 Dockerfile + compose，前端产物内嵌后端。
- 验收：`docker compose up -d --build` 后，`/api/healthz` 返回 200，能登录进入空面板，重启后数据仍在。

### M2：设置与域名管理

- [ ] settings 读写（token 掩码）；domains CRUD、校验、启用开关；events 记录。
- [ ] 前端“设置”页、“域名管理”表格 + 新增/编辑抽屉、删除确认。
- 验收：增删改查可用；重启后数据保留；非法域名/地址有明确提示。

### M3：证书签发与续签

- [ ] `CertProvider` 抽象与实现（先 staging）。
- [ ] 签发/续签任务、每域名互斥、原子写证书、x509 解析、状态/错误落库。
- [ ] 后台调度器 + 手动续签接口；前端状态标签、剩余天数、错误展示。
- 验收：测试域名 staging 证书写入 `/data/certs/<domain>/`；页面显示剩余天数；强制续签成功；失败时旧证书不丢且显示错误。

### M4：frpc 自动配置与守护

- [ ] 按 §7.3 生成 `frpc.toml`、`frpc verify`、原子替换、重启 frpc、失败回滚。
- [ ] frpc 子进程守护、状态接口、前端 frpc 状态展示与“应用/重启”按钮。
- 验收：添加/修改域名后自动更新配置并重启 frpc；`frpc verify` 通过；模拟非法配置时旧 frpc 继续运行；容器停止时 frpc 优雅退出。

### M5：真实签发与联调

- [ ] 关闭 staging，用真实域名申请 Let's Encrypt 正式证书。
- [ ] 浏览器经 frps 访问 `https://<domain>`，确认证书链与域名正确。
- [ ] 模拟到期（调小 `RENEW_DAYS` 或强制续签），确认续签后 frpc 重启并加载新证书。
- [ ] 迁移现有 `public/frpc` 的域名与 frps 设置。
- 验收：端到端 HTTPS 可用；续签自动生效；文档记录迁移步骤。

### M6：打磨与交付

- [ ] 事件日志页；统一错误提示；README、`.env.example`、备份/恢复说明。
- [ ] 安全清单自查；密钥/私钥不入库、不进日志、不进 Git。
- 验收：新用户按 README 能从零部署；所有验收项通过。

---

## 12. 测试计划

- **单元测试**
  - 域名/`local_addr` 校验；
  - `frpc.toml` 渲染 golden test（字段、路径、转义、禁用域名不生成）；
  - 证书 x509 解析与剩余天数计算；
  - settings 掩码、密码哈希/校验；
  - Rust 额外测阿里云 RPC 签名（固定向量）。
- **集成测试**
  - 临时 SQLite 跑迁移与 CRUD；
  - 用假的 frpc 脚本/二进制测守护、重启、回滚；
  - staging 签发测试用环境变量开关，默认不跑。
- **端到端**
  - 浏览器工具操作 `http://127.0.0.1:8090`：登录 → 设置 → 添加域名 → 查看状态 → 强制续签；
  - Docker 构建 + 运行 + 卷持久化 + 健康检查。
- **手工验收**
  - 真实域名 + 浏览器访问 HTTPS；
  - 断网/错误 AK 时错误提示清晰、旧证书保留。

---

## 13. 风险与对策

| 风险 | 对策 |
|---|---|
| DNS 传播慢 / 阿里云 API 失败 / LE 限流 | staging 调试；失败保留旧证书；记录错误、手动重试；避免频繁重签 |
| 续签与 frpc 应用竞态 | 域名级互斥；先落证书再 apply；apply 串行队列 |
| frpc 重启造成连接短暂中断 | 仅在证书/配置变化时重启；先 `verify`；失败回滚；后续可评估 admin API reload |
| Rust 的 ACME/阿里云生态不熟 | 先做 staging spike；`CertProvider` 保留 acme.sh fallback |
| 两套后端行为不一致 | 共用 API/DB 契约 + golden tests；前端只依赖 HTTP 契约 |
| 管理页被公网访问 | 默认内网/防火墙；不通过 frpc 暴露；强密码 + 登录限速 |
| 密钥/私钥泄漏 | 环境变量注入；API 掩码；0600 权限；不入日志/Git |
| GitHub 下载 frpc 失败 | 构建时下载 + `FRP_DOWNLOAD_BASE` 镜像；版本固定 |
| 容器内 `/data` 权限问题 | 非 root 运行 + 文档说明 `chown`，或 v1 先 root 并注明 |

---

## 14. 目标目录结构

```
frpcert/
├── PLAN.md                 # 本文件
├── README.md
├── web/                    # Vue3 + Vite + TS + Naive UI
│   ├── src/
│   ├── package.json
│   └── vite.config.ts
├── migrations/             # SQLite 迁移
├── Dockerfile
├── docker-compose.yml
├── .env.example
├── scripts/                # 辅助脚本（密码哈希生成等）
│
├── cmd/frpcert/            # ── 仅 Go 方案
├── internal/               # ── 仅 Go 方案
│
└── src/                    # ── 仅 Rust 方案
    ├── main.rs
    └── ...
```

按用户选择只保留 `cmd/ + internal/` 或 `src/` 之一，不把两套实现同时堆在仓库里。

---

## 15. 执行约定

1. **第一步永远是 §0 的提问**，用户未选择前不写后端。
2. 每个里程碑完成后：跑测试、汇报改动与验证结果，再进入下一个里程碑。
3. 先 staging 后生产；没有真实域名/AK 时用占位符和 mock，不伪造签发成功。
4. 不把密钥、token、私钥写入仓库、日志或对话输出。
5. 需要用户提供的输入：
   - 测试/正式域名（DNS 托管在阿里云云解析）；
   - 阿里云 RAM AK/SK（仅 DNS 权限）；
   - frps 地址、端口、token；
   - 本地后端地址（如 `127.0.0.1:8080`）。
6. **v1 完成定义**：M1–M5 验收全部通过，README 能让用户从零部署并完成一次真实域名签发、HTTPS 访问与自动续签。

