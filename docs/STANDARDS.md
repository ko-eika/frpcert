# FrpCert 开发标准

> FrpCert 仓库内自包含的开发标准（不依赖仓库外任何规范文档）。编码 agent 的入口是 [`../AGENTS.md`](../AGENTS.md)；踩坑见 [`PITFALLS.md`](./PITFALLS.md)；计划见 [`PLAN.md`](./PLAN.md)；进度见 [`PROGRESS.md`](./PROGRESS.md)；Git 规则见 [`../CONTRIBUTING.md`](../CONTRIBUTING.md)。

## 1. 形态与仓库结构

单二进制、单容器：Rust 后端内嵌 Vue 前端，所有运行数据在 `DATA_DIR`（默认 `/data`）。

```
frpcert/
├── Cargo.toml / Cargo.lock        # 根 crate（lib frpcert + bin frpcert + bin frpcert-spike）
├── src/                           # 后端（acme/ deploy/ api/ 模块与单文件模块）
├── migrations/                    # 编号 SQL 迁移 0001~0006（sqlx::migrate!）
├── tests/                         # 集成测试与夹具（api/certs/deploy/frpc/frpc_versions/nginx/nginx_versions）
├── web/                           # 前端（src/{api,stores,router,layouts,components,views}）
├── docs/                          # PLAN / PROGRESS / DEPLOY / STANDARDS / PITFALLS / archive
├── Dockerfile · deploy.sh · .dockerignore · .env.example
├── AGENTS.md · CONTRIBUTING.md · README.md
```

- 仓库布局必须保持上述统一形态：**不要**新建 `server/`、`client/` 目录或 npm workspaces；前端始终在 `web/`。
- 运行数据目录（`data/`）与 `.env` 已被 gitignore，绝不提交。

## 2. 构建与依赖

```bash
cd web && npm ci && npm run build && cd ..   # 必须先构建前端（rust-embed 嵌入 web/dist）
cargo test --all-targets --locked            # 全部测试
cargo clippy --all-targets --locked -- -D warnings   # 保持 0 告警
cargo fmt --all -- --check                   # 格式检查（已全量格式化，CI 门禁）
cd web && npm run typecheck                  # vue-tsc（npm run build 已包含）
```

- Rust edition 2024；axum 0.8、tokio 1、sqlx 0.9（runtime SQL，无离线元数据）、rust-embed、instant-acme 0.8.6（`default-features = false` + ring）、reqwest 0.13（`rustls-no-provider` + `system-proxy`）、rcgen、x509-parser、toml、tracing。
- **TLS 加密 provider 必须是 ring**：任何构造 reqwest 客户端 / 下载 frpc 或 nginx 的代码路径，用前必须先调用 `crate::init_crypto()` 安装 ring 为 rustls 默认 provider，否则 panic「No rustls crypto provider is configured」。
- 前端：Vue 3 + TypeScript + Vite + Naive UI + Pinia + vue-router + axios（版本要求 Node 24+ / Rust 1.96+）。
- 依赖镜像：`.cargo/config.toml` 使用 rsproxy；npm 可用 `--registry=https://registry.npmmirror.com`。

## 3. 后端规范

### 3.1 模块与启动

- `src/lib.rs` / `src/main.rs`：CLI（`serve` / `hash-password` / `healthcheck`）、`init_crypto()`、启动 apply、优雅退出。
- 业务模块单文件（`auth.rs` `certs.rs` `domains.rs` `settings.rs` `events.rs` `frpc.rs` `frpc_config.rs` `frpc_versions.rs` `nginx.rs` `nginx_versions.rs` `custom_proxies.rs` `notify.rs` `tencent.rs`），子目录按域拆分（`acme/` `deploy/` `api/`）。
- 异步后台任务由 actor / manager 承接（`CertManager`、`DeployManager`、`Notifier`、frpc actor、`NginxManager`），对外暴露 `AppState` 注入点（`with_provider` / `with_provider_and_deployer` / `with_deployer`）供测试替换 Mock。

### 3.2 路由、认证与 CSRF

