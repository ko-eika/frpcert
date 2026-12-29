# FrpCert 踩坑记录

> 长期有效的坑与规避方式；新坑请按分类追加，写清「现象 → 原因 → 做法」。进度流水不写这里。

## 1. 构建与依赖

- **前端必须先构建**：后端用 `rust-embed` 嵌入 `web/dist`，`cargo build` 依赖它存在。改前端后 `cd web && npm run build`；debug 二进制运行时从磁盘读 `web/dist`，不必重编 Rust；release/容器构建必须重编。
- **无 `DATABASE_URL` / 离线 sqlx 数据**：SQL 全是运行时 `sqlx::query` / `query_as`，SQL 字符串必须是 `&'static str` 或 `QueryBuilder`（sqlx 0.9 不接受 `format!()` 出来的 `&String`）。
- **TLS provider**：`instant-acme` 与 `reqwest` 都关闭默认 aws-lc-rs 改用 ring（避免 cmake）。任何新建 reqwest 客户端 / 下载 frpc 的代码路径，用前必须调用 `crate::init_crypto()`，否则 panic「No rustls crypto provider is configured」。
- **代理环境**：`reqwest` 启用了 `system-proxy`，遵循 `HTTP_PROXY/HTTPS_PROXY/NO_PROXY`；网络错误用 `describe_error` 拼完整错误链。测 GitHub 下载前先 `curl -m 10 -IL https://github.com/fatedier/frp/releases` 确认不是代理抖动。
- **镜像**：`.cargo/config.toml` 用 rsproxy；npm 走 `--registry=https://registry.npmmirror.com`。
- **本机环境**：macOS arm64、Rust 1.96、Node 在 `~/.local/bin`、无 Docker；frpc / nginx 行为测试用 `tests/frpc.rs` / `tests/nginx.rs` 的假脚本（`#![cfg(unix)]`），不要依赖真实二进制。

## 2. Rust 后端

- **`Result<Json<T>, JsonRejection>` 作为 axum 提取器时必须是处理器最后一个参数**。
- **`instant-acme 0.8.6` 是 handle 式 API**（`Account::builder()` / `order.authorizations()` / `challenge(Dns01)` / `poll_ready` / `finalize_csr` / `poll_certificate`），不要按旧版方括号式 API 写。
- **`render_config` 签名是 `(settings, domains, custom_proxies, data_dir)`**，测试 / 调用不要漏 `&[]`。
- **测试事件分页**时先放一个托管 frpc 占位文件（后台 apply 会停在「未配置 frps」不额外写事件），避免异步事件干扰分页基准。
- **`Config` / `Settings` Debug 脱敏**：新增敏感字段必须手写 `Debug` 或在 `SettingsDebug` 里掩码；`ParsedFrpcConfig` 故意不派生 `Debug`（含 token / 代理原文）。
- **设置 `Option<String>` 语义**：`None` = 未写过，`Some("")` = 明确清除；`Settings::save` 跳过 `None`。
- **前端 `BASE_PATH`**：默认 `/frpcert`，`/` 表示根路径；会话 Cookie `Path` 跟随前缀，根路径只保留 `/api/healthz`；nginx 侧 `proxy_pass` 结尾不要加 `/`。

## 3. 证书签发（ACME / DNS-01）

- **传播检查逻辑**（`src/acme/dns01.rs`）：按权威 NS 主机名分组、所有 IP 并发查询；同组任一 IP 可见即该 NS 可见；权威 NS 只要求「应答过的 NS 都可见」（完全无应答的 NS 不阻塞）。不要把逻辑改回「展平所有 A/AAAA 并要求全部 IP 应答」——阿里云 NS 每个主机名有 8 个 A + 1 个 AAAA，无 IPv6 出口时必然超时 300s。读系统 DNS 用手动解析 `/etc/resolv.conf`（跳过带 `%` 的链路本地 IPv6）。
- 真实签发时阿里云权威节点 TTL 600 的旧值残留，TXT 全部变为新值可能需 1 分 45 秒左右，期间面板显示「签发中」属正常。
- **自定义上传证书**：校验 PEM、未过期、SAN 覆盖主域名 + 附加域名、公私钥匹配（PKCS#8 比 SPKI、PKCS#1 比模数、SEC1 比 `[1]` 公钥点）；写文件前先 `wait_idle(domain)` 避免被在途签发覆盖；`upload` 域名在 `trigger` / `issue_domain` / `needs_issue` 三处都要跳过；`renew` 对 upload 域名返回 400。
- **测试不要放真实私钥**：单测用合成 DER 或 rcgen 现生成密钥，端到端材料用 openssl 在 `/tmp` 生成。
- **cloud API**：腾讯云 TC3 签名有独立 Python 计算的固定向量单测，改签名必须保持向量通过；新增部署目标实现 `CloudDeployer` 分派并补 `tests/deploy.rs` 本地 mock，不访问真实云网络。
- 阿里云 CDN 证书同步真实接口为 `SetCdnDomainSSLCertificate`（`SSLProtocol=on` / `SSLPub` / `SSLPri` / `CertType=upload` / `CertName`），`SetDomainServerCertificate` 的必填参数是 `ServerCertificateStatus` 而非 `SSLProtocol`；实测 `InvalidDomain.NotFound` 表示域名未加入当前账号 CDN，不是代码 bug。

