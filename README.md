# FrpCert

[![CI](https://github.com/ko-eika/frpcert/actions/workflows/ci.yml/badge.svg)](https://github.com/ko-eika/frpcert/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

给 frpc 用的域名、证书与 HTTPS 代理管理面板：在页面上添加域名和后端地址，自动申请 / 续签 Let's Encrypt 证书（DNS-01，阿里云云解析或腾讯云 DNSPod），证书更新后自动同步到阿里云 / 腾讯云 CDN、SLB、CLB，自动生成 `frpc.toml` 并守护 frpc；可选内置 Nginx，统一管理 HTTP 站点反向代理与 TCP 端口代理。

- **后端**：Rust（axum + SQLite/sqlx + instant-acme + rcgen），单二进制，内嵌前端
- **前端**：Vue 3 + Vite + TypeScript + Naive UI
- **部署**：单容器直接运行镜像（`--network host`，不使用 docker compose），数据统一放在 `/data`

## 功能特性

- **单管理员登录**：argon2id 密码哈希、HttpOnly 签名会话 Cookie、CSRF 校验、登录失败限速。
- **域名管理**：新增 / 编辑 / 删除 / 启用开关；支持主域名 + 附加 SAN（可含 `*.example.com`）、后端 `localAddr`、可选 Host 改写与自定义 frpc 代理名称。
- **证书管理**：
  - 自动签发：Let's Encrypt DNS-01（阿里云云解析 / 腾讯云 DNSPod），剩余天数 ≤ 阈值自动续签；失败保留旧证书并展示错误。
  - 自定义上传：随时上传证书链 + 私钥，校验 PEM 格式、有效期、SAN 覆盖与证书 / 私钥匹配后原子写入（私钥 0600）；自定义证书不自动续签。
- **证书同步目标**：每个域名可配置多个同步目标——阿里云 CDN / SLB、腾讯云 CDN / CLB；签发、续签或上传成功后自动同步，也可手动「立即同步」，状态与失败原因写回列表与事件日志。
- **frpc 托管**：按数据库生成 `frpc.toml` → `frpc verify` → 原子替换（保留 `.bak`）→ 仅代理 / 域名变化时热重载，失败自动回滚；进程退出按退避重启。支持编辑 frps 连接、传输、日志等客户端配置，以及 `tcp`/`udp`/`tcpmux`/`https2http` 等自定义代理；也可在弹窗中查看 / 编辑整份 `frpc.toml`（token 脱敏）。
- **内置 Nginx（可选，默认关闭）**：
  - HTTP 站点：按路径前缀反代到本机或局域网服务（可选去前缀 / WebSocket / 覆写 Host）；配置前先 `nginx -t` 校验，平滑重载，失败回滚。
  - TCP 端口代理：把 `监听地址:端口` 转发到内网 `host:port`（如远程桌面）。
  - 页面提供运行状态、HTTP 端口修改、`nginx.conf` 只读预览与错误 / 访问 / TCP 代理日志。
- **版本管理**：frpc 与 Nginx 均支持在页面内选择版本、从可配置的多源下载（带 SHA-256 校验与回退源）并安装 / 切换 / 卸载；首次使用不预装，选择后按需自动下载。
- **Webhook 通知与事件日志**：支持企业微信 / 钉钉 / 飞书群机器人与通用 JSON Webhook，在证书签发成功 / 失败、同步失败、frpc 应用失败、证书到期提醒等事件时推送；事件日志保留天数可配（默认 90 天）。
- **内置使用帮助**：`/help` 页面提供五步上手、页面导览、证书说明、frpc / nginx 配置说明、环境变量速查、部署备份迁移与常见问题。

## 快速开始

部署在 Linux 服务器，需要 Docker 与 Python 3（`deploy.sh` 处理 `.env` 引号）；生成 `SESSION_SECRET` 需要 `openssl`。

```bash
cp .env.example .env && chmod 600 .env

# 1. 生成会话密钥，填入 .env 的 SESSION_SECRET
openssl rand -hex 32

# 2. 构建镜像并生成管理员密码哈希，将输出填入 .env 的 ADMIN_PASSWORD（已含 {argon2} 前缀）
docker build -t frpcert:latest .
read -s "?管理员密码: " PW; printf %s "$PW" | docker run --rm -i frpcert:latest hash-password

# 3. 编辑 .env 填好 ADMIN_USER / ADMIN_PASSWORD / SESSION_SECRET（其余启动参数按需），然后启动
./deploy.sh
```

`deploy.sh` 会构建镜像并执行 `docker run -d --name frpcert --restart unless-stopped --network host --env-file <去引号后的 .env> -v $(pwd)/data:/data --health-cmd ... frpcert:latest`。之后更新或重建都执行 `./deploy.sh`（先 `docker rm -f frpcert` 再启动）。

打开 `http://<宿主机内网IP>:8100/frpcert/`（默认 `BASE_PATH=/frpcert`；设 `BASE_PATH=/` 可改回根路径），用 `ADMIN_USER`（默认 `admin`）+ 你设的密码登录。

**首次上手**：

1. 到「穿透服务」填写 frps 地址 / 端口 / token，并在版本下拉里选择并安装 frpc；
2. 到「系统设置 → 云平台 API 凭证」填写 DNS / 云平台密钥；
3. 到「域名管理」添加域名与后端地址，证书签发后自动生成代理；
4. 需要页面反代或 TCP 端口转发时，再到「反代服务」开启内置 Nginx 并添加站点 / 代理。

> 更完整的页面说明与常见问题见应用内「使用帮助」页，或 [`docs/DEPLOY.md`](docs/DEPLOY.md)。

**运行说明**：

- 管理页默认监听 `0.0.0.0:8100`，**请由宿主机防火墙限制只允许内网访问**；不要把管理页通过 frpc 暴露到公网。
- 容器使用 `--network host`（frpc 需要访问宿主机上的 `127.0.0.1:<port>` 后端服务）；frps 留在云服务器，`vhostHTTPSPort = 443`。
- 不要用 docker compose 启动：Compose v2 会把环境变量转成 map 下发，容器内环境变量顺序每次重建随机；`docker run --env-file` 会保留 `.env` 行顺序。
- 数据都在 `./data`（容器内 `/data`）：`app.db`、`frpc.toml`、`frpc.toml.bak`、`certs/<domain>/`、`acme/`、`nginx/`、`frpc/versions/`、`nginx/versions/`。**备份整个 `data/` 目录即可**。
- 容器以非 root（uid/gid `10001`）运行；`deploy.sh` 启动前会用临时容器把 `./data` 属主修正为 `10001`（从旧版 root 运行升级或手工 `docker run` 时同样需要 `chown -R 10001:10001 data`）。

### 云 API 权限

在「系统设置 → 云平台 API 凭证」填写（保存后立即生效、无需重启；凭证只存系统设置，没有环境变量兜底）：

- **阿里云**（AccessKey ID / AccessKey Secret）：专用 RAM 用户，至少允许 `alidns:DescribeDomainRecords`、`alidns:AddDomainRecord`、`alidns:DeleteDomainRecord`（有 `alidns:GetMainDomainName` 更好，没有会自动逐级探测托管主域名）。需要同步到阿里云 CDN / SLB 时，再授予 `cdn:SetCdnDomainSSLCertificate`（需主账号先开通 CDN 并把域名添加为加速域名）、SLB 的 `slb:UploadServerCertificate` / `slb:SetListenerAttribute` 等权限。
- **腾讯云**（SecretId / SecretKey）：建议专用 CAM 子账号。DNSPod 需要 `DescribeDomain` / `DescribeRecordList` / `CreateRecord` / `DeleteRecord`；同步到腾讯云 CDN 需要 `UpdateCertificate`，同步到 CLB 需要 `UploadCertificate` / `ModifyListener`（以及查询监听 / 证书所需只读权限）。
- 两家可只配其中一家；域名里的「DNS 服务商」选哪家就需要哪家凭证，同步目标按目标所属云平台取凭证。未配置时启动只告警，不影响自定义上传证书与本地 frpc。

## 从现有 frpc 部署迁移

FrpCert 会**完全接管** `frpc.toml`（每次替换前先由 `frpc verify` 校验，旧配置备份为 `frpc.toml.bak`）。容器不再预装 frpc：启动后到「穿透服务」页的版本下拉里选择合适版本点「安装并使用」下载安装即可，迁移完成后不再需要宿主机上原来的 frpc 进程。

1. **备份现有部署**（不要跳过）：把原部署目录（含 `frpc.toml` / certs / 启动脚本）打包备份，并记下 `serverAddr`、`serverPort`、`auth.token` 以及每个 `[[proxies]]` 的 `name` / `customDomains` / `localAddr` / `hostHeaderRewrite`。
2. **停掉旧 frpc**（systemd、supervisor 或旧容器）：避免两个 frpc 同时使用同一域名 / 端口连接 frps。
3. **准备 FrpCert**：按上方「快速开始」部署；首次可先在「系统设置」打开 staging 环境，用 staging 证书确认链路后再切正式环境。
4. **录入 frps 信息**：「穿透服务」页填写服务器地址 / 端口 / 认证 token；`loginFailExit` 建议保持关闭（由 FrpCert 守护重试）。
5. **录入域名与代理**：在「域名管理」逐个填写旧配置里的精确主域名、附加域名、后端 `localAddr` 与 Host 改写；保存后自动触发签发，启用且证书就绪的域名会纳入 `frpc.toml`。`tcp` / `udp` / `tcpmux` / `https2http` 等代理到「穿透服务」页的「自定义代理」中录入（内置常用模板；自有证书路径需位于容器 `./data` 挂载内）。
6. **切到正式证书**：关闭「系统设置」里的 staging 开关后，对每个域名点「续签」强制重签，用 `openssl x509 -in data/certs/<domain>/cert.pem -noout -issuer -dates -ext subjectAltName` 核对颁发者不是 `(STAGING)`。
7. **验证并收尾**：确认 `data/frpc.toml` 已生成、穿透服务页 frpc 运行中、`https://<domain>` 证书链正确后，停用 / 删除旧 frpc 服务。

**回滚**：`docker rm -f frpcert` 后，用第 1 步的备份恢复旧目录并重新拉起旧 frpc（旧 `frpc.toml` 与证书未被动过）。

> 迁移期间如遇 `frpc verify` 失败，FrpCert 不会替换现有配置和进程；错误会显示在穿透服务页的「最近应用」和日志里。泛域名写在 `customDomains` 里已在本地用 frpc 0.68.0 校验通过；如你的 frps / frpc 版本报错，可先只保留精确域名。

## 备份与恢复

所有运行时数据都在 `./data`（容器内 `/data`）：

| 路径 | 内容 |
|---|---|
| `data/app.db` | SQLite：设置、域名、事件、内部状态 |
| `data/certs/<domain>/` | 证书与私钥（`privkey.pem` 0600） |
| `data/acme/` | Let's Encrypt 账户密钥（`account-staging.json` / `account-prod.json`，0600） |
| `data/frpc.toml` / `data/frpc.toml.bak` | 生成的 frpc 配置与上一版备份（含 frps token，0600） |
| `data/nginx/` | 生成的 nginx 配置（`nginx.conf`）与日志（`logs/`） |
| `data/frpc/versions/`、`data/nginx/versions/` | 托管的 frpc / nginx 版本 |

`frpc.toml` 启动时会按数据库重新生成，不是必须备份；`app.db`、`certs/`、`acme/`（以及 `nginx/` 配置）是关键数据。

```bash
# 备份（建议先停服务，确保 SQLite WAL 合并）
docker stop frpcert
tar -czf frpcert-data-$(date +%F).tar.gz data/
docker start frpcert

# 恢复
docker stop frpcert
mv data data.broken.$(date +%s)
tar -xzf frpcert-data-<日期>.tar.gz
docker start frpcert
```

- `.env` 不在 `data/` 里（含 `SESSION_SECRET` 等启动参数），请单独用密码管理器备份，不要和备份包放在一起；云平台 API 凭证保存在 `data/app.db` 里（随 `data/` 一起备份）。
- 恢复后若域名显示「未签发」但 `certs/` 里有文件，点一次「续签」或等待调度器即可。
- 只复制 `data/app.db` 时（热备份），请用 `sqlite3 data/app.db ".backup backup/app.db"`，不要直接 `cp` 正在写入的 WAL 库。

## 环境变量

完整列表与顺序见 [`.env.example`](.env.example)。**规则：能在「系统设置」里改的一律放系统设置（存 SQLite），环境变量只保留启动前就必须确定的项**。

**必需**（缺一不可）：

| 变量 | 默认 | 说明 |
|---|---|---|
| `ADMIN_USER` | `admin` | 管理员用户名 |
| `ADMIN_PASSWORD` | — | 管理员密码，支持前缀（风格同 Spring Security）：`{argon2}$argon2id$...`（推荐，用 `frpcert hash-password` 生成）、`{noop}明文`，或直接写明文（无前缀，启动时现场 argon2 哈希，只留内存） |
| `SESSION_SECRET` | — | ≥32 字节随机串，签名会话 Cookie / CSRF；更换后所有已登录会话失效 |

**启动参数**（改完需重启容器）：

| 变量 | 默认 | 说明 |
|---|---|---|
| `LISTEN_ADDR` | `0.0.0.0:8100` | 管理页 / API 监听地址；本机 nginx 反代时可改 `127.0.0.1:8100` |
| `DATA_DIR` | `/data` | SQLite、证书、frpc.toml、托管版本等数据的根目录 |
| `BASE_PATH` | `/frpcert` | 访问路径前缀：默认面板挂在 `http://<主机>:8100/frpcert/`；设 `/` 挂到根路径；不能以 `/api` 开头；nginx 侧 `proxy_pass` 结尾不要加 `/`；Cookie `Path` 跟随前缀，根路径只保留 `/api/healthz` |
| `TZ` | `Asia/Shanghai` | 容器内时区（主要影响 frpc 日志时间） |

其余配置**全部在「系统设置」里改**（存在 `data/app.db`），没有环境变量兜底：云平台 API 凭证、ACME 邮箱与 staging 开关、提前续签天数（默认 30 天）、证书检查间隔（默认 12 小时）、Webhook 通知地址、事件日志保留天数（默认 90 天）、frps 连接与 token、frpc 传输 / 日志 / 自定义代理 / 版本与下载源、内置 nginx 配置等。旧的 `ALI_KEY`、`ALI_SECRET`、`TENCENT_SECRET_ID`、`TENCENT_SECRET_KEY`、`ACME_EMAIL`、`ACME_STAGING`、`RENEW_DAYS`、`CHECK_INTERVAL` 环境变量已移除，设置了也会被忽略。

密钥约定：`.env` 不进 Git；云 API 凭证只存「系统设置」（接口只返回是否已设置、不回显）；frps token / Webhook 地址存储但接口只返回「是否已设置」；私钥只写磁盘（0600），任何 API 都不返回；证书同步时私钥只在服务端调用云 API 时上传，错误消息与事件不含证书 / 私钥内容。

## 故障排查

| 现象 | 排查 |
|---|---|
| 点「续签」提示未配置 DNS API 凭证 | 到「系统设置 → 云平台 API 凭证」按域名所选 DNS 服务商填写凭证并保存（立即生效，无需重启） |
| 签发失败，状态显示「错误」 | 看域名「详情」里的最后错误和「日志列表」的 error 行；旧证书会保留。确认域名已接入所选 DNS 服务商、API 密钥有解析记录增删查权限、`_acme-challenge` TXT 未被占用 |
| 同步目标显示「同步失败」 | 在「域名管理」行内点「同步」看目标错误摘要：确认目标所属云平台的凭证已配置、权限足够、目标配置（加速域名 / SLB 或 CLB 实例与监听 / 地域）正确；修复后点「立即同步」即可，不影响本地证书与 frpc |
| 上传自定义证书报错 | 错误信息会说明原因（非 PEM / 已过期 / `证书 SAN 未覆盖` / `证书与私钥不匹配` 等）；证书链第一张必须是叶子证书，SEC1 私钥可先用 `openssl pkcs8 -topk8 -nocrypt` 转 PKCS#8。校验失败不会改动已有证书 |
| 「frpc 进程」显示未安装 / 未选择版本 | 到「穿透服务」页右上角版本下拉里挑选并点「安装并使用」；已选未安装时点「应用并重启」会自动下载安装 |
| 下载 frpc / nginx 很慢或失败 | 在版本下拉页脚「配置下载源」添加镜像源（如 `gh-proxy 加速`）并上移为首选，或恢复默认官方源；有代理时确认 `HTTP_PROXY` / `HTTPS_PROXY` / `NO_PROXY` 正确 |
| 登录返回 429 | 5 分钟内失败 5 次会锁定，等待提示的 `Retry-After` 秒数；重启服务可清空进程内计数 |
| 浏览器提示证书不受信任 | 仍在 staging 环境签发；关闭 staging 后对域名点「续签」强制重签 |
| 需要看详细日志 | `docker logs -f frpcert`（frpc 输出会被转发，token 脱敏为 `<redacted>`） |

更多故障处理见 [`docs/DEPLOY.md`](docs/DEPLOY.md) §6、[`docs/PITFALLS.md`](docs/PITFALLS.md) 与应用内「使用帮助」页。

## 开发

需要 Rust 1.96+、Node 24+。

```bash
cd web && npm install && npm run build && cd ..   # 必须先构建前端：后端用 rust-embed 嵌入 web/dist
cargo test --all-targets                          # 单元 + 集成测试
cargo run --bin frpcert -- serve                  # 读取 .env 启动，默认 0.0.0.0:8100
cd web && npm run dev                             # 前端热更新（Vite 把 /api 代理到 127.0.0.1:8100）
```

- 前端改完只需 `npm run build`，debug 构建的二进制运行时从磁盘读 `web/dist`，不用重编 Rust。
- 本地没有真实 frpc 时：把假脚本（`tests/frpc.rs` 里有示例）放到托管目录 `<DATA_DIR>/frpc/versions/0.68.0/frpc` 并加可执行权限。
- 出站请求会遵循 `HTTP_PROXY` / `HTTPS_PROXY` / `NO_PROXY` 环境变量与系统代理。
- staging 签发 spike（独立开发工具）：`cargo run --bin frpcert-spike -- --domain app.example.com --check-only`（AK/SK 从环境变量读取）。

**CLI 子命令**：

| 命令 | 说明 |
|---|---|
| `frpcert serve` | 启动管理面板（默认命令） |
| `frpcert hash-password` | 从标准输入读密码，输出 `{argon2}$argon2id$...`（直接填到 `ADMIN_PASSWORD`） |
| `frpcert healthcheck` | 请求本机 `/api/healthz`（容器健康检查用） |

目录结构、硬性规则见 [`AGENTS.md`](AGENTS.md)；开发标准见 [`docs/STANDARDS.md`](docs/STANDARDS.md)；踩坑记录见 [`docs/PITFALLS.md`](docs/PITFALLS.md)。

## 文档

| 文档 | 内容 |
|---|---|
| [`docs/DEPLOY.md`](docs/DEPLOY.md) | 部署手册：产物说明、发布流程、标准 Dockerfile 构建、备份恢复、常见故障 |
| [`docs/PLAN.md`](docs/PLAN.md) / [`docs/PROGRESS.md`](docs/PROGRESS.md) | 项目计划、架构契约与进度（开发维护用） |
| [`docs/STANDARDS.md`](docs/STANDARDS.md) / [`docs/PITFALLS.md`](docs/PITFALLS.md) | 开发标准与踩坑记录（开发维护用） |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | Git 分支、提交与版本规范 |
| [`AGENTS.md`](AGENTS.md) | 编码 agent 入口 |
| `docs/archive/` | 历史规划与进度快照 |

## 安全提示

- 管理页默认只在内网开放，远程访问请走 VPN；不要把管理页域名录入本面板（会被生成到公网可访问的 frpc 代理里）。
- `.env` 权限 0600，绝不提交到仓库或贴到聊天里；会话密钥、管理员密码等启动参数只从环境变量读取；云平台 API 凭证在系统设置里配置（只写不读、不进日志与事件）。
- `/data` 目录启动时收紧为 0700、私钥与 ACME 账户文件 0600、`frpc.toml` 及其 `.bak` 0600。
- 所有非 GET 的 `/api/*` 请求都要带 `X-CSRF-Token`；登录会话是 HttpOnly + SameSite=Lax 的签名 Cookie。
- frps token 只写不读；私钥不通过任何 API 返回；frpc 输出与错误消息里的 token 会脱敏为 `<redacted>`。
- `frpc.toml` 不会未经 `frpc verify` 就替换：任何配置变更都先校验，失败不动现有配置，启动失败自动回滚到 `.bak`。

## 开源协议

本项目（含代码、文档与配置模板）采用 **MIT License** 协议开源，详见根目录 [`LICENSE`](LICENSE)。