- 所有业务路由挂在 `/api` 下；除 `healthz` / 登录等明确白名单外，处理器必须使用 `Authed` 提取器（校验会话 + 非 GET 请求的 `X-CSRF-Token`）。
- 会话：HttpOnly + SameSite=Lax 签名 Cookie（`Path` 跟随 `BASE_PATH`），令牌 / 签名基于 `SESSION_SECRET`；登录失败限速（5 次 / 5 分钟，返回 429 + `Retry-After`）。
- 管理员密码支持 Spring Security 风格前缀：`{argon2}$argon2id$...`（直接校验）、`{noop}明文`、无前缀明文（启动时现场 argon2 哈希，只留内存）；`ADMIN_PASSWORD_HASH` 已移除，出现时只 warn 忽略。
- 错误统一 `ApiError`（JSON `{"error":{"code":"...","message":"..."}}`），`code` 一律为大写 `UPPER_SNAKE_CASE`（`UNAUTHORIZED` / `INVALID_CREDENTIALS` / `FORBIDDEN` / `BAD_REQUEST` / `CONFLICT` / `TOO_MANY_REQUESTS` / `NOT_FOUND` / `INTERNAL_ERROR`），前端按 `error.code` 判断、展示 `error.message`；不泄漏内部路径或密钥。`Result<Json<T>, JsonRejection>` 如果使用，必须是处理器**最后一个**参数。

### 3.3 配置归属与热生效

- **能在系统设置里改的配置一律放系统设置**（`settings` 表 + 面板），不要新增环境变量，也不要保留已移除变量的兜底。
- 环境变量只允许 7 项：必需 `ADMIN_USER` / `ADMIN_PASSWORD` / `SESSION_SECRET`；启动参数 `LISTEN_ADDR` / `DATA_DIR` / `BASE_PATH`（默认 `/frpcert`）/ `TZ`。顺序固定为「必需 → 启动参数」，与 `.env.example` 一致。
- 保存设置后按需热生效：
  - `cloud.*`：`state.apply_cloud_settings(&settings)` 重建 `CertProvider` 与 `DefaultCloudDeployer`（已注入 Mock 不替换）；`renew.check_interval_secs` 变化后 `CertManager::notify_settings_changed()` 唤醒调度器按新间隔计时。
  - 不调用云 API 的设置变更（通知 / 事件保留 / 下载源等）不触发 frpc apply。
- 前端通过 `GET /api/settings` 读取；`base_path` 注入前端 `<base href>` 与路由前缀。

### 3.4 密钥与脱敏

- 云 API 凭证（阿里云 AK/SK、腾讯云 SecretId/SecretKey）、frps `auth.token`、Webhook 地址、`webServer.password` 一律**只写不读**：接口只返回「是否已设置」与来源，不回显原值。
- `Settings` / `Config` / 云客户端结构体手写 `Debug`，敏感字段输出 `<redacted>`；事件、日志、错误消息不得出现 token、凭证、Webhook 地址、证书或私钥内容。
- 私钥文件 0600、`DATA_DIR` 0700；`frpc.toml(.bak)` 0600；证书同步时私钥只在服务端调云 API 上传。
- 测试只用假值；真实凭证只在运行实例的系统设置里由用户填写，绝不写入仓库、对话或文档。

### 3.5 数据库

- SQLite（sqlx），迁移为编号文件 `migrations/000N_*.sql`，当前到 `0007_event_message_en.sql`；新迁移只能追加，不改已发布迁移。
- SQL 使用 `sqlx::query` / `query_as` 运行时 SQL，**SQL 字符串必须是 `&'static str` 或 `QueryBuilder`**（sqlx 0.9 不接受 `format!()` 生成的 `&String`）。
- 事件通过 `log_event` 写入 `events` 表：必须同时提供中文 `message` 与英文 `message_en`（`log_event(pool, domain_id, level, message, message_en)`）；新事件两段都要写全，前端英文界面优先显示 `message_en`、为空回退 `message`。`query_as` 查 `events` 时别漏 `message_en` 列（结构体必填字段）。设置通过 `Settings::load` / `save` 读写（`Option<String>` 语义：`None` 未写、`Some("")` 明确清除）。
- 表结构以 `PLAN.md` §4 / §6 为准，新增字段必须补迁移并同步文档。

### 3.6 外部通信

- 云 API（阿里云 RPC、腾讯云 TC3-HMAC-SHA256）签名逻辑必须保持独立固定向量单测通过；新增部署目标实现 `CloudDeployer` 分派并补本地 mock 测试，**测试不得访问真实云网络**。
- frpc / nginx 子进程用参数数组 spawn（不拼 shell）；外部输出中的 token / 密码脱敏为 `<redacted>`。
- 网络错误信息统一经 `describe_error` 拼完整错误链。

### 3.7 测试

- `cargo test --all-targets --locked` 全绿（当前 239 个：150 单元 + 29 api + 8 certs + 8 deploy + 15 frpc 行为 + 15 frpc 版本 + 10 nginx 行为 + 4 nginx 版本）。
- API 测试用 `tower::ServiceExt::oneshot` 驱动 Router；外部依赖用 Mock（`CertProvider` 注入、假 frpc / 假 nginx shell 脚本、本地 axum mock 云服务）；每个测试用独立临时 `DATA_DIR`（`tempfile`）。
- 不要伪造签发 / 部署成功；没有真实环境验证的路径在 `PROGRESS.md` 标注「未验证」。