## 4. frpc 配置与版本

- **所有 frpc 都从 `<DATA_DIR>/frpc/versions/<x.y.z>/frpc` 运行**，无 `FRPC_BIN` 环境变量；镜像不预装 frpc，`frpc.version` 为空表示尚未选择版本（apply / 重启只报错不下载），选中未安装版本后 apply / 重启自动下载安装（`Actor::ensure_selected_installed`）。不要再引入 `FRPC_VERSION` / `FRP_DOWNLOAD_BASE` / `FRP_RELEASES_API` 或默认版本回落。
- **下载源**：`frpc.download_bases` / `frpc.releases_apis` 存系统设置，默认值 `DEFAULT_FRP_DOWNLOAD_BASE` / `DEFAULT_FRP_RELEASES_API` 为代码常量；`GET/PUT /api/settings` 走 `frpc.download = {bases, releases_apis, default_base, default_releases_api, customized}`；空数组 = 恢复默认；只改这两项不触发 `trigger_apply()`；事件只记键名不记 URL。**界面只暴露下载源**，版本列表源仅通过 API 生效。
- **源 URL 语义**：配置值是「仓库 releases 地址」（`https://github.com/fatedier/frp/releases`，或带镜像前缀 `https://gh-proxy.com/https://github.com/.../releases`，也兼容 `/releases/download` 前缀与 `api.github.com/repos/...`）；`resolve_source` 解析成下载前缀与 releases API，`Settings::load` / `view` 把 GitHub 源归一为 `.../releases` 展示，`customized` 按解析后的 `download_base` 等价比较；版本列表 API 由 `api::frpc::effective_releases_apis` 决定（显式配置 → 从源推导 → 回落默认）。
- **测试版本下载**：先在 `settings` 保存 `frpc.version` 并把 `frpc.download_bases` 指向本地 release 镜像（成功）或不可达地址（失败），不要访问真实 GitHub。
- **热重载条件**：`render_config` 生成 `webServer.{addr,port,user,password}`（`addr` 固定 `127.0.0.1`；端口存 `frpc.admin_port`，首次 apply 选空闲端口持久化；密码由 `SESSION_SECRET` 派生、不落库）。`Actor::apply` 仅在「子进程运行中 + 二进制未切换 + `[[proxies]]` 之前通用配置段相同 + 已加载证书内容未变（`cert_hashes` 逐路径比 sha256，新增/删除域名不算变化）」时执行 `frpc reload`，失败自动回退重启；证书内容变化、通用配置变化、切换版本、首次启动走重启 + 回滚。假 frpc 脚本要处理 `reload` 子命令（`exit 0`）。
- **`frpc.toml` 反向解析**：`auth.token` 为 `<redacted>` / 空 / 缺失表示保留现有 token，只有新明文才更新；受管 `web-<数字>` 不一致只给 warning 不写回；`config_view` 把 `auth.token` 与 `webServer.password` 都脱敏为 `<redacted>`；响应与事件只给键名与 `+a ~u -r` 计数。
- 自定义代理冲突规则：启用中的自定义代理之间名称 / 域名 / 子域 / `(协议, remotePort)` 不可重复，与受管域名双向校验（自定义侧 400、域名侧 409）；`[A-Za-z0-9_.-]{1,64}` 且不能是 `web-<数字>`。

## 5. 内置 Nginx

