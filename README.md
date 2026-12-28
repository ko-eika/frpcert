# FrpCert

[![CI](https://github.com/ko-eika/frpcert/actions/workflows/ci.yml/badge.svg)](https://github.com/ko-eika/frpcert/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

给 frpc 用的域名、证书与 HTTPS 代理管理面板：在页面上添加域名和后端地址，自动申请 / 续签 Let's Encrypt 证书（DNS-01，阿里云云解析或腾讯云 DNSPod），证书更新后自动同步到阿里云 / 腾讯云 CDN、SLB、CLB，自动生成 `frpc.toml` 并守护 frpc。

- **后端**：Rust（axum + SQLite/sqlx + instant-acme + rcgen），单二进制，内嵌前端
- **前端**：Vue 3 + Vite + TypeScript + Naive UI
- **部署**：单容器直接运行镜像（`--network host`，不用 docker compose），数据统一放 `/data`

> **当前状态**（2026-12-28）：v1 全部功能已实现并在 evo 实机运行（`http://192.168.1.8:8090/frpcert/`，frpc 0.72.1 + 内置 nginx 1.30.9）。已完成：域名 / 证书（DNS-01 阿里云云解析与腾讯云 DNSPod、自定义上传）、云平台证书同步（阿里云 CDN/SLB、腾讯云 CDN/CLB）、frpc 配置生成与热重载、frpc / nginx 托管版本管理、内置 nginx 反代（HTTP 站点 + TCP 代理）、Webhook 通知与事件保留。真实环境已验证阿里云云解析生产签发，其余云 API 路径为本地 Mock 验证。
>
> 文档：**开发** [docs/STANDARDS.md](./docs/STANDARDS.md) · [docs/PITFALLS.md](./docs/PITFALLS.md) · [AGENTS.md](./AGENTS.md) · [CONTRIBUTING.md](./CONTRIBUTING.md)；**计划与进度** [docs/PLAN.md](./docs/PLAN.md) · [docs/PROGRESS.md](./docs/PROGRESS.md)；**部署** [docs/DEPLOY.md](./docs/DEPLOY.md)；历史归档 `docs/archive/`。

## 功能（v1 目标）

- 单管理员登录（argon2id 哈希 + HttpOnly 签名会话 Cookie + CSRF + 登录失败限速）
- 域名管理：新增 / 编辑 / 删除 / 启用开关；主域名 + 附加 SAN（可含 `*.example.com`）、后端 `localAddr`、可选 Host 改写、可选自定义 frpc 代理名称（默认 `web-<id>`，不能与其它域名或自定义代理重名）
- 证书：Let's Encrypt DNS-01（阿里云云解析 / 腾讯云 DNSPod，域名里选择 DNS 服务商）；剩余天数 ≤ 阈值自动续签；失败保留旧证书并展示错误
- **证书同步目标**（每个域名可配多个，按域名在「域名管理」行内点「同步」管理）：阿里云 CDN（`SetCdnDomainSSLCertificate`）、阿里云 SLB（`UploadServerCertificate` + `SetListenerAttribute`）、腾讯云 CDN（`UpdateCertificate`）、腾讯云 CLB（`UploadCertificate` + `ModifyListener`）；证书签发、续签或上传成功后自动同步，也可点「立即同步」手动触发；目标状态（待同步 / 已同步 / 同步失败 + 时间 + 原因）写回列表与事件日志，支持启停 / 编辑 / 删除；阿里云目标使用系统设置里的阿里云凭证，腾讯云目标使用腾讯云凭证（凭证只在系统设置里配置）
- **自定义上传证书**：新增域名时可选「自定义上传」直接带证书链 + 私钥，或随时在列表行内点「上传」替换/切换；上传内容会校验 PEM 格式、有效期、SAN 是否覆盖主域名与附加域名（支持 `*.example.com`）、以及**证书与私钥是否匹配**（PKCS#8 / PKCS#1 `RSA PRIVATE KEY` / SEC1 `EC PRIVATE KEY` 都支持），通过后原子写入 `<DATA_DIR>/certs/<域名>/`（私钥 0600）并自动重新应用 frpc；自定义上传的证书**不会自动续签**，到期前需重新上传，也可在编辑里切回自动签发
- frpc：按数据库生成 `frpc.toml` → `frpc verify` → 原子替换（保留 `.bak`）→ 仅代理/域名变化时 `frpc reload` 热重载（不重启进程、不断开连接），客户端通用配置或证书内容变化时重启 frpc；启动失败自动回滚；进程意外退出按退避重启。热重载用的 `webServer.*`（仅 127.0.0.1）由 FrpCert 自动生成、密码由 `SESSION_SECRET` 派生并在界面脱敏
- **内置 Nginx（可选开启，默认关闭，单独页面 `/nginx`）**：部署本项目即可同时完成 frpc + nginx 配置，不再需要单独的 nginx 容器。开启后，在「反代服务」页添加 **HTTP 站点**（域名必须来自「域名管理」）：按不同路径前缀反代到本机或局域网内其他机器的服务（例如 `app.koeika.cn` 的 `/` → `http://127.0.0.1:80`、`/music` → `http://192.168.1.20:4533`，可选去掉路径前缀 / 转发 WebSocket / 覆写 Host 头）；有启用站点的域名在 `frpc.toml` 里自动改指 `127.0.0.1:18080`（只绑回环，TLS 仍由 frpc 终止，nginx 不接触证书私钥），其余域名仍直连原后端。还支持 **TCP 端口代理**（nginx stream 模块）：把 `监听地址:端口` 转发到内网 `host:port`（如 `0.0.0.0:8443 → 192.168.1.5:3389` 远程桌面；`127.0.0.1` 仅本机 / 配合 frpc tcp 代理，`0.0.0.0` 暴露所有网卡）。配置全部由页面字段生成（不接受原始 nginx.conf 编辑），写入 `<DATA_DIR>/nginx/nginx.conf`（0600，保留 `.bak`），应用前先 `nginx -t` 校验、原子替换、对运行中的 nginx 发 `SIGHUP` 平滑重载（不打断经由 nginx 访问面板的请求），失败自动回滚配置与进程；进程意外退出指数退避重启；页面提供运行状态、HTTP 端口修改、`nginx.conf` 只读预览与错误 / 访问 / TCP 代理三类日志。运行镜像已内置 `nginx` 与 `libnginx-mod-stream`（默认使用系统 apt 版）；**nginx 版本管理**：「使用的 Nginx」下拉可在系统 nginx 与托管版本之间切换——下载源默认是 nginx.org Ubuntu 包目录（`nginx_<版本>-1~<codename>_<arch>.deb`，界面里可配多条按序回退，预设稳定版 / 主线版），实时索引 + 内置常用版本回退，下载后解包到 `<DATA_DIR>/nginx/versions/<x.y.z>/nginx` 并核对版本，支持「安装并使用 / 仅安装 / 手动输入版本号 / 卸载」，切换版本会先写入设置再应用配置（`nginx -t` 校验）并重启进程，失败自动回滚到原版本；正在使用中的版本不可删除；官方 nginx 包内建 stream 模块时自动不再写 `load_module`（系统 apt 版仍加载 `libnginx-mod-stream`）
- **通知与日志保留**：系统设置里可配置 Webhook 地址，在关键事件发生时推送消息——支持企业微信、钉钉、飞书群机器人（按地址自动识别消息格式）与通用 JSON Webhook；触发时机：所有错误事件（证书签发/续签失败、云平台同步失败、frpc 应用/重启失败等）、证书签发成功、证书到期提醒（到期前 7 天内每天一条，自定义上传证书也会提醒）。地址只写不读、保存后不回显，可点「发送测试通知」验证；事件日志保留天数可配（默认 90 天，1–3650），超过后后台自动清理。
- frpc 版本管理：源默认是仓库 releases 地址 `https://github.com/fatedier/frp/releases`（界面里可改成多条按顺序回退）；程序据此自动推出版本列表 API（获取失败回退内置常用版本；也可手动输入版本号）与下载地址（`/releases` → `/releases/download`；GitHub 解析不出来时用内置 GitHub API，来源列表与下载源都保存在系统设置里，不通过环境变量配置），按顺序回退下载官方 release（每个源都做 SHA-256 校验 → 解压 → `frpc -v` 核对版本 → 原子安装到 `<DATA_DIR>/frpc/versions/<x.y.z>/frpc`）、在 frpc 进程卡片的下拉里选用 / 卸载 / 手动输入版本安装；**首次启动不预装也不自动下载版本，需在版本下拉里挑选并下载（「安装并使用」/「安装并应用」）；选好之后，应用配置或重启 frpc 时若该版本未安装会自动下载安装并启动**（失败会在「最近应用」与事件里明确报错，不回退到其他版本）；下拉底部「配置下载源」弹窗以列表卡片管理下载源（增删/排序、常用预设一键添加或恢复默认，保存即生效，不影响 `frpc.toml`）；版本列表和下载地址都由源自动推导，不需要另外配置
- **穿透服务页**：集中查看 frpc 进程状态并应用/重启、编辑 frpc 客户端配置（frps 连接设置、`loginFailExit` 独立开关、`user`、`transport.*`（协议 / 连接池 / tcpMux / 心跳间隔 / 心跳超时 / TLS）、`log.level` / `log.to` / `log.maxDays` / `log.disablePrintColor`）、管理**自定义代理**、frpc 版本管理；**自定义代理**以完整 `[[proxies]]` TOML 块为单位保存（保留注释），用于「域名管理」无法表达的代理类型（`tcp`/`udp` 端口映射、`tcpmux`、`https` + `https2http` 自带证书路径 + `requestHeaders` 等），内置 TCP / UDP / HTTPS 自有证书 / TCPMUX 模板，与受管代理（名称默认 `web-<id>`，可在「域名管理」编辑里自定义代理名称）一起渲染，名称/域名/端口冲突会被拒绝；页面中的**代理配置**卡片把全部 `[[proxies]]` 列在同一张列表里（标签 `自动生成` / `自定义` 与 `https` / `https2http` / `tcpmux` 等类型标签排在代理名右侧）：**自动生成**由启用且证书文件存在的域名生成，可在卡片里启用 / 停用并与域名管理记录同步，其余只读，调整请去「域名管理」；**自定义**操作按钮统一在右侧（启用 / 停用 / 编辑 / 删除）；右上角 `frpc.toml` 弹窗可查看 / 编辑整份配置（`auth.token` 脱敏）并解析回界面；系统设置页负责**云平台 API 凭证**（阿里云 AK/SK、腾讯云 SecretId/SecretKey，密钥只写不读、保存即生效，显示来源与是否已配置）、ACME 与续签策略（含**证书检查间隔**，改后调度器立即按新间隔运行），并提供**配置引导**（6 步清单：部署环境 → 连接 frps → frpc 版本与进程 → 添加域名 → 云平台 API 凭证 → 签发环境与续签策略，每步实时状态 + 跳转）、**启动配置（.env）**（只读展示监听地址 / 访问路径 / 数据目录 / 管理员账号等启动参数）与「配置在哪改」速查（引导与说明已迁到「使用帮助」页；系统设置页另含**通知与日志**：Webhook 通知与事件保留天数）
- 状态与事件：frpc 运行状态/版本/最近应用、每域名证书状态与剩余天数、日志列表（按保留天数自动清理；首页 / 域名管理 / 穿透服务 / 反代服务 / 系统设置 / 日志列表 / 使用帮助 七个菜单，长说明统一收进「?」图标悬浮提示；系统设置页的配置引导与说明已迁到帮助页）
- **使用帮助页**（`/help`）：内置文档——它会做什么 / 不会做什么、五步上手、页面导览、证书两种方式对比与上传校验、证书状态含义、frpc 配置变更流程 / 版本与下载源 / 自定义代理、环境变量速查、部署备份与迁移、可搜索的常见问题（14 条）、安全须知与当前限制；桌面端左侧 sticky 目录（滚动高亮 + 点击跳转），窄屏目录收成标签，表格在窄屏改为横向滚动

## 快速开始（直接运行 Docker 镜像，部署在 Linux 服务器）

```bash
cp .env.example .env && chmod 600 .env

docker build -t frpcert:latest .
read -s "?管理员密码: " PW; printf %s "$PW" | docker run --rm -i frpcert:latest hash-password   # 输出（含 {argon2} 前缀）填到 ADMIN_PASSWORD
openssl rand -hex 32                                                                            # 填到 SESSION_SECRET
# 再编辑 .env：填启动参数（ADMIN_*、SESSION_SECRET 等），其余按需；云 API 凭证、ACME、检查间隔等启动后在「系统设置」里填

./deploy.sh
```

`deploy.sh` 会构建镜像并执行 `docker run -d --name frpcert --restart unless-stopped --network host --env-file <去引号后的 .env> -v $(pwd)/data:/data --health-cmd ... frpcert:latest`。之后更新或重建都执行 `./deploy.sh`（先 `docker rm -f frpcert` 再启动）。

打开 `http://<宿主机内网IP>:8090/frpcert/`（默认 `BASE_PATH=/frpcert`；设 `BASE_PATH=/` 可改回根路径），用 `ADMIN_USER`（默认 `admin`）+ 你设的密码登录 → 到「穿透服务」填 frps 地址 / 端口 / token 并确认 frpc 版本 → 到「系统设置 → 云平台 API 凭证」填云平台密钥 → 到「域名管理」添加域名。

- 管理页监听 `0.0.0.0:8090`，**由宿主机防火墙限制只允许内网访问**；不要把管理页通过 frpc 暴露到公网。
- 容器使用 `--network host`（frpc 需要访问宿主机上的 `127.0.0.1:<port>` 后端服务）；frps 留在阿里云 ECS，`vhostHTTPSPort = 443`。
- 不要用 docker compose 启动：Compose v2 会把环境变量转成 map 再下发，容器内环境变量顺序每次重建随机；`docker run --env-file` 会保留 `.env` 行顺序（「必需 → 启动参数」，共 7 项），Docker UI 里顺序固定、方便查找修改。
- 数据都在 `./data`（容器内 `/data`）：`app.db`、`frpc.toml`、`frpc.toml.bak`、`certs/<domain>/`、`acme/`、`frpc/versions/`（托管 frpc 版本）。**备份整个 `data/` 目录即可**。
- v1 容器以 root 运行（便于直接挂载 `./data`）；需要非 root 时用 `--user 1000:1000` 并先 `chown` 数据目录。

### 云 API 权限

在「系统设置 → 云平台 API 凭证」填写（保存后立即生效、无需重启；凭证只存系统设置，没有环境变量兜底）：

- **阿里云**（AccessKey ID / AccessKey Secret）：专用 RAM 用户，至少允许 `alidns:DescribeDomainRecords`、`alidns:AddDomainRecord`、`alidns:DeleteDomainRecord`（云解析 DNS-01；有 `alidns:GetMainDomainName` 更好，没有会自动逐级探测托管主域名）。需要同步到阿里云 CDN / SLB 时，再授予对应权限：CDN 的 `cdn:SetCdnDomainSSLCertificate`（RAM 操作名；需主账号先开通 CDN 服务并把该域名添加为加速域名），SLB 的 `slb:UploadServerCertificate` / `slb:SetListenerAttribute` 等。
- **腾讯云**（SecretId / SecretKey）：建议专用 CAM 子账号。DNSPod 需要 `DescribeDomain` / `DescribeRecordList` / `CreateRecord` / `DeleteRecord`；同步到腾讯云 CDN 需要 `UpdateCertificate`，同步到 CLB 需要 `UploadCertificate` / `ModifyListener`（以及查询监听 / 证书所需只读权限）。
- 两家可只配其中一家；域名里的「DNS 服务商」选哪家就需要哪家凭证，同步目标也按目标所属云平台取凭证。未配置时启动只告警，不影响自定义上传证书与本地 frpc；面板里清除已保存凭证后即停用。

## 本地开发

需要 Rust 1.96+、Node 24+（本机 Node 装在 `~/.local/bin`）。

```bash
cd web && npm install && npm run build && cd ..   # 必须先构建前端：后端用 rust-embed 嵌入 web/dist，cargo build 依赖它
cargo test --all-targets                          # 单元 + 集成测试
cargo run --bin frpcert -- serve                  # 读取 .env 启动，默认 0.0.0.0:8090
cd web && npm run dev                             # 前端热更新（Vite 把 /api 代理到 127.0.0.1:8090）
```

- 前端改完只需 `npm run build`，debug 构建的二进制运行时从磁盘读 `web/dist`，不用重编 Rust。
- 本地没有真实 frpc 时：把假脚本（`tests/frpc.rs` 里有示例）放到托管目录 `<DATA_DIR>/frpc/versions/0.68.0/frpc` 并加可执行权限；运行时不再读取 `FRPC_BIN`。
- 「穿透服务」页可从 GitHub releases 获取可用版本并下载校验安装（默认源 `https://github.com/fatedier/frp/releases`）。网络不通时不必重启：在版本下拉页脚点「配置下载源」，添加镜像/加速前缀源（如预设的 `gh-proxy 加速`：`https://gh-proxy.com/https://github.com/fatedier/frp/releases`）并上移为首选即可；默认的 GitHub 官方与版本列表 API 是代码内置常量，不再需要环境变量。出站请求会遵循 `HTTP_PROXY` / `HTTPS_PROXY` / `NO_PROXY` 环境变量与系统代理。
- staging 签发 spike（独立开发工具，与主程序配置无关）：`cargo run --bin frpcert-spike -- --domain app.example.com --check-only`（AK/SK 从环境变量 `.env` 的 `ALI_KEY` / `ALI_SECRET` 读取）。

### CLI 子命令

| 命令 | 说明 |
|---|---|
| `frpcert serve` | 启动管理面板（默认命令） |
| `frpcert hash-password` | 从标准输入读密码，输出 `{argon2}$argon2id$...`（已带编码前缀，直接填到 `ADMIN_PASSWORD`） |
| `frpcert healthcheck` | 请求本机 `/api/healthz`（容器健康检查用） |

## 环境变量

完整列表与顺序见 [.env.example](./.env.example)。**规则：能在「系统设置」里改的一律放系统设置（存 SQLite），环境变量只保留启动前就必须确定的项**；所有配置以 `.env.example` 的 7 项为准：

**必需**（缺一不可）：

| 变量 | 默认 | 说明 |
|---|---|---|
| `ADMIN_USER` | `admin` | 管理员用户名 |
| `ADMIN_PASSWORD` | — | 管理员密码，支持前缀（风格同 Spring Security）：`{argon2}$argon2id$...` argon2 哈希（推荐，`frpcert hash-password` 生成）、`{noop}明文`，或直接写明文（无前缀，启动时现场 argon2 哈希，只留内存） |
| `SESSION_SECRET` | — | ≥32 字节随机串，签名会话 Cookie / CSRF；更换后所有已登录会话失效 |

**启动参数**（改完需重启容器）：

| 变量 | 默认 | 说明 |
|---|---|---|
| `LISTEN_ADDR` | `0.0.0.0:8090` | 管理页 / API 监听地址；本机 nginx 反代时可改 `127.0.0.1:8090` |
| `DATA_DIR` | `/data` | SQLite、证书、frpc.toml、托管 frpc 版本的根目录 |
| `BASE_PATH` | `/frpcert` | 访问路径前缀：默认面板挂在 `http://<主机>:8090/frpcert/`；设成 `/` 挂到根路径（或别的子路径，不能以 `/api` 开头）；nginx 侧 `proxy_pass` 结尾不要加 `/`；会话 Cookie 的 `Path` 跟着前缀走，根路径只保留 `/api/healthz` |
| `TZ` | `Asia/Shanghai` | 容器内时区（主要影响 frpc 日志时间） |

其余配置**全部在「系统设置」里改**，没有环境变量兜底（也都存在 `data/app.db`）：云平台 API 凭证（阿里云 / 腾讯云）、ACME 邮箱与 staging 开关、提前续签天数（默认 30）、证书检查间隔（默认 12 小时）、Webhook 通知地址、事件日志保留天数（默认 90 天）、frps 连接与 token、frpc 传输 / 日志 / 自定义代理 / 版本与下载源。旧的 `ALI_KEY`、`ALI_SECRET`、`TENCENT_SECRET_ID`、`TENCENT_SECRET_KEY`、`ACME_EMAIL`、`ACME_STAGING`、`RENEW_DAYS`、`CHECK_INTERVAL` 环境变量已移除，设了也会被忽略。

密钥约定：`.env` 不进 Git；云 API 凭证只存「系统设置」（SQLite，接口只返回是否已设置、不回显；客户端 `Debug` 已脱敏）；frps token / Webhook 地址存数据库但 API 只返回「是否已设置」（`Settings` Debug 脱敏，事件与日志不含地址或 token）；私钥只写磁盘（0600），任何 API 都不返回；证书同步时私钥只在服务端调用云 API 上传，错误消息与事件不含证书 / 私钥内容。

## 目录结构

```
src/                 Rust 后端
  acme/              CertProvider 抽象 + 多 DNS 服务商（阿里云云解析 alidns.rs / 腾讯云 DNSPod dnspod.rs）+ DNS-01 传播检查 + instant-acme 实现 + 证书落盘
  deploy/            证书同步目标（DeployManager、aliyun.rs CDN/SLB、tencent.rs CDN/CLB）
  api/               HTTP 路由与处理器（auth / overview / domains / deploy / settings / events / frpc / 静态资源）
  bin/spike.rs       staging 签发 spike 二进制（frpcert-spike）
  auth.rs certs.rs config.rs custom_proxies.rs db.rs domains.rs events.rs frpc.rs frpc_config.rs frpc_versions.rs nginx.rs nginx_versions.rs settings.rs tencent.rs main.rs lib.rs
web/                 Vue3 前端（src/{api,stores,router,layouts,components,views}）
migrations/          SQLite 迁移（0001_init → 0002_custom_proxies → 0003_domain_cert_source → 0004_domain_proxy_name → 0005_dns_provider_and_deploy_targets → 0006_nginx）
docs/PLAN.md         计划：目标、架构、数据模型、API、安全基线、里程碑与路线图
docs/PROGRESS.md     进度：当前状态、已完成功能、部署现状、已知限制、下一步
docs/DEPLOY.md       部署手册：evo 发布流程、交叉编译、备份/恢复、故障排查
docs/STANDARDS.md    开发标准：构建、后端、前端、安全基线、项目特例与豁免
docs/PITFALLS.md     踩坑记录：构建 / 后端 / ACME / frpc / nginx / 前端 / 部署
docs/archive/        历史归档（原始规划稿、月度进度流水，索引见 archive/README.md）
tests/               集成测试（api.rs、certs.rs、deploy.rs、frpc.rs、frpc_versions.rs、nginx.rs、nginx_versions.rs；fixtures/ 为 zstd 夹具）
Dockerfile · deploy.sh · .dockerignore · .env.example
AGENTS.md            编码 agent 入口（自包含：规则、命令、文件导览）
CONTRIBUTING.md      Git 分支、提交与版本规范
LICENSE              MIT 开源协议
.github/             GitHub Actions CI 与 PR 模板
```

## 从现有 frpc 部署迁移

FrpCert v1 会**完全接管** `frpc.toml`（每次替换前先由 `frpc verify` 校验，旧配置备份为 `frpc.toml.bak`）。
容器镜像不再预装 frpc：启动后到「穿透服务」页的版本下拉里挑选合适的版本点「安装并使用」下载安装即可（会自动校验 SHA-256 并核对版本）。迁移完成后不再需要宿主机上原来的 frpc 进程。

1. **备份现有部署**（不要跳过）：

   ```bash
   # 把 <旧部署目录> 换成现有 frpc 所在目录（含 frpc.toml / certs / 启动脚本等）
   tar -czf frpc-backup-$(date +%F).tar.gz -C <旧部署目录的上级> <旧部署目录名>
   ```

   记下旧 `frpc.toml` 里的 `serverAddr`、`serverPort`、`auth.token`，以及每个 `[[proxies]]` 的
   `name` / `customDomains` / `localAddr` / `hostHeaderRewrite`（如果有）。

2. **停掉旧 frpc**（systemd、supervisor 或旧容器）：避免两个 frpc 同时用同一域名 / 同一端口连 frps。

3. **准备 FrpCert**：按上面「快速开始」生成 `.env` 并 `./deploy.sh`。首次先在「系统设置」里打开
   staging 环境，用一张 staging 证书确认链路通了再切正式环境（见第 6 步）。

4. **在「设置」页录入 frps 信息**：服务器地址 / 端口 / 认证 token 按旧 `frpc.toml` 填写；
   `loginFailExit` 建议保持关闭（由 FrpCert 守护重试）；ACME 邮箱可选。

5. **在「域名管理」逐个录入旧配置里的 proxy**：
   - 主域名：该 proxy 的第一个精确域名（`customDomains` 里不能是 `*.example.com`）；
   - 附加域名：其余精确域名 + 泛域名，逗号分隔（例如 `www.example.com,*.example.com`）；
   - 后端地址 `localAddr`：照抄（如 `127.0.0.1:8080`）；
   - Host 改写：旧配置的 `hostHeaderRewrite`，没有就留空；
   - 保存后 FrpCert 自动触发签发，页面状态由「签发中」变为「有效」，并把该域名纳入 `data/frpc.toml`。
     未选「启用」的域名不会生成代理；没有证书的启用域名会被跳过，直到证书就绪。

   > 旧配置里除了 `https` 域名代理之外的 `[[proxies]]`（`tcp`/`udp` 端口映射、`tcpmux`、`https` + `https2http` 自带证书路径与 `requestHeaders` 等）不在「域名管理」里录入：到「穿透服务」页的**自定义代理**卡片新增（有 TCP / UDP / HTTPS 自有证书 / TCPMUX 模板），逐条录入「自定义代理」。自有证书的 `crtPath`/`keyPath` 是容器内路径（如 `/data/certs/...`），请确认文件存在于 `./data` 挂载内。

6. **切到正式证书**：staging 验证通过后，把系统设置页「使用 staging 环境」关掉，然后对每个域名点「续签」强制重签；用
   `openssl x509 -in data/certs/<domain>/cert.pem -noout -issuer -dates -ext subjectAltName`
   核对颁发者不是 `(STAGING)`。

7. **验证**：`data/frpc.toml` 由 FrpCert 生成，可在容器内执行
   `docker exec frpcert frpc verify -c /data/frpc.toml`；穿透服务页「frpc 进程」应显示运行中，
   并确认 `https://<domain>` 证书链与域名正确。确认无误后停用/删除旧 frpc 服务。

**回滚**：`docker rm -f frpcert`，停掉 FrpCert，用第 1 步的备份恢复旧目录并重新拉起旧 frpc 即可（旧 `frpc.toml` 与证书未被动过）。

> 迁移期间如遇 `frpc verify` 失败，FrpCert 不会替换现有配置和进程；错误会显示在穿透服务页的「最近应用」和日志列表里。
> 泛域名写在 `customDomains` 里已在本地用 frpc 0.68.0 的 `frpc verify` 校验通过（见 `docs/PROGRESS.md` §3 M6）；如你的 frps 或 frpc 版本校验报错，先只保留精确域名。

## 备份与恢复

所有运行时数据都在 `./data`（容器内 `/data`）：

| 路径 | 内容 |
|---|---|
| `data/app.db` | SQLite：设置、域名、事件、内部状态 |
| `data/certs/<domain>/` | 证书与私钥（`privkey.pem` 0600） |
| `data/acme/` | Let's Encrypt 账户密钥（`account-staging.json` / `account-prod.json`，0600） |
| `data/frpc.toml` / `data/frpc.toml.bak` | 生成的 frpc 配置与上一版备份（含 frps token，0600） |

`frpc.toml` 启动时会按数据库重新生成，不是必须备份；`app.db`、`certs/`、`acme/` 是关键数据。

```bash
# 备份（建议先停服务，确保 SQLite WAL 合并；短暂停服最稳妥）
docker stop frpcert
tar -czf frpcert-data-$(date +%F).tar.gz data/
docker start frpcert

# 恢复
docker stop frpcert
mv data data.broken.$(date +%s)
tar -xzf frpcert-data-<日期>.tar.gz          # 还原出 data/
docker start frpcert
```

- `.env` 不在 `data/` 里（含 `SESSION_SECRET` 等启动参数），请单独用密码管理器备份，不要和备份包放在一起；云平台 API 凭证保存在 `data/app.db` 里（随 `data/` 一起备份）。
- 恢复后若域名显示「未签发」但 `certs/` 里有文件，点一次「续签」或等待调度器即可；登录会话会用新 `SESSION_SECRET` 重新签发。
- 只复制 `data/app.db` 时（热备份），请用 `sqlite3 data/app.db ".backup backup/app.db"`，不要直接 `cp` 正在写入的 WAL 库。

## 故障排查

| 现象 | 排查 |
|---|---|
| 点「续签」提示未配置 DNS API 凭证 | 到「系统设置 → 云平台 API 凭证」按域名所选 DNS 服务商填写凭证并保存（立即生效，无需重启；凭证只在系统设置里配置） |
| 签发 / 同步一直报「未配置…凭证」 | 先看「系统设置 → 云平台 API 凭证」的状态标签：是不是只填了某一项（需要 ID 与 Secret 同时存在）、或之前点了「清除已保存的凭证」；启动日志也会提示哪家未配置 |
| 签发失败，状态显示「错误」 | 看域名「详情」里的最后错误和「日志列表」的 error 行；旧证书会保留。确认域名已接入所选 DNS 服务商（阿里云云解析 / 腾讯云 DNSPod）、API 密钥有解析记录增删查权限、`_acme-challenge` TXT 未被占用 |
| 同步目标显示「同步失败」 | 在「域名管理」行内点「同步」看目标上的错误摘要（完整错误也会进日志列表）：确认「系统设置 → 云平台 API 凭证」里目标所属云平台的凭证已配置、权限足够、目标配置（加速域名 / SLB 或 CLB 实例与监听 / 地域）正确；修复后点「立即同步」或重新保存目标即可，不影响本地证书与 frpc |
| 证书状态一直是「未签发」 | 该域名未启用、未配置 provider，或签发还在进行（每 15s 轮询刷新）；可看日志列表是否有「证书签发成功/失败」 |
| 上传自定义证书报错 | 错误信息会说明原因：不是 PEM / base64 非法、证书已过期、`证书 SAN 未覆盖：…`（证书链第一张必须是叶子证书，且 SAN 要包含主域名与附加域名）、`证书与私钥不匹配`（私钥与证书不是同一对；SEC1 私钥缺公钥字段时按提示用 `openssl pkcs8 -topk8 -nocrypt` 转成 PKCS#8）。校验失败不会改动已有证书 |
| 自定义上传的域名点「续签」被拒绝 | 这是预期行为：自定义上传的证书不参与自动签发/续签，到期前请在列表行内点「上传」重新上传；想改回自动签发，在「编辑」里勾选「保存时改为自动签发」 |
| 「frpc 进程」显示 frpc 未安装 / 未选择版本 | 尚未选择版本时到「穿透服务」页右上角版本下拉里挑选并点「安装并使用」（「安装并应用」）；已选版本但托管目录 `<DATA_DIR>/frpc/versions/<选中版本>/frpc` 下没有文件时，下拉里点「安装并应用」或直接点「应用并重启」触发自动下载安装；**frpc 代理/域名变化自动热重载**（`frpc.toml` 自动带 127.0.0.1 的 `webServer.*`，仅代理变化时 `frpc reload` 不重启进程，通用配置 / 证书内容变化或切换版本时重启，热重载失败自动回退重启）；首次使用不会自动下载任何版本 |
| 下载 frpc 很慢 / 失败（超时、`tunnel error`、`error sending request`） | 看「最近应用」或事件里的具体原因（会带上是哪个源、校验文件还是压缩包失败、错误链）。在版本下拉页脚「配置下载源」里添加 `gh-proxy 加速` 等镜像源并上移为首选，或恢复默认 GitHub 官方；如果部署环境有代理，确认 `HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY` 正确（请求会走它们） |
| 下载源看起来不是 GitHub（例如显示 `127.0.0.1:8077` 等本地地址） | 之前在「配置下载源」里保存过自定义源：页脚会显示当前摘要（多源时提示「等 N 个源（按顺序回退）」），打开弹窗点「恢复默认」即可回到内置 GitHub 官方源；`GET /api/settings` 的 `frpc.download.customized` 可程序化确认 |
| 修改域名/设置后 frpc 未更新 | 看穿透服务页「最近应用」消息；verify 失败或无证书的启用域名会被跳过并在消息里列出 |
| 自定义代理保存后未出现在 `frpc.toml` / 报冲突 | 检查该代理是否已启用（停用的不会渲染）；日志列表会记录新增/修改/删除；名称不能是 `web-<数字>`、类型与必填字段要符合（如 `tcpmux` 需 `multiplexer = "httpconnect"`、`https2http` 需 `crtPath`/`keyPath`）；域名不能与「域名管理」重复，启用中的自定义代理之间域名/端口/子域不能重复，冲突会返回 400/409 并说明被谁占用 |
| 登录返回 429 | 5 分钟内失败 5 次会锁定，等待提示的 `Retry-After` 秒数；重启服务可清空进程内计数 |
| 浏览器提示证书不受信任 | 还在 staging 环境签的证书；关闭 staging 后对域名点「续签」强制重签 |
| 需要看详细日志 | `docker logs -f frpcert`（tracing 输出；frpc 的 stdout/stderr 以 `target=frpc` 转发，token 会被替换为 `<redacted>`） |
| Docker UI 里环境变量顺序不固定 / 分组乱 | 本项目直接用 `docker run --env-file` 启动（`./deploy.sh` 已封装），容器内环境变量顺序与 `.env` 行顺序一致，按「必需 → 启动参数」两组共 7 项；不要用 Docker Compose 重建（Compose v2 会把环境变量转成 map 再下发，顺序每次随机）。`--env-file` 不会去掉值外层引号，含 `$` 的 `ADMIN_PASSWORD`（如 `{argon2}$argon2id$...`）保留引号即可（`deploy.sh` 会自动去掉，见 `docs/DEPLOY.md` §3.3） |

## 安全提示

- 管理页默认只在内网开放，远程访问请走 VPN；不要把管理页域名录入本面板（会被生成到公网可访问的 frpc 代理里）；
- `.env` 权限 0600，绝不提交到仓库或贴到聊天里；会话密钥、管理员密码等启动参数只从环境变量读取；云平台 API 凭证在系统设置里配置（存数据库、只写不读、不进日志与事件），接口与事件均不回显；
- `/data` 目录启动时收紧为 0700、私钥与 ACME 账户文件 0600、`frpc.toml` 及其 `.bak` 0600；
- 所有非 GET 的 `/api/*` 请求都要带 `X-CSRF-Token`；登录会话是 HttpOnly + SameSite=Lax 的签名 Cookie；
- frps token 只写不读（API 只返回是否已设置）；私钥不通过任何 API 返回；frpc 输出与错误消息里的 token 会脱敏为 `<redacted>`；
- `frpc.toml` 不会未经 `frpc verify` 就替换：任何配置变更都先校验，失败不动现有配置，启动失败自动回滚到 `.bak`。

## 开源协议

本项目（含代码、文档与配置模板）采用 **MIT License** 协议开源，详见根目录 [`LICENSE`](LICENSE)。

- 可自由使用、复制、修改、合并、发布、分发、再许可和销售，需保留版权与许可声明；
- GitHub 仓库的 License 字段应显示 `MIT`（SPDX 标识）；
- 软件按「原样」提供，不含任何明示或默示担保。