## 4. 前端规范

- **布局**：弹性 flex / grid 自适应，宽屏撑满内容区（`MainLayout.vue` 的 `.page-container` 当前 `max-width: 1800px` + `clamp()` 内边距）；不写固定窄宽或左右两栏布局。
- **组件**：禁止直接用原生 HTML 标签做 UI，统一用 Naive UI 组件（`n-grid` `n-gi` `n-flex` `n-card` `n-text` `n-code` `n-list` `n-form` `n-input` 等）；容器 / 文本 / 表格 / 按钮等用 `<n-el>`（或 `<n-el tag="span">` / `tag="table"`）模拟原生标签；图标 `<svg>` 保留；确无对应组件时才手写最小结构。
- **主题变量**：唯一令牌来源是 `web/src/theme.ts`（`THEME_COLORS` 8 组预设 + 自定义 hex、`NEUTRALS` 浅/深两套、`themeOverridesFor(color, isDark)`、`cssVarsFor(color, isDark)`）与 `web/src/style.css` 的 `:root` / `[data-theme='dark']` 默认值；样式里颜色一律用 `--fc-*` 变量（`--fc-primary`、`--fc-text*`、`--fc-surface*`、`--fc-border*`、`--fc-error` 等）或 `color-mix(in srgb, var(--fc-primary) N%, transparent)`，不硬编码十六进制 / rgba；浅色 / 深色 / 跟随系统三态，外观偏好（主题模式、主题色、语言）统一在 `web/src/stores/app.ts`，写 `<html data-theme>` 与 `--fc-*` 变量；首屏由 `index.html` 内联脚本提前写 `data-theme` 防闪烁。
- **说明文字**：标题 / 标签 / 卡片的解释统一挂 `InfoTip.vue`（「?」图标 + `n-tooltip`），不要把大段说明堆在页面里。
- **数据层**：`web/src/api/http.ts`（axios 拦截器自动带 `X-CSRF-Token`、401 跳登录、baseURL 跟随 `BASE_PATH`）；类型集中在 `web/src/api/types.ts`，前端只依赖 HTTP JSON 契约；状态在 `web/src/stores/`。
- **页面组织**：`views/*.vue` 按菜单一页一文件：`Overview.vue`（首页）、`Domains.vue`、`Frpc.vue`（穿透服务）、`Nginx.vue`（反代服务）、`Settings.vue`、`Events.vue`、`Help.vue`；弹窗与下拉组件放 `components/`；**不要把视图拆成 `pages/`**。
- **表单与布局**：数字输入绑定 `number | null`；`MainLayout.vue` 用 grid 外壳（`app-shell`）+ 独立 `components/AppSidebar.vue`，桌面侧栏 248px / 收起 64px（收起态持久化在 `fc-sidebar-collapsed`），主区为「顶栏 + 可滚动内容区」且滚动只发生在内容区；`≤768px` 侧栏隐藏，顶栏菜单按钮打开 `n-drawer` 抽屉复用 `AppSidebar`（`:show-brand/:show-toggle=false`），路由切换自动收起；弹窗与抽屉宽度统一用 `min(Npx, 100vw)` / `maxWidth: 94vw` 适配窄屏。
- **国际化**：`vue-i18n`（`legacy: false`），中文原文即键（`t('中文')` / 模板 `$t('中文')`），`web/src/i18n/zh-CN.ts` 为空对象、`web/src/i18n/en.ts` 收录英文词条，未收录键回退中文原文；语言偏好存 `localStorage`（`fc-locale`），同步 `<html lang>` 与路由标题；用户可见错误信息直接展示后端 `message`。
  - 模板里的**静态数据数组**（目录、步骤、FAQ 等）必须写成 `computed` 并用 `t()` 取值，否则语言切换不会刷新；带插值的文案用 `t('… {0} …', [值])`，键里不要嵌 `{name}` 形态的示例文本（会被当作插值占位符），应拆成多段 `$t`。
  - 模板中 `$t()` 之外**不得残留中文**（含中文标点、`<pre>` 代码块注释、路径占位符如 `<域名>`）；新增页面按英文界面零中文残留自检。
- **页面拆分（v0.2.0）**：大视图拆到 `components/<domain>/`（`domains/`、`settings/`、`frpc/`、`nginx/`），跨组件共享状态放 `web/src/stores/`（`frpc.ts`、`nginx.ts`），格式化工具放 `web/src/utils/format.ts`；单文件目标 ≤600 行（`Help.vue` 为内容页例外）。模板组件由 `unplugin-vue-components` 自动引入，`h()` 渲染函数与 hooks 仍需手动 import。