- **stream `access_log` 必须引用 `log_format` 定义的名字**（`log_format stream_basic '...'; access_log ... stream_basic;`），只写 `access_log path;` 真实 nginx 报 `[emerg] log format is not specified`（假 nginx 测不出）。
- **配置变更必须 SIGHUP 平滑重载**：面板可能正通过内置 nginx 反代访问（`https://<域名>/...`），停进程重启会切断触发保存的请求，frpc 报 `http: proxy error: EOF` 返回 502 / 504。`apply()` 在 nginx 已运行时发 SIGHUP，并校验出现新 worker（Linux 读 `/proc/<master>/task/<master>/children`）；`rollback()` 时旧 master 若仍存活也优先恢复备份 + 再发 HUP，只有 master 已退出才 spawn。
- **nginx 托管版本**：Ubuntu 26.04 / nginx.org 新包用 `data.tar.zst`（不是 xz），需 `ruzstd` 解压并保留 `data.tar.xz` / `.gz` / 明文分支；判断内建 stream 必须匹配独立 token `--with-stream`（`nginx -V` 的 stdout 与 stderr 都看，`--with-stream=dynamic` 不算）；下载后用临时文件跑 `nginx -v` 严格等于期望版本再原子替换；切换运行中版本会重启 nginx（前端延时多次刷新状态）。
- `detect_stream_module` 先查 `<DATA_DIR>/nginx/modules/ngx_stream_module.so`（测试注入用），再查系统路径 `/usr/lib/nginx/modules/ngx_stream_module.so`。
- 镜像里 `ubuntu:latest` 安装 nginx 时 `invoke-rc.d` 被 policy 拒绝启动是正常的；nginx 只按我们的 `-c` 配置运行。

## 6. 前端

- `n-input-number` 绑定值用 `number | null`。
- `n-layout` 内部有 `.n-layout-scroll-container`，做全高 flex 布局时要一并设为 `height:100%; display:flex; flex-direction:column`（见 `MainLayout.vue`），滚动才会只发生在内容区。
- `n-list-item` 的 `#suffix` 容易被主内容压扁，优先用整行 flex。
- `Frpc.vue`：`frpc.toml` 只在点击打开的弹窗中出现（无悬浮预览）；弹窗底部「解析到界面」保存设置不重启、「解析并应用」触发 apply。
- 切换 nginx 版本后经反代的面板可能断开，前端需延时多次刷新状态。
- 浏览器 e2e：无头 Chrome 需 `--no-sandbox`；Naive UI 下拉 / popconfirm 要用 CDP `Input.dispatchMouseEvent` 真实鼠标事件（`el.click()` 不生效）；in-app browser 的 Playwright `.click()` 会 3s 超时，改用 `tab.cua.click({x, y})`（先 `evaluate` 取 `getBoundingClientRect` 中心，视口外先 `scrollIntoView`），`fill` / `press("Enter")` 正常。

## 7. 部署与运行

- **不用 Docker Compose**：Compose v2 把环境变量转成 Go map 下发，容器 `Config.Env` 顺序每次重建随机；`docker run --env-file` 保持 `.env` 行顺序。`--env-file` 不去值外层引号，含 `$` / `{}` 的 `ADMIN_PASSWORD` 保留引号即可（`deploy.sh` 自动去掉）。
- 本地数据目录 `data/` 与 `.env` 不进 Git；不要把 `.env`、`data/`、私钥提交。
- 标准 `Dockerfile` 未在 Docker 环境完整构建；evo 使用 macOS 交叉编译 `x86_64-unknown-linux-musl` + 轻量 `image/Dockerfile`（`FROM ubuntu:latest`），见 `docs/DEPLOY.md`。
- **非 root 运行用 `uid/gid 9999`，不要用 10001**：EVO 宿主内核对容器内 UID 10000 及以上（实测 10000 / 10001 / 10002，1000 / 1001 / 9999 / 65534 正常）调用 `socket()` 返回 `EPERM`（`Operation not permitted`，即使 `--security-opt seccomp=unconfined --security-opt apparmor=unconfined` 仍如此），表现为 frpcert 监听 8100 失败、frpc 报 `listen tcp 127.0.0.1:<port>: socket: operation not permitted`、nginx `socket() 127.0.0.1:8443 failed (1: Operation not permitted)`。镜像内 `USER 9999:9999`，`deploy.sh` 先用 `--user 0:0` 临时容器 `chown -R 9999:9999 /data` 再以 `--user 9999:9999` 启动。
- **`image/` 里 `COPY` 的 CA 证书与时区文件必须可读**：宿主 `image/ca-certificates.crt`、`image/Shanghai` 权限为 0700，`COPY` 保留权限后非 root 读不到 `/etc/ssl/certs/ca-certificates.crt`，启动即 panic `Client::new(): reqwest::Error { kind: Builder, source: General("No CA certificates were loaded from the system") }`（退出码 101）；`image/Dockerfile` 已对这两个文件显式 `chmod 0644`，以后新增此类 COPY 文件同样处理。