## 5. 安全基线（本项目清单）

1. 单管理员；密码 argon2id（`ADMIN_PASSWORD` 单变量 + 编码前缀）。
2. 会话 Cookie：HttpOnly + SameSite=Lax + 签名，`SESSION_SECRET` ≥ 32 字节。
3. 所有非 GET `/api/*` 必须带 `X-CSRF-Token`；登录失败限速。
4. 云凭证 / token / Webhook 地址只写不读；`Debug` 脱敏；日志与事件脱敏。
5. 私钥 0600、`DATA_DIR` 0700；`frpc.toml` 先 `frpc verify` 再原子替换，保留 `.bak`，失败回滚。
6. 子进程参数数组调用，不经 shell；解析类输入（`frpc.toml` 反向解析、自定义代理块、nginx 配置字段、nginx/frpc 版本号）必须白名单 + 严格类型校验。
7. 默认不把管理面板通过 frpc 暴露到公网；管理页监听 `0.0.0.0:8100`（生产可改 `127.0.0.1:8100`），由宿主防火墙限制内网访问。
8. 容器以非 root 运行（镜像内 `USER 10001:10001`）；`deploy.sh` 启动前用临时容器把挂载的 `./data` 属主修正为 `10001:10001`（手工运行时需自行 `chown`）。

## 6. 部署与工程

- 产物：单二进制（内嵌 `web/dist`）；容器基于 Ubuntu，含 `nginx` + `libnginx-mod-stream`，**不预装 frpc**：`ENTRYPOINT ["/usr/local/bin/frpcert"]`、`CMD ["serve"]`，无与配置相关的 `ENV` 默认值。
- 启动方式：**直接用 `docker run --env-file`**（`deploy.sh` 封装，`--network host`、`-v $(pwd)/data:/data`），**不使用 Docker Compose**（Compose v2 会把 env 转成 map 打乱顺序）。`deploy.sh` 会去掉 `.env` 值外层引号（`--env-file` 不去引号，含 `$` / `{}` 的 `ADMIN_PASSWORD` 需保留引号给 compose 以外的 shell）。
- 健康检查：`frpcert healthcheck` 请求本机 `/api/healthz`。
- 部署细节、交叉编译、备份恢复、故障排查见 [`DEPLOY.md`](./DEPLOY.md)。
- 发版与分支见 [`../CONTRIBUTING.md`](../CONTRIBUTING.md)：日常在 `preview`，里程碑转正时在 `master` 压成一条发布提交（MINOR / MAJOR 里程碑用 `feat(vX.Y.Z): 新增 ...`，仅修复的 PATCH 里程碑用 `fix(vX.Y.Z): 修复 ...`）并打附注标签；`master` 禁止 `-alpha` / `-beta` / `-rc`。
- 版本号同步：`Cargo.toml` 的 `version` 与 `web/package.json` 的 `version`（及 `Cargo.lock` / `package-lock.json`）。

## 7. 文档节奏

- 实质改动后更新 `docs/PROGRESS.md`（当前状态、验证证据、未验证项）；计划变化更新 `docs/PLAN.md`；新踩坑补 `docs/PITFALLS.md`；标准变化改本文件。不把进度流水写进 `README.md`。
- 历史快照归档到 `docs/archive/`，命名 `<原名>-<YYYY-MM-DD>.md`（或按月 `PROGRESS-YYYY-MM.md`），只增不改，并在 `docs/archive/README.md` 登记。

## 8. 项目特例与豁免

以下为本项目已存在、经确认保留的特例；新项目 / 通用标准不默认沿用：

| 项 | 现状 | 原因 / 影响 |
|---|---|---|
| SQLite 访问方式 | sqlx 运行时 SQL（`&'static str` / `QueryBuilder`），无离线元数据 | 单实例本地库，迁移文件已版本化 |
| 加密 provider | 强制 ring（instant-acme 与 reqwest 均关闭默认 aws-lc-rs） | 避免 cmake 构建依赖；必须 `init_crypto()` |
| JSON 字段命名 | 以现有 `types.ts` 为准（部分 snake_case） | 契约稳定优先，见 `PLAN.md` §6 |
| ID 规则 | 自增整数主键（`web-<id>` 代理名依赖域名 ID） | 单库单实例，无需雪花 ID |
| 单管理员 | 只有一个管理员账号，无用户管理模块 | 定位为个人 / 小团队运维面板 |
| 前端 `views/` | 目录名为 `views`，不使用 `pages` | 与统一标准一致性已对齐（`web/src/views/`） |
| 测试数量 | 239 个（2026-12-29） | 变更后需同步更新本文件与 `PROGRESS.md` 中的数字 |
