# FrpCert 进度与交接文档（PROGRESS）

> 配套 [PLAN.md](./PLAN.md) 使用。本文档记录**截至 2026-12-26** 的实际实现状态、验证证据、偏差取舍、当前阻塞项和下一步。
> 给接手的人 / 其他 agent：先读本文档，再按 §8 的命令复验，再从 §10 的阻塞项继续。
> 修订（2026-12-27）：**移除侧边栏底部装饰性「管理面板」字样**（`MainLayout.vue` 的 `.sider-foot` 与 `.foot-dot`）—— 它只是静态标签、不可点击交互，容易误认为是菜单项。\n> 修订（2026-12-27，代理配置合并·同列表）：**两类代理合并到同一张列表** —— 去掉「自动生成 / 自定义」两段子区块，自动生成与自定义行按同一 `.proxy-list` 连续展示；`自动生成`、`自定义` 标签从行首移到代理名右侧，与 `https` / `https2http` / `tcpmux` 等类型标签排在一起；空态与卡片说明同步调整。\n> 修订（2026-12-27，代理配置合并）：**「域名管理生成的代理」与「自定义代理」合并为「代理配置」卡片** —— 同一卡片内分「自动生成（域名管理）」与「自定义代理」两段列表；自定义代理的开关改为右侧「启用 / 停用」按钮并与编辑 / 删除并列，自动生成代理也提供「启用 / 停用」按钮。后端新增 `PUT /api/domains/{id}/enabled`（`domains::set_enabled`，仅改 enabled、记事件、触发重新应用），自动生成代理启停直接同步域名管理记录；`GET /api/frpc/config` 的受管代理视图随之为 disabled / missing_cert。\n> 修订（2026-12-27，再修订）：**恢复 frpc.toml 弹窗入口 + 域名生成的代理只读列表** —— 上一轮移除的 `frpc.toml` 弹窗入口（查看 / 编辑 / 解析到界面 / 解析并应用）在「frpc 客户端配置」卡片右上角恢复；服务管理页新增「域名管理生成的代理」卡片，按自定义代理样式只读展示受管代理（不可编辑 / 删除，`/api/frpc/config` 新增 `managed_proxies` 视图：名称、域名、`customDomains`、`localAddr`、Host 改写、启用 / 是否写入配置 `in_config`、状态 `active`/`disabled`/`missing_cert`、证书来源），停用或证书文件缺失时标注未写入配置。
> 修订（2026-12-27，后续）：**服务管理页只读展示自动生成的 frpc.toml** —— `Frpc.vue` 移除可编辑弹窗与「解析到界面 / 解析并应用」入口，改为页面底部内嵌的只读配置卡片（来源标签 / 路径 / 代理数 / 备份状态 / 修改时间 / 刷新 / 复制，`<pre>` 只读展示，token 脱敏）；后端 `PUT /api/frpc/config` 接口保留（旧测试与程序化调用仍可用）。
> 修订（2026-12-27）：**域名代理名称可自定义** —— `domains.proxy_name`（`migrations/0004_domain_proxy_name.sql`，空串表示默认 `web-<id>`）；`POST/PUT /api/domains` 接收并校验 `proxy_name`（规则同自定义代理：`[A-Za-z0-9_.-]{1,64}`、保留 `web-<数字>`、不可与其它域名或自定义代理重名），`GET /api/domains` 返回实际生效名称；`render_config` 写入自定义名称；`frpc_config` 反向解析与自定义代理冲突检查改用「域名管理占用的代理名称集合」（自定义命名的受管代理仍只提示不写回、不同步为自定义代理）；域名管理页新增「代理名称（选填）」并在列表显示生效名称。
> 修订（2026-12-26）：清理 ZCode 脚手架残留文件；`README.md` 改写为 FrpCert 说明；新增 `AGENTS.md`（留在仓库根目录，供 agent 工具自动识别）；`PLAN.md` 与本文档 `PROGRESS.md` 移入 `docs/`。详见 §9 第 9、10 条。
> 修订（2026-12-26，第二批）：**M3 证书签发/续签接入完成**（`src/certs.rs` + `POST /api/domains/{id}/renew` + 前端续签/证书详情），用 Mock `CertProvider` 验证；真实 Let's Encrypt 签发仍等 staging spike（需域名 + `.env`）。测试总数 73 → **83**。详见 §3 M3、§10.1、§10.2。
> 修订（2026-12-26，第三批）：**M6 收尾完成** —— README 迁移/备份恢复/故障排查文档、安全清单逐条自查与加固（配置/设置 `Debug` 脱敏、frpc 输出与 verify 报错 token 脱敏、`/data` 0700、`frpc.toml`/`.bak` 0600）、`last_apply` 持久化、事件日志 `before_id` 游标分页（后端 + 前端「加载更早」）。测试总数 83 → **89**。详见 §3 M6、§14。剩余阻塞项仍是真实签发（§10.1–10.3）与容器验收（§10.5）。
> 修订（2026-12-26，第四批）：**frpc 版本管理** —— 设置页可下载官方 release（SHA-256 校验 → 解压 → `frpc -v` 核对版本 → 原子安装到 `<DATA_DIR>/frpc/versions/<x.y.z>/frpc`）、切换使用版本（或跟随 `FRPC_BIN`）并自动重新 apply/重启、删除未使用托管版本；`FRP_DOWNLOAD_BASE` 可指向镜像。修复全屏布局高度（`MainLayout`/`Login` 改 `100dvh`）。用真实 frpc 0.68.0 + 本地 release 镜像完成浏览器全流程实测。测试总数 89 → **103**。详见 §3「frpc 版本管理」、§5、§11。
> 修订（2026-12-26，第五批）：**独立「frpc 管理」页**（侧边菜单 `/frpc`：frpc 进程状态/应用/重启、**查看 `frpc.toml`**（`auth.token` 脱敏，文件不存在时显示按当前设置与域名渲染的预览）、frps 连接设置（地址/端口/token/`loginFailExit`）、frpc 版本管理；设置页只保留 ACME 与续签）、**GitHub releases 版本列表**（`GET /api/frpc/versions/available`，默认 `api.github.com`，可用 `FRP_RELEASES_API` 覆盖；失败回退内置常用版本并提示原因）。新增 `GET /api/frpc/config`。测试总数 103 → **107**。详见 §3「frpc 管理页（第五批）」、§5、§11。
> 修订（2026-12-26，第六批）：**页面布局整体优化 + frpc 版本移入进程卡片下拉** —— 统一侧边栏（内联 SVG 图标、窄屏自动折叠为图标栏）、顶栏标题说明、`1160px` 内容容器与各页栅格；frpc 版本选择改为「frpc 进程」卡片内的下拉：展开可看环境变量 / 托管版本 / GitHub 可安装版本，支持选用、卸载（弹窗确认）、安装并使用与手动输入版本号下载；**选中未安装的托管版本后，保存触发的 apply 或手动重启会自动下载、校验并安装**（`Actor::ensure_selected_installed`，失败写入最近应用与事件，不悄悄回退）。`PUT /api/settings` 允许先选未安装的合法 `x.y.z`。测试总数 107 → **110**。详见 §3「页面布局优化与版本下拉（第六批）」、§5、§11。
> 修订（2026-12-26，第七批）：**移除 `FRPC_BIN` + frpc 客户端配置完善 + `frpc.toml` 悬浮/弹窗与反向解析** —— ① `loginFailExit` 从内联表单改为独立选项行（标题 + 说明 + 开关）；② 删除 `FRPC_BIN` 环境变量与「跟随环境变量」版本选项，所有 frpc 只从托管目录 `<DATA_DIR>/frpc/versions/<x.y.z>/frpc` 运行，未选择时回落到 `FRPC_VERSION`（默认 `0.68.0`）；`Dockerfile` 增加 `docker-entrypoint.sh` 首次启动把内置 frpc 放入托管目录（未在 Docker 环境实测）；③ 参考 gofrp 官方客户端配置，补充 `user`、`transport.*`（protocol / poolCount / tcpMux / heartbeatInterval / heartbeatTimeout / tls.enable）与 `log.level` 的设置键、API、渲染（非默认值才写）与 UI 高级区；④ `frpc.toml` 不再常驻卡片：右上角 `frpc.toml` 按钮悬浮预览、点击打开模态编辑，`PUT /api/frpc/config` 把编辑后的 TOML 反向解析回设置（白名单校验；`auth.token` 占位/留空不改；`[[proxies]]` 只提示差异不回写；响应/事件不含 token）。测试总数 110 → **120**。详见 §3「frpc 客户端配置与反向解析（第七批）」、§5、§11。
> 修订（2026-12-26，第八批）：**自定义代理 + 日志文件配置 + 反向解析同步** —— ① 新增「自定义代理」（`migrations/0002_custom_proxies.sql` + `src/custom_proxies.rs` + `GET/POST /api/frpc/proxies`、`PUT/DELETE /api/frpc/proxies/{id}`）：以完整 `[[proxies]]` TOML 块原文为单位保存（保留注释与嵌套表），支持 `tcp/udp/http/https/tcpmux/stcp/sudp/xtcp`，与「域名管理」生成的受管代理（`web-<数字>`）一起渲染进 `frpc.toml`；名称 / 域名 / 端口 / 子域冲突校验，并与受管域名双向校验；② 新增日志文件配置 `log.to` / `log.maxDays` / `log.disablePrintColor`（设置键、API、渲染、UI）；③ `PUT /api/frpc/config` 反向解析把非受管 `[[proxies]]` 同步为自定义代理（新增 / 更新 / 删除；启用中但未出现在文本里的删除，停用的保留），受管代理改为整表比对、只提示不写回。测试总数 120 → **133**。详见 §3「自定义代理与日志完善（第八批）」、§5、§11。
> 修订（2026-12-26，第九批）：**frpc 下载源界面配置与多源回退** —— 下载源此前只能由启动环境变量（`FRP_DOWNLOAD_BASE` / `FRP_RELEASES_API`）决定，当前 8090 实例启动时带了 `FRP_DOWNLOAD_BASE=http://127.0.0.1:8077`（E2E 用的本地镜像），所以页面看起来是从本地下载。① 新增设置键 `frpc.download_bases`（下载源列表，默认 `[FRP_DOWNLOAD_BASE]`）与 `frpc.releases_apis`（版本列表源列表，默认 `[FRP_RELEASES_API]`），`GET/PUT /api/settings` 的 `frpc.download = {bases, releases_apis, default_base, default_releases_api, customized}`；② `validate_source_list`（http/https、有主机名、无 userinfo/query/fragment、≤512 字符、≤8 项、保序去重，空数组恢复默认）；③ 下载按顺序回退（每个源都做 SHA-256 校验与 `frpc -v` 核对，全失败返回逐源原因）、版本列表按顺序请求首个成功即用；④ 仅修改下载源不触发 frpc apply，事件只记键名不记 URL；⑤ 前端 `FrpcVersionSelect` 页脚「配置下载源」弹窗（两段可增删/上下移/预设 `GitHub 官方` / `gh-proxy 加速` / 恢复默认 / 保存）；⑥ `reqwest` 启用 `system-proxy` 以遵循 `HTTP(S)_PROXY`/`NO_PROXY` 环境变量，新增 `describe_error` 拼接错误链便于定位下载失败。测试总数 133 → **137**。当前 8090 实例已改为不传 `FRP_DOWNLOAD_BASE` 启动并使用 GitHub 官方默认源。详见 §3「版本下载源界面配置与多源回退（第九批）」、§5、§11。
> 修订（2026-12-26，第九批后续）：**移除 frpc.toml 悬浮预览 + 下载源弹窗重新排版** —— ① `Frpc.vue` 去掉 `n-popover` 悬浮预览（连同 `previewLines` / `formatBytes` / `.cfg-pop*` 样式），`frpc 客户端配置` 卡片的 `frpc.toml` 按钮只保留点击打开编辑/解析弹窗；② `FrpcVersionSelect.vue` 下载源弹窗重排为：一句说明 → 列表卡片（统一圆角容器，行内无边框等宽输入，右侧 `↑`/`↓`/`×` SVG 图标按钮，hover/focus 整行浅灰）→ 添加行 → 「常用」实心小按钮预设 → 分隔线下的「版本列表源 高级」折叠行 → 操作按钮移入 `n-modal` 的 `#footer` 插槽（恢复默认 / 取消 / 保存）；去掉与弹窗标题重复的「下载源」小标题。无后端与接口变更。
> 修订（2026-12-26，第九批后续二）：**界面只保留「下载源」，移除版本列表源配置** —— 用户质疑「为什么还是有版本源？直接配一个源不是包含版本和下载了吗？」。`FrpcVersionSelect.vue` 下载源弹窗删掉「版本列表源 高级」折叠区及其全部状态/模板/样式（`sourceApis`/`newApi`/`showApiSection`/`apiCustomized`/`apiSummary`/`RELEASES_PRESETS`/`addApi`/`moveApi`/`.adv-*`），顶部补一句说明「下拉里的『可安装版本』固定从 GitHub 获取（失败回退内置常用版本），不影响下载；也可在下拉底部手动输入版本号安装」；保存提交 `{bases, releases_apis: []}`（顺带把版本列表源恢复默认），「恢复默认」只重置下载源；`openSourceModal` 先收起版本下拉。后端设置键与接口不变（`frpc.releases_apis` 仍可通过 API / `FRP_RELEASES_API` 生效）。验证：`npm run build` 通过，E2E 18/18 通过。
> 修订（2026-12-26，第九批后续三）：**源改成仓库 releases 地址，自动推导版本列表与下载地址** —— 用户提出「源不是配置 `https://github.com/fatedier/frp/releases` 吗？获取到信息就知道下载地址了」。`src/frpc_versions.rs` 新增 `resolve_source(raw) -> ResolvedSource { raw, download_base, releases_api, page_url }`：GitHub 仓库 releases 地址（`/releases`、`/releases/download`、仓库根，或带镜像/加速前缀，如 `https://gh-proxy.com/https://github.com/fatedier/frp/releases`；以及 `api.github.com/repos/...`）→ 下载前缀 `{前缀}https://github.com/{owner}/{repo}/releases/download`、版本列表 API `https://api.github.com/repos/{owner}/{repo}/releases`；非 GitHub 前缀（自建/本地镜像）原样作下载前缀、不推导 API。`download_and_install_from_sources` 先解析每个源再下载（错误/日志仍展示用户配置的源）；`source_display` 把 GitHub 源展示为 `.../releases`；`releases_apis_from_sources` 从下载源推导 API。`Settings::load` 默认源与已存下载源归一化为 `.../releases`；`Settings::view` 的 `default_base` 展示 releases 地址，`customized` 改按解析后的 `download_base` 等价比较（`/releases` 与 `/releases/download` 都算默认）。`api/frpc.rs::effective_releases_apis`：显式自定义的 `frpc.releases_apis` 优先，否则用下载源推导的 API，推导不出时回落 `frpc.releases_apis`（环境变量/默认 GitHub API）。前端预设改为 `https://github.com/fatedier/frp/releases` 与 `https://gh-proxy.com/https://github.com/fatedier/frp/releases`，弹窗说明/占位符同步。新增 3 个测试（`resolve_source_derives_download_base_and_api_from_releases_url`、`download_uses_resolved_base_from_releases_source_behind_mirror`、`settings_accept_releases_source_and_derive_versions_api`），共 **140** 个测试通过。
> 修订（2026-12-26，第十批）：**域名支持「自定义上传证书」** —— 用户问「能否添加可自定义添加证书的方式？添加的时候可以选择自定义上传的」（起因是 `evo` 走自定义代理 + 自有证书 `/app/frp/cert/koeika.cn.pem`，希望由面板托管）。① `migrations/0003_domain_cert_source.sql`：`domains.cert_source TEXT NOT NULL DEFAULT 'acme'`（`acme` = 自动签发/续签，`upload` = 自定义上传、不自动续签）；② `src/acme/certfile.rs::prepare_uploaded_cert(cert_pem, key_pem, expected_names, now)` 校验上传内容：PEM 结构与 base64、叶子证书可解析、未过期、SAN 覆盖主域名 + 附加域名（支持 `*.example.com` 单级泛域名）、**私钥与证书公钥必须匹配（PKCS#8 / PKCS#1 `RSA PRIVATE KEY` / SEC1 `EC PRIVATE KEY` 三种格式都核对）**，通过后 `write_cert_files` 原子写入 `certs/<域名>/`（`privkey.pem` 0600、目录 0700）；③ 接口：`POST /api/domains` 增加 `cert_source` / `cert_pem` / `key_pem`（新增时直接带证书上传），新增 `PUT /api/domains/{id}/cert`（上传或替换证书并把来源切为 `upload`，会 `wait_idle` 等正在进行的签发结束再写文件，避免被写回覆盖），`PUT /api/domains/{id}` 可把来源切回 `acme`（随后触发签发）但不能经它切到 `upload`（400，提示用上传接口），`POST /api/domains/{id}/renew` 对 `upload` 域名返回 400；`upload` 域名改主域名/附加域名只写 `last_error`「自定义上传证书可能不再匹配，请重新上传」而不触发签发；调度器与 `CertManager::trigger/issue_domain`、`needs_issue` 全部跳过 `upload` 域名；④ 前端 `Domains.vue`：新增抽屉「证书方式」单选（自动签发 / 自定义上传 + 两个文件选择框）、列表行内「上传」按钮与「上传自定义证书」弹窗、证书列「自定义上传」标签、详情显示证书方式与上传时间、编辑抽屉对 `upload` 域名提示不自动续签并可切回自动签发。测试 140 → **148**（单元 90 → 97、API 17 → 18）。实测：本地 8090 实例用 openssl 生成 PKCS#1 / SEC1 证书上传成功（201），公私钥不匹配返回 400「证书与私钥不匹配」，`upload` 域名点续签返回 400；浏览器 E2E 走通「新增域名 → 自定义上传 → 行内上传弹窗」。详见 §3「自定义上传证书（第十批）」、§5、§6、§11、§12 第 49–51 条。
> 修订（2026-12-26，第十一批）：**菜单改为「首页 / 服务管理 / 域名管理 / 系统设置 / 日志列表」+ 全站说明改为图标悬浮** —— ① 侧边菜单与路由 `meta.title` 改为 首页 `/`、服务管理 `/frpc`、域名管理 `/domains`、系统设置 `/settings`、日志列表 `/events`（顺序同步调整，路由 path 不变）；首页/服务管理图标换成房子与服务器；后端提示文案（`frpc.rs` 生成配置头部注释、未安装 frpc 提示、`custom_proxies.rs` 域名冲突提示）同步改为「服务管理」；② 新增 `web/src/components/InfoTip.vue`（「?」图标 + `n-tooltip`，`white-space: pre-line` 支持多行），把各页冗长说明收进图标：顶栏标题旁（页面说明不再单独占一行）、首页统计卡、卡片标题、表单标签（`n-form-item` 的 `#label` 插槽，替代原来的 `#feedback`）、选项行标题、frpc.toml 弹窗与自定义代理弹窗（替代原来的 info alert）、域名新增/编辑抽屉、上传证书与证书详情弹窗；③ 顺带修掉 `Domains.vue` 里所有弹窗被包在「域名列表」`n-card` 内的结构问题（卡片在表格后闭合，弹窗移到卡片外）；④ 清理 `Frpc.vue` / `Events.vue` / `Settings.vue` 中不再使用的样式与导入（`noUnusedLocals` 会让 `vue-tsc` 直接报错）。无接口与数据结构变更。验证：`cargo test --all-targets` **148** 全过、`cargo clippy --all-targets` 0 告警、`cd web && npm run build`（含 vue-tsc）通过；浏览器 E2E：菜单顺序/文案、五个页面标题与说明图标、抽屉与四个弹窗标题、悬浮提示均通过（15/15），下载源回归 E2E 18/18 通过。详见 §5「前端页面与菜单」、§12 第 52 条。
> 修订（2026-12-26，第十二批）：**系统设置页重排版 + 配置引导** —— ① `GET/PUT /api/settings` 新增只读 `env` 段（`listen_addr` / `data_dir` / `admin_user` / `ali_key_set` / `ali_secret_set` / `cert_provider_ready` / `check_interval_secs`），密钥一律只给「是否已设置」；`cert_provider_ready` 由 `AppState::settings_view` 用真实的 `CertManager::has_provider()` 覆盖（`src/settings.rs` 的 `view()` 只按两个环境变量推断）；② `Settings.vue` 重写：顶部「配置引导」卡片按顺序列 6 步（部署环境 → 连接 frps → frpc 版本与进程 → 添加域名 → 证书签发凭证 → 签发环境与续签策略），每步实时状态（已完成/待配置/需注意）+ 说明 + 跳转按钮，右上角显示「已完成 n / 6」；下方两栏：左「证书签发（ACME）」+「自动续签」（未配置 AK/SK 时显示告警；续签天数加 7/14/30/60 预设；提示 `CHECK_INTERVAL`），右「运行环境」（只读 env 列表）+「配置在哪改」（配置位置速查）；底部 sticky 操作条带「有未保存的修改 / 所有修改已保存」与「放弃修改 / 重新加载 / 保存设置」（无改动时保存与放弃禁用）。测试 148 → **149**（新增 `settings_env_view_is_read_only_and_never_leaks_secrets`）。验证：`cargo test --all-targets` 149 全过、clippy 0 告警、`npm run build`（含 vue-tsc）通过；本地 8090 实例用新二进制重启，Chrome headless（CDP）整页截图核对桌面/窄屏布局、无控制台错误，并 E2E 走通「改 14 天 → 保存 → 接口确认 → 改回 30 天」。详见 §5「前端页面与菜单」、§11、§12 第 53 条。
> 修订（2026-12-26，第十四批）：**支持子路径部署（`BASE_PATH`）** —— 用户问「访问地址能否加路径，这样一个二级域名就能通过 nginx 配置访问多个网页应用」。① `src/config.rs` 新增 `base_path`（环境变量 `BASE_PATH`，`normalize_base_path()` 规范化：空/`/` → 根路径；补前导 `/`、去结尾 `/`；只允许 `[A-Za-z0-9._~-]` 与 `/`，禁止 `//`、`.`、`..`，且不能以 `/api` 开头）；② `src/api/mod.rs`：前缀非空时 `Router::new().route("/api/healthz", …).nest_service(&base_path, inner).fallback(root_not_found)` —— 整个面板（API + 内嵌前端 + SPA 回退）挂到前缀下，根路径只保留 `/api/healthz`（容器健康检查）；③ `src/api/static_assets.rs`：命中 `index.html` 时把 `<base href="/">` 改写成 `<base href="/前缀/">`（`patch_index`）；④ 会话 Cookie 的 `Path` 跟随前缀（`auth::cookie_path()` + `session_cookie_header` / `clear_cookie_header` 新增 path 参数），不会把管理员会话发给同域名的其他应用；⑤ 前端：`vite.config.ts` 设 `base: './'`（产物资源与动态 import 全部相对路径），`index.html` 加 `<base href="/" />` 与内联 favicon（避免子路径下浏览器去站点根路径请求 `/favicon.ico`），`api/http.ts` 的 `baseURL` 由 `<base href>` 推导（`${basePath}/api`），vue-router 的 `createWebHistory()` 本身会读 `<base href>`；⑥ `EnvView` 增加 `base_path`，系统设置页「运行环境」显示「访问路径」，帮助页补 `BASE_PATH` 词条、「子路径部署」小节（含 nginx 示例）与一条 FAQ。测试 149 → **156**（新增 `normalizes_base_path` / `reads_base_path_from_env` / 3 个 `static_assets` 单测 + `base_path_serves_panel_under_prefix` / `root_deployment_keeps_base_href_root`）。验证：`cargo test --all-targets` 156 全过、clippy 0 告警、`npm run build`（含 vue-tsc）通过；另起 8091 实例（`BASE_PATH=/frpcert`）用 Chrome headless 核对：根路径 404、`/api/healthz` 200、前缀下 6 个路由全部渲染、菜单 href 带前缀、点击跳转正常、无控制台错误；8090 根路径实例回归正常。详见 §5、§11、§12 第 55–56 条。

---

## 1. 一句话现状

- **技术选型（已确认）**：Rust（axum + SQLite/sqlx + instant-acme）+ 前端 Vue 3 + Vite + TS + Naive UI；证书路径 **B1**（`instant-acme` + 自写阿里云 DNS-01 客户端）。
- **已完成并本地验证**：M1（骨架/登录/前端/容器文件）、M2（设置/域名/事件）、M4（frpc 配置生成 + verify + 原子替换 + 回滚 + 进程守护 + 状态接口/前端）、**M3 证书签发/续签接入**（`src/certs.rs` CertManager + 调度器 + `POST /api/domains/{id}/renew` + 前端续签/证书详情；用 Mock `CertProvider` 验证）、**M6 收尾**（迁移/备份恢复文档、安全自查与加固、`last_apply` 持久化、事件分页、日志脱敏）、**frpc 版本管理**（`src/frpc_versions.rs` + `/api/frpc/versions*`：下载校验安装 / 切换 / 删除；真实 frpc 0.68.0 实测；**已移除 `FRPC_BIN`，全部使用托管目录版本，未选择时回落 `FRPC_VERSION`**）、**独立 frpc 管理页**（`/frpc`：进程状态/应用/重启、`frpc.toml` 悬浮预览与弹窗编辑、frps 连接设置、传输/日志高级配置、版本管理、GitHub 可用版本列表）、**页面布局优化与版本下拉**（统一侧栏/顶栏/内容容器与卡片栅格；版本下拉并入进程卡片，未安装版本选中后 apply/重启自动下载安装）、**frpc 客户端配置完善与反向解析**（`loginFailExit` 独立选项行；`user` / `transport.*` / `log.level`；`PUT /api/frpc/config` 从编辑后的 TOML 反向解析回设置；`src/frpc_config.rs` + 9 单测 + API 集成测试）、**自定义代理与日志完善**（`custom_proxies` 表 + CRUD 接口 + 前端「自定义代理」卡片：保存完整 `[[proxies]]` TOML 块（`tcp`/`https` 自有证书/`tcpmux` 等），与受管代理 `web-<数字>` 一起渲染；新增 `log.to` / `log.maxDays` / `log.disablePrintColor`；`PUT /api/frpc/config` 反向解析同步自定义代理、受管代理整表比对只提示）、**frpc 下载源界面配置与多源回退**（设置键 `frpc.download_bases` / `frpc.releases_apis`，`/api/settings` 的 `frpc.download` 视图，界面弹窗可增删/排序/预设/恢复默认，下载与版本列表按顺序回退，环境变量 `FRP_DOWNLOAD_BASE` / `FRP_RELEASES_API` 仅作默认兜底；`reqwest` 启用 `system-proxy`）、**域名自定义上传证书**（`domains.cert_source` + `POST /api/domains` 的 `cert_source`/`cert_pem`/`key_pem` + `PUT /api/domains/{id}/cert`；上传时校验 PEM/有效期/SAN 覆盖/公私钥匹配（PKCS#8、PKCS#1、SEC1），落盘后自动重新应用 frpc；`upload` 域名不参与自动签发与续签）。
- **代码已写好但未实测真实签发**：ACME 签发链路（`src/acme/*` + `frpcert-spike`）已接入应用（设置了 `ALI_KEY`/`ALI_SECRET` 时 `AppState::new` 构造 `InstantAcmeProvider`），但**真实 Let's Encrypt 签发（含 staging spike）一次都还没跑过**——缺用户的「测试域名 + 阿里云 AK/SK」。
- **阻塞项**：等用户在 `.env` 写入 `ALI_KEY` / `ALI_SECRET` 并告知一个已接入阿里云云解析的测试域名 → 跑 spike（§8.4）→ 用真实 provider 验证 M3 → M5 → 容器验收（需 Docker）。
- **测试**：`cargo test --all-targets` 共 **156 个全过**（102 单元 + 21 API 集成 + 7 certs 集成 + 11 frpc 行为测试 + 15 frpc 版本集成测试），`cargo clippy --all-targets` 无告警；`cd web && npm run build`（含 `vue-tsc` 类型检查）通过。

---

## 2. 当前阻塞项（需要用户输入）

**staging 签发 spike**（PLAN §5.2 / M0）与 M3 的真实签发验证，目前缺两样：

1. **一个已接入阿里云云解析的测试域名**（例如 `app.example.com`，会临时增删 `_acme-challenge` 的 TXT 记录）。
2. **阿里云 RAM AccessKey**（只给 DNS 权限：`DescribeDomainRecords`、`AddDomainRecord`、`DeleteDomainRecord`；若额外有 `GetMainDomainName` 更好，没有会自动逐级探测）。

**操作方式（密钥不要贴在对话/文档里）**：

```bash
cd /Users/eika/works/e-cert
cp .env.example .env && chmod 600 .env
# 编辑 .env，填入 ALI_KEY=... 与 ALI_SECRET=...（其余项 spike 不需要）
```

然后跑 spike（见 §8.4）；M3 的代码与 Mock 测试已完成（§3 M3），这一步只差用真实凭据跑一次。

后续 M5 还需要：**frps 地址 / 端口 / token**、各域名对应的**宿主机后端 localAddr**（如 `127.0.0.1:8080`）。

---

## 3. 已完成里程碑与验证证据

### M1：项目骨架（完成）

- Rust 工程 `frpcert`（lib + `frpcert` 主二进制 + `frpcert-spike` 二进制），SQLite 迁移，`/api/healthz`，登录/登出/`me`。
- Vue3 + Vite + TS + Naive UI：登录页、主布局（侧边菜单 + 右上角用户下拉退出）、路由守卫、总览页（4 张统计卡 + 最近事件）。
- 多阶段 `Dockerfile`（node:24-alpine → rust:1-bookworm → debian:bookworm-slim，构建时下载并校验 frpc 0.68.0）、`docker-compose.yml`（`network_mode: host`、`env_file: .env`、`./data:/data`、健康检查 `frpcert healthcheck`）、`.dockerignore`、`.env.example`。
- **验证**：
  - `cargo test`、`npm run build` 通过；
  - 原生启动 + curl 验证：healthz 200、未登录 401、错误密码 401（记事件）、登录下发 `HttpOnly; SameSite=Lax; Max-Age=43200` Cookie、/me、/overview、登出无 CSRF 403 / 带 CSRF 200、SPA 回退 200、静态资源 `immutable` 缓存、`frpcert healthcheck`；
  - 浏览器 e2e（ZCode in-app browser）：打开 `/` 重定向 `/login` → 登录 → 总览 → 菜单跳转 → 下拉退出 → 回登录页；**进程重启后数据仍在**（事件 id 1–7 保留）。
- **未验证**：`docker compose up -d --build`（本机没有 Docker，见 §7）。需在装有 Docker 的 Linux 服务器上补验。

### M2：设置与域名管理（完成）

- 后端：
  - `GET/PUT /api/settings`：token 只写不读（只返回 `auth_token_set`），`auth_token` 空串 = 不修改；服务器地址/端口/邮箱/续签天数校验；更新写事件（只记改动的键名，不记值）。
  - 域名 CRUD + 校验（§5.2）、`GET /api/domains/{id}/cert`；`DELETE ?delete_certs=0|1`（默认保留证书目录）；域名/附加域名/Host 改写规范化；重复域名 409；主域名变更时清空证书字段；新增/修改/删除写事件。
  - `GET /api/events?limit=&domain_id=&level=`（倒序，支持过滤）。
- 前端：设置页（frps / ACME / 续签表单 + 保存）、域名管理页（`n-data-table` + 新增/编辑抽屉 + 启用开关 + 删除确认弹窗带「同时删除证书文件」勾选 + 15s 轮询）、事件日志页（级别/域名筛选 + 刷新 + 15s 轮询）、`CertStatusTag` 组件、`api/types.ts`。
- **验证**：
  - 集成测试（`tests/api.rs`）：settings 掩码/留空不改/校验/事件；domains CRUD、非法输入 400、重复 409、证书接口 404/200（自签证书解析）、delete_certs 行为、事件过滤、CSRF 403；
  - 实时 API 冒烟（curl）；
  - 浏览器 e2e：设置页回填正确 → 改端口并点保存（提示「设置已保存」，API 确认 7002）→ 域名页点「新增域名」抽屉填写并保存（提示「域名已添加」，表格多一行「未签发」）→ 点删除弹出确认框并删除（提示「已删除」）→ 事件页表格/筛选正常。

### M4：frpc 配置生成、校验、守护（完成；在 M3 之前做，见 §9）

- `src/frpc.rs`：
  - `render_config`：按 PLAN §7.3 模板生成 TOML（`web-<id>`、`https2http`、`customDomains` 含附加域名/泛域名、`crtPath`/`keyPath` 用 `DATA_DIR/certs/<domain>/...`、可选 `hostHeaderRewrite`、`requestHeaders.set.x-from-where = "frp"`）；**只包含启用的且 `fullchain.pem` + `privkey.pem` 存在的域名**，没有证书的启用域名列入 `skipped` 并在结果消息中说明；所有字符串做 TOML 转义。
  - `FrpcManager`（后台 actor 串行处理）：`apply()` = 渲染 → 写 `frpc.toml.tmp` → `frpc verify -c tmp` → 备份 `frpc.toml.bak` → `rename` 替换 → 重启子进程 → 观察 1.5s → 期间退出则**恢复 `.bak` 并用旧配置重启**（没有旧配置则删除新 `frpc.toml`）；`verify` 失败**不动现有配置和进程**；`restart()`；`shutdown()`（SIGTERM，3s 宽限后强杀）。
  - 意外退出自动重启：指数退避 500ms → ×2 → 上限 30s（稳定运行 60s 后重置），写 warn 事件；frpc 不存在时 `installed=false`、`apply` 返回明确错误、不崩溃。
  - 状态 `FrpcStatus { installed, running, pid, version, config_path, last_apply{ok,at,message}, last_exit{code,at}, restarts, message }`。
  - 子进程 stdout/stderr 逐行转发到 tracing（`target="frpc"`），stderr 保留最后 5 行用于失败诊断消息。
- 接口：`GET /api/frpc/status`、`POST /api/frpc/apply`、`POST /api/frpc/restart`；`/api/overview` 的 `frpc` 字段改为真实状态。
- 触发：`AppState::trigger_apply()` 在域名增/改/删、设置更新后异步调用；`main.rs` 启动时 `apply()` 一次；SIGTERM/Ctrl-C 时 `state.frpc.shutdown().await`。
- 前端：设置页顶部「frpc 进程」卡片（运行状态/版本/PID/重启次数/最近应用/上次退出 + 「应用并重启 frpc」「重启 frpc」「刷新状态」按钮）；总览页 frpc 卡片显示真实状态与最近应用。
- **验证**：
  - 单元测试（`src/frpc.rs`）：`render_config_golden`（逐字节 golden，含禁用域名不生成、缺证书跳过、无 Host 改写、通配符/附加域名、`skipped` 列表）、转义、空域名列表、apply 结果序列化；
  - `tests/frpc.rs`（假 frpc 脚本，unix）：应用写配置并启动 + 第二次生成 `.bak`；verify 失败旧配置/旧 pid 不变且清理 tmp；启动崩溃回滚到旧配置并用旧配置重启（新 pid、stderr 进消息、写 error 事件）；无旧配置时移除新文件；SIGKILL 后按退避自动重启；缺 binary 报告不崩；未配置 frps 返回 400 文案；缺证书跳过并报告；
  - `tests/api.rs`：`frpc_endpoints_report_status_and_apply`（status 初始态、未配置 frps 时 apply 400、配置后 apply 200 且 1 个代理、overview 同步、restart、无 CSRF 403）；
  - 实测（假 frpc + curl）：启动即应用并拉起（1 个代理）；改 token 触发 verify 失败 → 旧 `frpc.toml` 保持旧 token、旧进程同 pid 继续跑、`last_apply.ok=false`；改回 → 自动应用成功换新 pid；手动 restart 换 pid；**SIGTERM 停服务 → `收到 SIGTERM` → 停止 → frpc 子进程一并退出**；
  - 浏览器 e2e：设置页 frpc 卡片显示 `运行中 / 0.68.0 / PID / 最近应用 成功 已应用并重启 frpc（1 个代理）`；点「应用并重启 frpc」出成功提示且 PID 变化。

### ACME 签发链路（代码完成 + 单元测试；未实测 / 未接入应用）

- `src/acme/alidns.rs`：阿里云 RPC 签名（HMAC-SHA1 v1、RFC3986 百分号编码、排序、`StringToSign = METHOD&%2F&percentEncode(canonical)`）；`GetMainDomainName` 解析托管主域名 + 失败时逐级后缀探测 `DescribeDomainRecords`；`AddDomainRecord`（TXT，TTL 600）、`DeleteDomainRecord`、`list_txt`（`RRKeyWord` 模糊后精确过滤）；`present/cleanup`（同值残留记录复用）；`Debug` 输出脱敏。单测含**独立 Python 实现算出的固定签名向量**：`GET&%2F&AccessKeyId%3Dtestid%26...` → `K3hNeRBUbqBz8BcXS5BZzsh2eg4=`。
- `src/acme/dns01.rs`：`wait_for_txt`（直连每个 NS、不走缓存，轮询直到所有/任一 NS 可见期望 TXT；全部无应答时返回 `Unverifiable` 放行）、`authoritative_nameservers`（系统 DNS 查 NS → 解析 IP；失败时用公共 DNS 223.5.5.5 / 119.29.29.29 / 1.1.1.1 / 8.8.8.8 兜底）。
- `src/acme/certfile.rs`：原子落盘（先写临时文件 + fsync 再 rename；`fullchain.pem`/`cert.pem`/`chain.pem` 0644、`privkey.pem` 0600、目录 0700）、`write_private_file`（ACME 账户文件 0600）、`parse_leaf_cert`（x509-parser 取 subject/issuer/notBefore/notAfter/serial/SAN）、`days_left`、`pem_blocks`。
- `src/acme/instant.rs`：`InstantAcmeProvider::issue()` —— 账户文件 `account-staging.json` / `account-prod.json` 复用或创建；下单 → 逐授权 `challenge(Dns01)` → `key_authorization().dns_value()` → `present` TXT → 等传播（+5s 静置）→ `set_ready` → `poll_ready` → 失败时收集各挑战 error 详情 → `finalize_csr`（自生成 **ECDSA P-256** 密钥 + rcgen CSR）→ `poll_certificate` → **无论成败都清理 TXT** → 原子写证书 → 返回 `IssuedCert` 元信息。
- `src/acme/mod.rs`：`CertProvider` trait（`async_trait`）、`IssueRequest`、`IssuedCert`、`CertError`、`normalize_names/normalize_domain`（小写、去尾点、≥2 级、标签 1–63、仅 `a-z0-9-`，泛域名仅允许在 extra 中）。
- `src/bin/spike.rs`：`frpcert-spike --domain <域名> [--extra '*.域名' ...] [--production] [--check-only] [--out .spike/certs] [--account-dir .spike/acme] [--email ...] [--propagation-timeout 300]`。`--check-only` 只读（解析托管主域名 + 列出 `_acme-challenge` 的 TXT，用来验证 AK/SK 与签名）；否则默认走 **staging** 签发到 `.spike/certs/<domain>/`。

### M3：证书签发 / 续签接入（代码完成 + Mock 测试；真实签发待 spike）

- `src/certs.rs` —— `CertManager`（`Clone`，内部 `Arc<Inner>`）：
  - 字段：`db`、`Arc<Config>`、`FrpcManager`、`provider: Option<Arc<dyn CertProvider>>`、`issuing: Mutex<HashSet<String>>`（驱动 `cert.status = "issuing"` 并去重）、`locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>`（每域名一把互斥锁）。
  - `trigger(id)`：未配置 provider / 域名不存在 / 已在签发中 → 返回 `false`（不排队）；否则同步打 `issuing` 标记并 `tokio::spawn` 后台签发（不等待结果）。
  - `issue_domain(id)`：同步入口（测试 / 直接调用用），拿域名锁后签发并等结果。
  - `do_issue`：读 settings（`acme.email` / `acme.staging`）→ 组 `IssueRequest { domain, extra_domains(拆分), out_dir: <DATA_DIR>/certs/<domain>, staging, email, propagation_timeout: 300s }` → `provider.issue()`。
  - `finish`：**先落库再取消 `issuing` 标记**。成功 → `record_issued`（写 `cert_not_after` / `last_renew_at` / 清 `last_error`）+ 事件「证书签发成功：<domain>（颁发者 …，有效期至 …）」+ 若 frpc 可用则 `frpc.apply().await`（失败只 warn）；失败 → `record_error`（只写 `last_error`，**不动旧证书文件**）+ error 事件「证书签发失败：<domain>（原因）」。
  - `scheduler_pass(now)` / `spawn_scheduler(initial_delay, interval)`：只检查 `enabled=1` 的域名；需要签发的条件（`needs_issue`）：缺 `fullchain.pem`/`privkey.pem`；或 `cert_info` 状态为 `missing` / `expiring` / `expired` / `error`（error = 上次失败，继续重试）；或当前证书 SAN 未覆盖「主域名 + extra_domains」。没有 provider 时整轮跳过（不写任何错误）。
  - 触发来源：**新增域名**；**编辑时主域名或 `extra_domains` 变化**；**调度器**；**手动 `POST /api/domains/{id}/renew`**（强制，不受阈值限制；「重试失败任务」也走它）。
- `src/domains.rs` 新增：`record_issued`、`record_error`、`apply_issuing(info, issuing)`；`view(...)` 增加 `issuing: bool` 参数（为真时把 `cert.status` 覆盖为 `issuing`，其余字段仍展示旧证书信息）。`api/domains.rs` 的 list / create / update / cert 都叠加 `state.certs.is_issuing(domain)`。
- `src/api/mod.rs`：`AppState` 增加 `certs: CertManager`；`AppState::new` 在设置了 `ALI_KEY`/`ALI_SECRET` 时用 `build_provider()` 构造 `InstantAcmeProvider`（账户目录 `<DATA_DIR>/acme`），否则 `provider = None`；新增 `AppState::with_provider(config, db, Option<Arc<dyn CertProvider>>)` 供测试注入 Mock；路由加 `POST /api/domains/{id}/renew`。
- `src/api/domains.rs`：`renew` 处理器（找不到 404；无 provider → 400「未配置 ALI_KEY / ALI_SECRET，无法签发证书（请写入 .env 后重启服务）」；已在签发 → 409；成功 → 202 `{ok:true, status:"issuing"}` + 事件「手动触发续签：<domain>」并后台执行）；`delete` 在删记录前 `state.certs.wait_idle(domain)`（等正在进行的签发结束，避免删后还往证书目录写文件）；`create` 插入后触发签发；`update` 仅当主域名或 `extra_domains` 变化时触发签发。
- `src/main.rs`：启动并首次 apply frpc 后，`state.certs.spawn_scheduler(Duration::from_secs(5), config.check_interval)`。
- 前端：`web/src/views/Domains.vue` —— 操作列变为「续签 / 详情 / 编辑 / 删除」；「续签」带确认弹窗（提示 DNS-01 只增删 `_acme-challenge` TXT、LE 频率限制；签发中按钮禁用），成功后 1s/3s/7s 再刷 3 次列表；「详情」弹窗展示 `GET /api/domains/{id}/cert`（状态 / SAN / 颁发者 / 生效·到期时间 / 剩余天数 / 序列号 / 上次续签 / 最后错误，不含私钥）；新增/保存成功后也走快速刷新以显示「签发中」。`Settings.vue` 的 staging 提示改为「切换环境后需到域名管理点续签强制重签」。
- **验证**：
  - 单元测试（`src/certs.rs` 3 个）：`needs_issue` —— 缺证书文件 true；SAN 不覆盖 extra true / 覆盖 false；即将过期（6 天 ≤ 30）true；已过期 true；证书有效但 `last_error` 非空 true；有效且匹配 false。
  - `tests/certs.rs`（7 个，Mock `CertProvider`：可切成功/失败、可加延迟；成功时用 rcgen 写覆盖全部 SAN 的自签证书按正式布局落到 `out_dir`）：签发成功写证书 + 更新 DB（`not_after`/`last_renew_at`/`san`/无 `last_error`）+ 事件 + provider 收到的请求参数（staging / email / out_dir / extra）+ `/cert` 无私钥；失败后旧证书文件字节不变、`last_error` 与 error 事件落库、状态 `error`、再次续签恢复 `valid` 且清 `last_error`；`renew` 的 CSRF 403 / 不存在 404 / 无 provider 400（含 `ALI_KEY` 提示）/ 无 provider 时创建域名不写错误；并发互斥（签发中再 renew → 409；`issue_domain` 走同一把域名锁串行，不并发）；调度器只触发该签发的（启用缺证书 / SAN 过期 / 即将到期 / 已过期 / 上次失败），不触发停用域名与有效 SAN 匹配的，第二轮不再触发；签发成功后自动 apply frpc（假 frpc，`frpc.toml` 出现 `customDomains = ["app.example.com"]` 且 `crtPath` 指向 `certs/app.example.com/fullchain.pem`，frpc 运行中）。
  - 实测（新二进制 + demo 数据，2026-12-26）：给 `app.demo.example.com` 放一张 openssl 生成的 90 天自签证书后，`GET /api/domains` 返回 `valid / days_left 89 / issuer / san(含 *.demo.example.com)`；`GET /api/domains/1/cert` 元信息且无 `privkey`；无凭证时 `POST /api/domains/1/renew` → 400 + 明确提示、无 CSRF → 403；启动 apply 把该域名纳入 frpc（1 个代理，运行中）。
  - 浏览器 e2e：域名表格显示「有效 / 89 天 / 续签·详情·编辑·删除」；点「详情」弹窗显示状态/SAN/颁发者/生效·到期/序列号/上次续签；点「续签」出确认弹窗，点「确认续签」出 toast「未配置 ALI_KEY / ALI_SECRET，无法签发证书（请写入 .env 后重启服务）」。
- **未验证**：真实 `InstantAcmeProvider` 的端到端签发（staging/production）——等 spike；成功路径的「签发中 → 有效 → frpc 重启」由 Mock 测试覆盖，真实签发耗时由前端轮询 + 快速刷新体现。

> 已完成并接入应用；真实 ACME 签发待 spike 后复验（§10.1 / §10.2）。

### M6：打磨与交付（完成）

- **文档**：`README.md` 新增「从现有 frpc 部署迁移」（备份 → 停旧 frpc → 准备 FrpCert → 设置页填 frps → 逐个录入域名 → 切正式证书 → 验证；含回滚步骤）、「备份与恢复」（`data/` 内容清单、停服打包/恢复命令、`.env` 单独备份、SQLite 热备份提示）、「故障排查」表；「安全提示」更新。`.env.example` 修正 `ADMIN_PASSWORD_HASH` 生成方式（`frpcert hash-password`，不再提不存在的 `scripts/`）并说明 `ACME_STAGING`。
- **`last_apply` 持久化**：`src/settings.rs` 增加内部键 `frpc.last_apply` 与 `get_value` / `set_value` 助手（不进入 `GET /api/settings` 视图）；`src/frpc.rs` 的 `record_last_apply` 每次同步写 DB（失败只 warn），`Actor::run` 启动时从 DB 恢复（`FrpcManager` 重启可拿回上次结果；主进程启动时 `main.rs` 仍会立即 `apply()` 一次并用最新结果覆盖）。`ApplyResult` 补 `Deserialize`。
- **事件日志分页**：`EventFilter` 增加 `before_id: Option<i64>`（`id < before_id`，可与 `limit` / `domain_id` / `level` 组合）；`GET /api/events?before_id=` 兼容旧调用。`web/src/views/Events.vue` 增加「加载更早」按钮、已加载条数提示；静默轮询按当前条数刷新（上限 500），不会把已展开的列表重置回第一页。
- **安全加固**（对照 PLAN §10 自查，完整清单见 §14）：
  - `Config` 与 `Settings` 改手写 `Debug`：`SESSION_SECRET`、`ALI_KEY` / `ALI_SECRET`、管理员密码哈希 / 明文、`frps.auth_token` 一律输出 `<redacted>`；
  - `src/frpc.rs` 增加 `redact_secret`：frpc 子进程 stdout/stderr 逐行转发前、以及 `frpc verify` 报错消息里，把当前 frps token 替换为 `<redacted>`；
  - `frpc.toml.tmp` / `frpc.toml` / `frpc.toml.bak` 以 0600 写入/复制（配置含 frps token）；
  - `db::open` 启动时把 `DATA_DIR` 收紧到 0700（目录含 SQLite、证书私钥、ACME 账户密钥）；证书目录 0700 / 私钥 0600 原有逻辑不变。
- **验证**：`cargo test --all-targets` 共 **89 个全过**（新增：`config::debug_output_redacts_secrets`、`settings::debug_output_redacts_token`、`db::open_creates_db_and_restricts_data_dir_permissions`、`frpc::redact_secret_masks_token_occurrences`；`tests/api.rs::events_pagination_uses_before_id_cursor`；`tests/frpc.rs::last_apply_is_persisted_across_manager_restart`；`apply_writes_config_starts_frpc_and_creates_backup` 增加 0600 断言；verify 失败与启动崩溃测试增加 token 脱敏断言——假 frpc 会在报错里回显 `auth.token` 行）。`cargo clippy --all-targets` 0 告警；`cd web && npm run build`（含 `vue-tsc`）通过。
- **实测冒烟**（新二进制 + 假 frpc + `/tmp/frpcert-m6/data`，2026-12-26）：启动后 `data` 权限 `700`、`frpc.toml` `600`、私钥 `600`；设置 frps token `smoke-secret-token` 后添加带自签证书的域名并 apply → `{"running":true,"last_apply":{"ok":true,"message":"已应用并重启 frpc（1 个代理）"}}`；`GET /api/events?limit=2` 与 `&before_id=` 翻页结果按 id 递减无重复；`GET /api/settings` 仍只有 `acme/frps/renew`（不暴露内部键）；`settings` 表里可见 `frpc.last_apply` JSON；重启后 `last_apply` 为启动时重新应用的最新结果（`at` 更新）。
- **真实 frpc 0.68.0 校验**（2026-12-26，临时下载 darwin_arm64 到 `/tmp/frpc-real/frp_0.68.0_darwin_arm64/frpc`，未入仓）：对上面冒烟生成的 `frpc.toml`（`customDomains = ["app.smoke.example.com", "*.smoke.example.com"]`、`https2http`）执行 `frpc verify` → `syntax is ok`（exit 0）；加 `hostHeaderRewrite` 与更多域名的变体也通过；删掉 `customDomains` 的变体被拒（`subdomain and custom domains should not be both empty`，exit 1），说明校验有效。`frpc -c frpc.toml` 能加载配置启动（无 frps 时按 `loginFailExit=false` 重试连接，符合预期）。→ PLAN §7.2 待验证点「泛域名放 `customDomains` 是否被 frpc 0.68 接受」在**配置校验层面已确认**；真实 frps 下的 HTTPS 转发仍需 M5。
- **未验证**：真实 frpc 0.68.0 的 `verify` 与真实签发的端到端行为（§10.1–10.3）；容器验收（§10.5）。

### frpc 版本管理（2026-12-26 第四批，完成）

- **存储与选择**：托管目录 `<DATA_DIR>/frpc/versions/<x.y.z>/frpc`（0755）；设置键 `frpc.version` 存 `env`（跟随环境变量 `FRPC_BIN`，默认）或 `x.y.z`（托管版本，`normalize_version` 去 `v` 前缀、仅数字段、每段 ≤6 位）。`SettingsView` 增加 `frpc:{version}`，`PUT /api/settings` 接受 `{"frpc":{"version":...}}`；第四批时切换到未安装的托管版本返回 400，第六批起改为允许先选中任意合法 `x.y.z`（未安装时会在触发的 apply / 手动重启中自动下载安装）；改动写事件「更新设置：frpc.version」并 `trigger_apply()`。
- **下载安装**（`src/frpc_versions.rs::download_and_install`）：按 `FRP_DOWNLOAD_BASE`（默认 `https://github.com/fatedier/frp/releases/download`，可经环境变量指向镜像）取 `v<ver>/frp_sha256_checksums.txt` 与 `frp_<ver>_<os>_<arch>.tar.gz`（`platform_triplet`: macOS/linux × x86_64/aarch64）→ 压缩包 SHA-256 必须与校验文件一致（`sha2`）→ 只从 tar.gz 中取名为 `frpc` 的普通文件（忽略路径，防目录穿越，`flate2`+`tar`，压缩包与二进制分别上限 128MiB）→ 临时文件写 0755 → `frpc -v` 核对版本号与请求版本一致 → rename 原子替换；`http_client()` 先调 `crate::init_crypto()` 安装 ring。`remove_version` 删除托管目录（不存在报错）。
- **守护集成**（`src/frpc.rs`）：Actor 持有运行时 `bin: PathBuf`（替代固定 `config.frpc_bin`），在启动、`apply()` 读设置后、`restart()` 时经 `refresh_bin_from_settings()`/`set_bin()` 更新；`FrpcStatus` 增加 `bin`、`selected_version`；所选托管版本缺失时明确报错（「frpc {ver} 未安装或文件缺失：…（请到设置页下载或切换版本）」），不悄悄回退。
- **API**：`GET /api/frpc/versions` → `VersionsView{active, env_bin, versions[{version,kind,path,installed,detected,active}], known_versions, platform, download_base, download_supported}`；`POST /api/frpc/versions/download {version}`（需 CSRF，校验失败/下载失败 400）；`DELETE /api/frpc/versions/{version}`（需 CSRF；正在使用 → 400「请先切换到其他版本再删除」）。`FrpcStatus` 同步增加 `bin`/`selected_version`。
- **前端**（`Settings.vue`）：frpc 进程卡片增加「使用版本」行；「frpc 版本」卡片列出「跟随环境变量 FRPC_BIN」与各托管版本（`使用中`/`未安装`/探测版本/路径），「使用」按钮切换、未使用行可 `popconfirm` 删除；下载区输入版本号（`known_versions`: 0.68.0 / 0.61.2 / 0.58.1 / 0.54.0 / 0.52.3 快捷填充）+「下载并安装」，显示平台与下载源；不支持的平台显示告警。另修复 `MainLayout`/`Login` 全屏高度（`100dvh`），解决新卡片后页面高度塌陷。
- **验证**：
  - 单测（`src/frpc_versions.rs` 7 个 + `src/settings.rs` 1 个）：版本号规范化、release 资产名与校验行解析、SHA-256 向量、tar.gz 提取（拒绝无 `frpc` 条目）、托管版本枚举排序、平台三元组、`frpc.version` 设置校验。
  - 集成：`tests/frpc_versions.rs`（5，unix）用本地 axum 起 release 镜像：真实校验安装（0755、重复安装无临时残留）、校验和不符拒绝、`frpc -v` 版本不符拒绝、下载前参数校验、完整 API 流程（下载→列表→选中→状态同步→使用中删除 400→切回 env 删除→事件日志）。`tests/frpc.rs` 新增 `switching_managed_version_uses_that_binary_and_restores_after_restart`。`tests/api.rs` 新增 `frpc_versions_are_listed_selected_and_deleted` 并扩展 settings 校验。
  - 实测（2026-12-26 第四批）：用真实 `frpc 0.68.0`（darwin_arm64）与本地镜像（由 gh-proxy 取 `frp_sha256_checksums.txt` 与已下载的真实 tar.gz 核对一致）在 `data/` 上启动服务，经无头 Chrome + CDP 完整走通：登录/登出、设置页下载安装 0.68.0 → 切换使用 → 状态行显示托管路径 → 填 frps 设置并 apply；域名新增 `app.smoke.example.com`（带 `*.smoke.example.com`、`127.0.0.1:8080`、Host 改写），放自签证书后显示「有效 89 天」、续签在无 AK/SK 时提示缺少环境变量、证书详情无私钥；事件页分页/按级别/按域名筛选；切回环境变量、删除托管 0.68.0（popconfirm）、再下载重装并切回托管版本运行。无 JS 异常。
- **未验证**：真实从 GitHub 下载（本机 GitHub 直连超时，用本地镜像 + gh-proxy 取校验和验证）；非 macOS/Linux 平台。

### frpc 管理页 + 配置查看 + GitHub 版本列表（2026-12-26 第五批）

- **配置查看** `GET /api/frpc/config`（需登录，`src/frpc.rs::config_view`）：返回 `{path, exists, source, content, token_redacted, bytes, modified_at, backup_exists, backup_modified_at}`；`source="file"` 读磁盘上的 `<DATA_DIR>/frpc.toml`，文件不存在时 `source="preview"` 按当前设置 + 域名渲染预览；内容经 `redact_secret` + 逐行 `auth.token` 掩码为 `<redacted>`（即使设置 token 与磁盘旧 token 不同也不会回显）。
- **GitHub 可用版本** `GET /api/frpc/versions/available`（`src/frpc_versions.rs::available_versions_view`）：请求 `FRP_RELEASES_API`（默认 `https://api.github.com/repos/fatedier/frp/releases`，`?per_page=30`，12s 超时），解析数组取 `tag_name`，跳过 draft / prerelease / 非 `x.y.z`，按版本降序去重；成功 `{versions, source, live:true, message:null}`；失败回退 `KNOWN_VERSIONS` 并返回 `live:false` + 中文原因（如 HTTP 状态）。
- **新增配置项**：`FRP_RELEASES_API`（`Config.frp_releases_api`，去尾斜杠）。
- **前端新页面 `/frpc`「frpc 管理」**（`web/src/views/Frpc.vue` + 菜单/路由）：frpc 进程卡片（状态/版本/所选版本与 bin/pid/重启次数/最近应用/上次退出 + 应用并重启/重启）、frpc 配置卡片（路径/来源标签/大小/代理数/修改时间/备份状态/复制 + `<pre>` 内容 + token 脱敏说明）、frps 连接设置卡片（serverAddr / serverPort / token 留空不改 / loginFailExit + 端口说明：`serverPort` 是 frpc→frps 控制端口，`vhostHTTPSPort`（通常 443）在 frps 服务端配置，每域名后端端口在域名管理填 `localAddr`）、frpc 版本卡片（已安装列表 + 「从 GitHub 获取可用版本」实时列表/回退提示 + 点选版本填入输入框 + 下载并安装 + 使用/删除）。
- **`Settings.vue` 精简**：只保留 ACME 与续签，加提示链接到「frpc 管理」/「域名管理」；`PUT /api/settings` 仍支持部分字段（frps/frpc 仍可在 frpc 页保存）。
- **验证**：
  - 单测 `frpc_versions::parse_github_releases_filters_and_sorts`（过滤 draft/prerelease/非法 tag/去重/降序，空数组/非数组/非 JSON 报错）。
  - `tests/frpc.rs::config_view_returns_redacted_preview_and_file`（预览 → apply 两次 → 文件+备份；任何情况下不回显新旧 token）。
  - `tests/frpc_versions.rs::available_versions_uses_github_api_and_falls_back`（本地 mock releases 200 / 403 / 连不上）、`api_exposes_available_versions_and_config_preview`（未登录 401、列表 live、配置预览 source=preview）。
  - 浏览器（无头 Chrome + CDP，2026-12-26）：`/frpc` 未登录 → `/login?redirect=/frpc` → 登录回 `/frpc`；配置区显示当前磁盘文件内容（`auth.token = "<redacted>"`，页面无明文 token，含 `web-1`/`customDomains`/`localAddr`）、备份状态与路径；「从 GitHub 获取可用版本」实时返回 `0.72.1 … 0.53.2`（`api.github.com` 本机可达，约 1s；列表标签「实时列表」）；点选 `0.72.1` 填入输入框；点「应用并重启 frpc」toast「已应用配置并重启 frpc」；「保存并应用」frps 设置（token 留空）toast 且自动应用；侧边栏进入「frpc 管理」正常；设置页只保留 ACME/续签 + 跳转链接；无 JS 异常（仅预期内未登录 `/api/auth/me` 401）。
- **未验证**：真实从 GitHub 下载（`FRP_DOWNLOAD_BASE` 指向本地 8077 镜像；GitHub release 资产直连本机超时）；`FRP_RELEASES_API` 指向代理/镜像的行为（由 `Config` 覆盖逻辑 + mock 测试覆盖）。

### 页面布局优化与版本下拉（2026-12-26 第六批）

- **自动安装**（`src/frpc.rs::Actor::ensure_selected_installed`）：`apply()` 与 `restart()` 读取设置后，若选中的是托管版本 `x.y.z` 且 `<DATA_DIR>/frpc/versions/<ver>/frpc` 不存在，则调用 `frpc_versions::download_and_install`（按 `FRP_DOWNLOAD_BASE` 走完整 SHA-256 校验 + tar.gz 安全提取 + `frpc -v` 版本核对 + 原子安装）后继续 verify / 启动；成功后写事件「frpc X 未安装，已自动下载并安装（路径）」，失败则记录最近应用失败 + 错误事件，返回「自动安装 frpc X 失败：…」，**不会悄悄回退到 env 或别的版本**。`run()` 启动时仍只解析选择（不自动联网），由首次 apply/手动重启触发安装。
- **设置语义**：`PUT /api/settings` 的 `frpc.version` 只校验格式（`env` 或 `normalize_version` 通过的 `x.y.z`），不再要求已安装；切换时事件记录「已选择 frpc 版本 X（未安装，应用或重启时自动下载安装）」/「已选择 frpc 版本 X」，随后 `trigger_apply()` 自动安装并重启。
- **状态文案**：`FrpcStatus.message` 在选中托管版本未安装时提示「frpc X 尚未安装：<路径>（应用或重启时会自动下载安装）」；env 缺失仍提示「未找到 frpc 可执行文件：<路径>」。
- **前端版本下拉**（`web/src/components/FrpcVersionSelect.vue`，放在「frpc 进程」卡片 hero 右侧）：触发器显示当前选择与状态（「跟随环境变量 / frpc 0.68.0 · FRPC_BIN」「v0.68.0 · 托管版本」或「未安装 · 应用或重启时自动安装」）；点开是 `n-popover(raw)` 下拉：
  - 环境变量分组：`跟随环境变量 FRPC_BIN`（探测版本、路径、使用中/未找到、选用）；
  - 托管版本分组：已安装版本（使用中 / 选用 / 卸载，卸载用 `n-dialog` 二次确认）；当前选中但未安装的行用琥珀色标出并提供「安装并应用」；
  - 可安装版本分组：GitHub 实时列表（或回退的常用版本）里未安装的版本，按钮「安装并使用」→ `PUT /api/settings` 选中后由后端 apply 自动下载安装并重启；
  - 底部：手动输入版本号「下载并安装」（仅安装不切换，长超时 300s）；刷新、平台与下载源说明；平台不支持或可用列表回退时提示原因。
  - 切换/卸载/安装后通过 `changed` 事件让 `Frpc.vue` 重拉进程状态与配置；选未安装版本时前端在 1.2s / 3.2s / 7s 再刷新版本列表与状态；`/frpc/apply`、`/frpc/restart` 前端请求超时放宽到 600s 以覆盖自动安装耗时。
- **整体布局**：
  - `App.vue`：全局主题（主色 / 圆角 8–10px）、背景 `#f4f6f9`、`.page` 统一纵向 16px 间距、`.page a` 链接色。
  - `MainLayout.vue`：侧边栏 220px（折叠 68px），内联 SVG 导航图标（不引入图标库），品牌区 + 底部「管理面板」；顶栏 64px 显示页面标题 + 路由 `meta.desc` 副标题 + 用户下拉按钮；窄屏（≤960px）自动折叠为图标栏；内容容器最大宽度 1160px 居中；修复 `n-layout` 内层 `.n-layout-scroll-container` 高度导致内容区背景不能撑满视口的问题（设为 flex 列 + `height:100%`）。
  - `Overview.vue`：4 张带左侧色条的统计卡（frpc 进程 / 已启用域名 / 即将过期 / 异常证书，各带跳转链接与提示）；无域名引导条支持直接跳转；最近事件卡片加「全部事件 →」与自动刷新/服务器时间页脚。
  - `Domains.vue`：卡片标题「域名列表」，新增状态汇总 chips（有效 / 即将过期 / 异常 / 签发中 / 未签发 / 总数与已启用）+ 刷新按钮。
  - `Events.vue`：筛选下拉从卡片头部移到卡片内工具栏（级别 / 域名 / 自动刷新提示），空状态与「加载更早」页脚统一。
  - `Settings.vue`：ACME 与续签两张卡片改为 `1fr + 340px` 双列栅格（窄屏单列），底部操作按钮右对齐。
  - `Login.vue`：品牌 Logo/标题/副标题 + 无边框卡片 + 渐变浅绿背景。
  - `Frpc.vue`：进程卡片合并 hero 状态（状态点 + 大标题 + 版本标签 + 使用版本下拉）、4 格指标（PID / 意外退出重启 / 上次退出 / 最近应用）、应用结果条、可执行文件路径；frps 设置改为两行栅格表单（地址+端口 / token+loginFailExit）；配置卡片保持查看/复制/脱敏说明；删除独立的版本卡片。
- **验证**：
  - `cargo clippy --all-targets` 0 告警；`cargo test --all-targets` **110 通过**（68 单元 + 14 api + 7 certs + 11 frpc + 10 frpc_versions）；`npm run build`（`vue-tsc --noEmit && vite build`）通过。
  - 新增 `tests/frpc_versions.rs`：`apply_auto_installs_selected_missing_version`（未安装状态提示 → apply 自动下载校验安装 → 0755/版本/托管 bin/运行中 → 事件含自动安装且无 token）、`restart_auto_installs_selected_missing_version`（预置 frpc.toml → restart 自动安装并启动）、`selecting_uninstalled_version_via_api_auto_installs_on_background_apply`（API PUT 选未安装 0.68.0 → 后台 apply 自动下载安装，版本列表显示已安装且 active）。
  - 更新 `tests/api.rs`（默认 `FRP_DOWNLOAD_BASE` 指向不可达地址避免联网；未安装版本 PUT 返回 200、后台 apply 报「自动安装 frpc 0.61.2 失败」、列表出现 pending 项、事件记录选择未安装版本提示）、`tests/frpc.rs`（选中 0.63.0 且下载源不可达时 apply 报自动安装失败、保持选中不回退）。
  - 浏览器（无头 Chrome + CDP + 真实 frpc 0.68.0 + 8077 本地镜像）：登录后各页面截图核对新布局（侧栏图标与折叠、顶栏副标题、内容容器背景撑满、统计卡、域名 chips、事件工具栏、设置双列、frpc hero）；版本下拉展开列出环境变量 / 托管版本 / GitHub 实时可安装版本；切到环境变量 → 卸载托管 0.68.0（弹窗确认，目录移除）→ 可安装列表点 v0.68.0「安装并使用」→ toast「已选择 frpc 0.68.0（未安装），正在自动下载安装并重启」→ 状态变为托管 0.68.0、运行中、`last_apply.ok=true`「已应用并重启 frpc（1 个代理）」；手动输入 0.68.0「下载并安装」成功；事件含「已选择 frpc 版本 0.68.0（未安装，应用或重启时自动下载安装）」「frpc 0.68.0 未安装，已自动下载并安装」；900px 视口侧栏折叠为 68px 图标栏、下拉不溢出；无 JS 异常。
- **未验证**：真实从 GitHub 默认源下载（本机仍用 8077 本地镜像）；窄屏真机触屏测评（仅无头 Chrome 900px 视口截图核对）。

### frpc 客户端配置与反向解析（2026-12-26 第七批）

- **移除 `FRPC_BIN`**：`Config` 删除 `frpc_bin`；`frpc_versions` 删除 `env` 选择与 `VersionsView.env_bin`、`VersionEntry.kind`；`Settings.frpc_version` / `frpc.version` 设置只接受 `x.y.z`，未设置或非法时回落到 `config.frpc_version`（`FRPC_VERSION`，经 `normalize_version` 校验，默认 `0.68.0`）。`resolve_bin` / `build_view` / `set_bin` / `delete_version` / `ensure_selected_installed` 全部统一回落 `config.frpc_version`；`FrpcVersionSelect.vue` 去掉环境变量分组与 `envEntry`，触发器只显示 `v{x}` 或「未选择版本」。
- **`loginFailExit` 独立选项行**：`Frpc.vue` 把开关从表单内联移到 `.option-row`（左侧标题含 `loginFailExit` + 说明，右侧 `n-switch`），与 TLS / TCP 多路复用选项行一致。
- **高级客户端配置**（参考 gofrp 官方客户端配置）：`settings.rs` 新增键 `frpc.user`、`frpc.transport.protocol` / `pool_count` / `tcp_mux` / `heartbeat_interval` / `heartbeat_timeout` / `tls_enable`、`frpc.log.level`；默认值与校验：protocol ∈ `tcp/kcp/quic/websocket/wss`（默认 tcp）、poolCount 0..=1000（默认 0）、tcpMux 默认 true、heartbeatInterval `-1` 或 1..=3600（默认 30）、heartbeatTimeout 1..=3600（默认 90）、tls.enable 默认 true、log.level ∈ `trace/debug/info/warn/error`（默认 info）、user 为空或 `[A-Za-z0-9_.-]{1,64}`。`Settings::load` 遇到越界/非法值回落默认；`PUT /api/settings` 的 `frpc` 字段校验并记录 `frpc.*` 变更键；`render_config` 仅在非默认值时输出 `user` / `transport.*` / `log.level`（保持 `frpc.toml` 简洁）。`Frpc.vue` 增加「传输与日志（高级）」可收起区（协议、连接池、心跳间隔/超时、TLS、tcpMux、日志级别）。
- **`frpc.toml` 弹窗编辑**（第七批原为「悬浮预览 + 弹窗」，**第九批后续已移除悬浮 popover，只保留点击打开**）：`Frpc.vue` 卡片不常驻 `<pre>`、无悬浮预览；`frpc 客户端配置` 卡片右上角的「frpc.toml」按钮点击打开 `n-modal` 编辑完整文本（工具栏：来源/路径/代理数/备份/修改时间/重新加载/复制 + 解析说明 + 错误提示 + textarea + 底部「关闭 / 解析到界面 / 解析并应用」）。
- **反向解析**（`src/frpc_config.rs` + `PUT /api/frpc/config`）：
  - `parse_config_text`：`toml::from_str`（新增依赖 `toml = "1.2"`）→ 顶层/子表白名单校验（未知键报「暂不支持的配置项「…」」）→ 类型与取值校验（`serverAddr` 必填且经 `validate_server_addr`；`serverPort` 默认 7000；`loginFailExit` 默认 false；`auth.method` 仅 `token`；transport/log 缺省取默认值）；`auth.token` 为 `<redacted>` / 空白 / 缺失时为占位（不修改现有 token），只有新的明文才更新；`[[proxies]]` 解析 `name` / `customDomains` / `plugin.localAddr` 摘要；大小上限 256 KiB。
  - `apply_to`：返回 `(新 Settings, 变更的 settings 键列表, token 是否更新)`；`proxy_warning`：与 `expected_proxies`（按新设置 + 域名管理重新渲染后的代理）对比，不一致提示「…代理段的修改不会保留」（只提示，不写回域名表）。响应 `ParsedSummary { changed: [键名], warnings, proxy_count, token_updated }`，**不包含任何 token 值**；`ParsedFrpcConfig` 故意不派生 `Debug`。
  - `update_config`（需登录 + CSRF）：解析 → `apply_to` → 计算期望代理与 warnings → 有变更时 `Settings::save` 并写事件「从 frpc.toml 解析并更新设置（未应用，等待「保存并应用」）：键…」/「从 frpc.toml 解析并更新设置：键…」→ `apply=true` 时 `trigger_apply()` → 返回 `{applied, parsed, settings}`。
- **验证**：
  - 单测 `src/frpc_config.rs` 7 个：渲染→解析回环无变更；完整配置解析 + `<redacted>` 保留 token + 精确变更键列表；缺省字段默认值 + 缺 token warning + token 保留；空/占位 token 不改；明文 token 更新且重复解析无变更；代理摘要对比（与顺序无关、地址/数量变化提示）；22 组非法配置（语法/缺 serverAddr/未知键/地址/端口/类型/取值范围/proxies 形状）+ 超长拒绝。
  - 集成 `tests/api.rs::frpc_config_parses_back_into_settings`：401 / 403 / 200；`apply=false` 不触发 apply（`last_apply` 仍为 None）；响应与事件不含 token、占位不改 DB token；`changed` 精确列表；proxies 不一致 warning；明文 token 只改 token；重复解析无变更；`apply=true` 写事件（无「未应用」后缀）并触发后台 apply（无 frpc / 下载不可达 → 明确失败记录）；非法 TOML/未知键/缺地址/坏端口/畸形 JSON → 400 且不改已保存设置。
  - 更新 `tests/api.rs`（默认设置断言新字段、PUT frpc 高级字段回显、非法值 400 列表、事件分页测试预置托管 frpc 占位避免后台 apply 事件干扰基准）、`tests/frpc.rs`（`fake_frpc` 写入托管目录、删除 `FRPC_BIN`、`missing_binary`/切换版本断言改为托管目录与默认 `0.68.0`、新增 `render_config_includes_extended_client_options`）、`tests/certs.rs`（假 frpc 放托管目录）、`tests/frpc_versions.rs`（`FRPC_VERSION=0.61.2` 取代 `FRPC_BIN`，版本列表断言去掉 `kind`，切换/删除语义按托管版本）。
  - 构建与检查：`npm run build`（`vue-tsc --noEmit && vite build`）、`cargo test --all-targets`（120 通过）、`cargo clippy --all-targets`（0 告警）。
  - **无头 Chrome + CDP 实测**（新二进制重新启动当前 8090 实例，不再传 `FRPC_BIN`，数据 `data/` 托管 0.68.0 + 真实 frpc）：`/frpc` 无「跟随环境变量 / FRPC_BIN」、版本触发器显示 `v0.68.0 / frpc 0.68.0 · 托管版本`、版本下拉仅托管版本 + GitHub 可安装列表；`loginFailExit` 为独立 `.option-row`；高级区含 protocol/poolCount/heartbeat/TLS/tcpMux/log.level；页面无常驻 `frpc.toml`、无明文 token；悬浮「frpc.toml」出现 popover 预览（来源/路径/脱敏内容/1 个代理/行数截断；**悬浮预览已于第九批后续移除，只保留点击打开**）；点击打开弹窗（`<redacted>`、说明与按钮）；编辑文本加入 `serverPort=7001`、`user=team-a`、`transport.protocol=quic`、`transport.tls.enable=false`、`log.level=debug` 并把代理改名 → 「解析到界面」toast「已解析到界面（5 项设置已保存）…」+ warning「[[proxies]] 与「域名管理」生成的 1 个代理不一致…代理段的修改不会保留」，弹窗关闭、表单回填正确、DB 设置已保存且 token 保留、磁盘 `frpc.toml` 在 apply 前仍为旧内容；重新打开弹窗输入非法 `serverAddr = ` → 弹窗内红色错误「TOML 语法错误…」且不关闭，「重新加载」恢复磁盘脱敏内容；改为完整配置点「解析并应用」→ toast「已解析配置并应用，更新了 1 项设置」、frpc 重启成功 `last_apply.ok=true`「已应用并重启 frpc（1 个代理）」、磁盘 `frpc.toml` 含 `user`/`transport.protocol`/`transport.tls.enable`/`log.level`/`serverPort=7001` 且 token 仍脱敏；再次把 `log.level` 改 warn 应用并还原 debug 成功；全程无 JS 异常。
- **未验证**：`docker-entrypoint.sh` 与新版 Dockerfile 的实际构建/首启（本机无 Docker，需 Linux 服务器补验）；反向解析 `[[proxies]]` 修改后实际重新生成代理的端到端行为由既有 apply 测试覆盖，未用真实 frps 验证。

### 自定义代理与日志完善（2026-12-26 第八批）

- **背景**：此前 `frpc.toml` 只能由「域名管理」为每个域名生成一个 `https2http` 受管代理（`web-<id>`），无法表达已有配置里的 `tcp` 端口映射、`tcpmux`（`httpconnect`）、自带证书路径的 `https` + `https2http` 插件、嵌套的 `requestHeaders.set.*`，也缺 `log.to` / `log.maxDays` / `log.disablePrintColor`。
- **自定义代理**（`migrations/0002_custom_proxies.sql`、`src/custom_proxies.rs`、`src/api/frpc.rs`）：
  - 表 `custom_proxies(id, name UNIQUE, enabled, content, created_at, updated_at)`；`content` 保存**完整的 `[[proxies]]` 块原文**（保留注释与字段顺序；提交时可省略 `[[proxies]]` 头，保存时自动补齐并规范化）。
  - 校验（`parse_proxy_block`）：名称 `[A-Za-z0-9_.-]{1,64}`，**`web-<数字>` 保留给域名管理**；`type` ∈ `tcp/udp/http/https/tcpmux/stcp/sudp/xtcp`；`http/https/tcpmux` 需要 `customDomains` 或 `subdomain`；`tcpmux` 需要 `multiplexer = "httpconnect"`；`tcp/udp` 需要 `remotePort`；`https2http` 插件需要 `crtPath` 与 `keyPath`；无插件代理需要后端地址（`localAddr` 或 `localIP`/`localPort`，`localIP` 默认 `127.0.0.1`）；禁止全局键（`serverAddr`/`serverPort`/`loginFailExit`/`user`/`auth`/`transport`/`log`）；单块上限 32 KiB；错误消息为中文。
  - 冲突校验（`check_conflicts` / `conflict_with_custom_domains`）：启用中的自定义代理之间名称、`customDomains`、`subdomain`、`tcp/udp/tcpmux` 的 `(协议, remotePort)` 不可重复（`tcp` 与 `udp` 同端口不算冲突）；与「域名管理」已录入的域名（主域名 + `extra_domains`）不可重复（400，并指出占用的代理名）；反向 `POST/PUT /api/domains` 若域名落入启用中的自定义代理 → 409。
  - 渲染（`frpc::render_config`）：受管代理在最前，随后按 `id` 追加每个**启用**自定义代理的原始块（停用不输出）；`config_view` 预览与实际 apply 走同一渲染。
  - 视图（`CustomProxyView`）：`{id, name, proxy_type, enabled, summary, local_target, domains, remote_port, content, created_at, updated_at}`；`summary` 形如 `:25565 → 127.0.0.1:25565`（tcp/udp）、`www.koeika.cn → 127.0.0.1:80`（http/https）、`eika.evo.ssh · tcpmux → 127.0.0.1:22`。
  - API：`GET /api/frpc/proxies`；`POST /api/frpc/proxies {content, enabled?=true, apply?=true}`（重名 409、冲突/非法 400、成功返回最新列表并写事件「新增自定义代理「name」（type）」）；`PUT /api/frpc/proxies/{id} {content?, enabled?, apply?=true}`（404/409/400；无变化直接返回；事件「修改自定义代理「name」：重命名/更新配置/启用/停用」）；`DELETE /api/frpc/proxies/{id}?apply=true`（404；事件「删除自定义代理「name」（type）」）。全部需登录 + CSRF，`apply=true`（默认）时 `trigger_apply()`；返回均为最新 `CustomProxyView[]`。
- **日志文件配置**：`settings.rs` 新增 `frpc.log.to`（默认空 = 输出到控制台；≤512 字符、无控制字符）、`frpc.log.max_days`（1..=365，默认 3）、`frpc.log.disable_print_color`（默认 false）；`SettingsView.frpc.log` 为 `{level, to, max_days, disable_print_color}`；`PUT /api/settings` 逐项校验；`render_config` 仅非默认值输出 `log.to` / `log.maxDays` / `log.disablePrintColor`；`frpc_config.rs` 的 `LOG_KEYS` 与 `ParsedFrpcConfig` 增加同样三项；`Frpc.vue` 日志区新增 `log.maxDays`、`log.to`、`log.disablePrintColor`。
- **反向解析同步自定义代理**（`src/frpc_config.rs` + `PUT /api/frpc/config`）：
  - `parse_config_text` 返回整份配置的全部 `[[proxies]]`（`ParsedProxyBlock`，保留原始块；允许 `web-<数字>` 受管名）；`expected_managed_proxies` 生成新设置下的受管代理 `Table` 列表。
  - `managed_proxy_warning`：只比较 `web-<数字>` 代理的**完整表**（按 `name` 排序后 `managed_signature`，含 `plugin.crtPath`/`plugin.keyPath`/`requestHeaders` 等全部字段），不一致（含数量变化）时 warning「与「域名管理」生成的 N 个受管代理不一致…不会保留」，**只提示不写回**；自定义代理块不参与该比较。
  - `custom_proxy_blocks` + `plan_sync`（`src/custom_proxies.rs`）：配置中非受管块按名称匹配：新名称 → 新增（启用）；已存在且表不同 → 更新（保持原启用状态）；未出现在文本中且启用中 → 删除；停用的保留（若出现在文本中只更新内容，返回 `disabled_present` 并 warning「不会自动启用」）。先 `check_conflicts` 再落库（冲突 400 且不改任何数据）。
  - 响应 `ConfigUpdateResponse { applied, parsed:{changed, warnings, proxy_count(受管代理数), token_updated, custom_proxies:{added, updated, removed, total, disabled_present}}, settings, proxies: CustomProxyView[] }`；事件「从 frpc.toml 解析并更新设置…：键；同步自定义代理 +a ~u -r」/「从 frpc.toml 同步自定义代理…：+a ~u -r」（`apply=false` 时带「（未应用，等待「保存并应用」）」后缀）；不记录代理内容。
- **前端**（`web/src/views/Frpc.vue`）：日志区新增 `log.maxDays`（`n-input-number`）、`log.to`、`log.disablePrintColor`（独立选项行）；新增「自定义代理」卡片（刷新 / 新增按钮、空状态、每行：启用 `n-switch` + 名称 `code` + 类型 tag + 已停用 tag + 摘要 + 编辑/删除，删除用 `n-dialog` 确认）；新增/编辑 `n-modal`：快速模板（TCP / UDP / HTTPS 自有证书 / TCPMUX，HTTPS 模板按当前数据目录给出 `crtPath`/`keyPath` 示例）、`textarea` 编辑原始 TOML、启用开关、取消 / 保存并应用；保存后按 900ms / 2.6s / 5s 刷新列表与 frpc 状态。`frpc.toml` 弹窗的说明更新为「`log.*` 设置写回、非受管代理同步为自定义代理、受管代理只提示不写回」。
- **用户旧配置的落位**：`log.to/maxDays/disablePrintColor` → 日志设置；`evo`（`https` + `https2http` 自有证书 + `requestHeaders.set`）、`evo.ssh`（`tcpmux` + `httpconnect`）、`evo.sni` / `evo.terraria` / `evo.mc`（`tcp` 端口映射）→ 各自的「自定义代理」；也可把整份 `frpc.toml` 粘进弹窗点「解析并应用」自动生成。
- **验证**：
  - 单测：`src/custom_proxies.rs` 8 个（tcp 解析保留注释、`https` 插件嵌套 `requestHeaders.set`、tcpmux 与无头字段体、序列化回退、18 组非法输入中文报错、冲突（名称/域名/端口/受管域名、tcp 与 udp 同端口不冲突）、整份配置提取受管与自定义、`plan_sync` 增删改并保留停用）；`src/frpc_config.rs` 9 个（新增 `parses_log_file_fields_and_round_trips`、`custom_proxies_do_not_trigger_managed_proxy_warning`；`proxy_warning_compares_managed_tables_regardless_of_order` 改为整表比对：顺序无关、`localAddr` 变、`crtPath` 变、数量变）；`src/frpc.rs` 新增 `render_config_appends_enabled_custom_proxies`（停用不输出、注释保留、TOML 解析为 2 个代理、受管在前），`render_config_includes_extended_client_options` 增加日志三项；`src/settings.rs` 在 `port_and_renew_days_ranges` 中增加 `validate_log_to` / `validate_log_max_days` 断言。
  - 集成（`tests/api.rs` 17 个）：新增 `settings_log_file_options_round_trip`（默认值、PUT 回显、预览配置字段、非法值 400、清空 `to`）与 `custom_proxies_crud_conflicts_and_config_sync`（401/403、列表、TCP 摘要、重名 409、保留名/受管域名/端口冲突/全局键 400、域名再冲突 409、预览含三类代理、停用后配置消失、编辑改名、改成受管域名 400、撞端口 400、停用代理保留、`PUT /api/frpc/config` 反向同步（受管认证路径不同 → 受管 warning；`+1 ~1 -1`、total 3、names `["minecraft","paused","terraria"]`）、反解析冲突 400 且库不变、删除 404/200、事件文案与「未应用」后缀）。
  - 构建与检查：`npm run build`（`vue-tsc --noEmit && vite build`）、`cargo test --all-targets`（133 通过）、`cargo clippy --all-targets`（0 告警）。
  - **无头 Chrome + CDP 实测**（`/tmp/frpc_custom_e2e.mjs`，23/23 通过；真实 frpc 0.68.0 托管版本 + `data/`）：自定义代理卡片空状态；日志三项显示与回填；TCP / HTTPS 自有证书模板填入并新增（`frpc verify` 通过，受管 1 + 自定义 2 个代理）；`remotePort` 冲突在弹窗内报错且不关闭；启用开关；编辑回填并改端口；`frpc.toml` 弹窗反向解析（移除文本中不存在的启用代理、新增粘贴的 `e2e-pasted`、写回日志三项设置并生成 `/tmp/frpc-e2e.log`、列表自动刷新）；删除（行按钮 + `n-dialog` 确认）；清理后配置回到只有 `web-1` 与 `log.level = "debug"`。截图 `/tmp/frpcert-shots/frpc-proxy-modal.png`、`frpc-custom-after-sync.png`、`frpc-custom-final.png`。
- **未验证**：真实 frps 下这些自定义代理的转发（本机无 frps，仅 `frpc verify` 通过）；`stcp/sudp/xtcp` 仅做字段校验、未实际联调；Docker 环境（同前）。

### frpc 下载源界面配置与多源回退（2026-12-26 第九批）

- **背景 / 原因**：用户发现页面「下载新版本」实际从本地地址（`http://127.0.0.1:8077`）下载。原因是当前 8090 实例启动时带了 `FRP_DOWNLOAD_BASE=http://127.0.0.1:8077`（第四批 E2E 用的 `/tmp/frp-mirror` 本地 release 镜像），而在此之前下载源 / 版本列表源只能通过启动环境变量配置、页面不可见也不可改、只能单源；产品内置默认仍是 GitHub 官方（`src/frpc_versions.rs` 常量与 `Dockerfile` / `docker-compose.yml` / `.env.example`）。同时本机环境 `HTTP_PROXY/HTTPS_PROXY=http://127.0.0.1:65288` 代理 GitHub 不稳定，此前 `reqwest` 未启用 `system-proxy` 导致无法走代理，下载/列表报错只有顶层「error sending request」。
- **设置与校验**（`src/settings.rs`）：
  - 新设置键 `frpc.download_bases`（下载源列表，JSON 数组，默认 `vec![config.frp_download_base]`）、`frpc.releases_apis`（版本列表源列表，默认 `vec![config.frp_releases_api]`）；`Settings::load` 对缺失/非法/空数组回落默认，`Settings::save` 序列化写入；`Settings` 新字段 `frpc_download_bases` / `frpc_releases_apis`。
  - `validate_source_url`：非空、≤512 字符（`MAX_SOURCE_URL_LEN`）、无空白/控制字符、必须 `http`/`https`、必须有主机名、禁止用户名/密码、禁止 `?query` 与 `#fragment`，去掉末尾 `/`；`validate_source_list(label, &[String])`：逐项校验（错误前缀 `{label}「{raw}」：…`）、保序去重、最多 8 个（`MAX_VERSION_SOURCES`），允许空列表（含义为恢复默认）。
  - 视图 `SettingsView.frpc.download = DownloadView { bases, releases_apis, default_base, default_releases_api, customized }`；`customized` 仅在两个列表都等于单元素默认时为 false。`Settings::view(&self, config: &Config)` 签名变更（3 个调用点更新）。
- **接口**（`src/api/settings.rs`、`src/api/frpc.rs`）：
  - `PUT /api/settings` 增加 `frpc.download.bases` / `frpc.download.releases_apis`（均为 `Option<Vec<String>>`）；空数组→恢复为 `config.frp_download_base` / `config.frp_releases_api`；仅修改这两个键**不触发** `trigger_apply()`（不影响 `frpc.toml`）；事件只记录键名 `frpc.download_bases` / `frpc.releases_apis`，不记录任何 URL。
  - `GET /api/frpc/versions/available`：先 `Settings::load`，再 `available_versions_view_sources(&settings.frpc_releases_apis)` 按顺序请求 GitHub releases API，首个成功即返回并标注 `source`；全部失败回退 `KNOWN_VERSIONS` 并在 `message` 汇总各源原因；空列表提示「未配置版本列表源」。
  - `POST /api/frpc/versions/download` 与 `Actor::ensure_selected_installed`（`src/frpc.rs` 自动安装）都改为 `Settings::load` 读取下载源调用多源下载（读取失败时 `ensure_selected_installed` 回落 `config.frp_download_base`）。
- **多源回退**（`src/frpc_versions.rs`）：
  - `download_and_install_from_sources(data_dir, version, base_urls: &[String])` 按序调用 `download_from_source`，每个源都完整执行「取校验文件 → 下载 tar.gz → SHA-256 核对 → 解压只取 frpc → `frpc -v` 核对 → 原子安装」；任一源成功即返回；全部失败时单源保留原始错误、多源返回「所有下载源都失败了（共 N 个）：base → err；…」；每个失败源 `tracing::warn!`；空列表返回「下载源地址为空」。`download_and_install` 改为单源包装。
  - 新增 `describe_error(&dyn std::error::Error)` 把 `source()` 链拼成一行（如 `client error (Connect)：tunnel error: unsuccessful`），替换 7 处网络错误 `map_err`，便于定位失败源原因。`http_client()` 仍先 `crate::init_crypto()`；`Cargo.toml` 为 `reqwest` 增加 `system-proxy` feature（遵循 `HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY` 与系统代理）。
  - `available_versions_view(api_base)` 改为 `available_versions_view_sources(&[api_base.to_string()])` 的包装；`VersionsView` 增加 `download_bases: Vec<String>`（保留 `download_base` = 第一个源），`build_view(config, selected, download_bases)`；`versions_view` 改读 `Settings::load`。
- **前端**（`web/src/components/FrpcVersionSelect.vue`）：页脚显示下载源摘要（多源为 `bases[0] 等 N 个源（按顺序回退）`）+ 「配置下载源」链接；点击链接时先收起下拉（`open.value = false`）再打开弹窗，避免下拉浮在弹窗后面。弹窗 `n-modal`「下载源」**最终版（第四次调整：用户质疑「为什么还有版本源」，移除版本列表源配置）**：宽 580px、`:bordered="false"`，操作区走 `#footer` 插槽。① 顶部两句小字：说明「填仓库的 releases 地址（如 `https://github.com/fatedier/frp/releases`），程序会据此获取版本列表并自动推出下载地址；按顺序尝试（第一条优先），失败自动换下一个」+ 补充「也可以填镜像/加速前缀（如 gh-proxy、自建镜像）；每个源都做 SHA-256 与 `frpc -v` 校验。下拉里的『可安装版本』获取失败会回退内置常用版本，不影响下载」；② 主区只剩下载源：统一列表卡片 `.src-list`（每行 `.src-row` = 灰色序号 + `:bordered="false"` 等宽 `n-input` + 右侧 SVG 图标按钮 `.icon-btn`，`title`/`aria-label` 为上移/下移/删除），列表下添加行 + 「常用」`.preset-chip` 预设（`+ GitHub 官方` `https://github.com/fatedier/frp/releases` / `+ gh-proxy 加速` `https://gh-proxy.com/https://github.com/fatedier/frp/releases`）；③ 不再有「版本列表源」高级区（相关状态/模板/CSS 全部删除）；④ footer：左「恢复默认」（只把下载源重置为 `default_base`），右「取消 / 保存」；保存调用 `PUT /api/settings {frpc:{download:{bases, releases_apis: []}}}`（界面不再配置版本列表源，保存时顺带把它恢复默认），成功后关闭弹窗、清空缓存并重新获取版本列表与可用列表、`emit('changed')`；失败在弹窗内 `.src-error` 显示错误。可用列表来源标签为「实时」/「内置常用」（`title` 为 `available.source`）。`web/src/api/types.ts` 同步 `SettingsView.frpc.download` 与 `FrpcVersionsView.download_bases`。设计说明：版本列表（GitHub releases JSON API）与下载（release 文件前缀）是两类地址（gh-proxy 只代理前者、不代理 api.github.com），后端仍分别保存 `frpc.download_bases` / `frpc.releases_apis` 两个列表，但界面上只保留「下载源」一个列表；版本列表固定走默认（`FRP_RELEASES_API` 或内置 GitHub API），获取失败回退内置常用版本、也能手动输入版本号，不需要用户配置。
- **当前实例恢复**：8090 实例已用新二进制、**不传 `FRP_DOWNLOAD_BASE`** 重启（日志 `/tmp/frpcert-server.log`），默认下载源 `https://github.com/fatedier/frp/releases`、版本列表源 `https://api.github.com/repos/fatedier/frp/releases`；E2E 期间曾被误选为未安装的 `0.72.1`，已用 `PUT /api/settings {"frpc":{"version":"0.68.0","download":{"bases":[],"releases_apis":[]}}}` 切回已安装的 `0.68.0` 并恢复默认源，当前 `/api/frpc/status` 为 `running=true, installed=true, version=0.68.0, last_apply.ok=true`，`frpc.download.customized=false`。
- **验证**：
  - 单测：`src/settings.rs` 新增 `version_sources_are_validated_deduped_and_ordered`（合法源去尾斜杠、拒绝空/无 scheme/ftp/file/javascript/空白/query/fragment/user:pass/仅 scheme/超 512、保序去重、空列表、超 8 个报「最多配置 8 个」、错误前缀含标签与原始值）；新增 `stored_source_list`、`validate_source_url`、`validate_source_list`。
  - 集成（`tests/frpc_versions.rs` 15 个，新增 5 个）：`available_versions_tries_multiple_sources_in_order`（首源 503 → 次源成功且 `source` 为次源；全失败回退且含各源原因；空列表「未配置版本列表源」）；`download_from_sources_falls_back_to_next_source`（不可达 + 校验和不符 → 第三源成功；全失败消息含「所有下载源都失败了」「SHA-256 校验失败」「下载校验文件失败」与坏源地址、无残留；全空白源「下载源地址为空」）；`api_uses_configured_download_sources_and_resets_to_default`（默认视图、非法源 400 且不落库、保存多源顺序、仅改下载源不触发 apply、`/available` 用第二源、`/versions` 返回 `download_base` 与 `download_bases`、`/versions/download` 回退成功、空数组恢复默认、事件含 `frpc.download_bases` 且不含任何源 URL）。`available_versions_uses_github_api_and_falls_back` 消息断言随文案更新为「无法从版本列表源获取版本列表」。`tests/api.rs` 的 `settings_are_validated_and_token_is_write_only` 增加 `frpc.download` 默认值与 `customized=false` 断言。后续三新增 `download_uses_resolved_base_from_releases_source_behind_mirror`（镜像前缀 + releases 地址 → 解析后下载成功）与 `settings_accept_releases_source_and_derive_versions_api`（默认源展示 releases 地址、旧写法等价默认、镜像前缀自定义源、`/frpc/versions` 原样展示、`effective_releases_apis` 推导/回落/显式优先、空数组恢复为 releases 地址）。
  - 构建与检查：`cd web && npm run build`（`vue-tsc --noEmit && vite build`）、`cargo test --all-targets`（**140 通过**）、`cargo clippy --all-targets`（0 告警）。
  - **无头 Chrome + CDP 实测**（`/tmp/frpc_source_e2e.mjs`，**18/18 通过**；实例 8090）：打开「配置下载源」弹窗、弹窗只有下载源一个列表且不含「版本列表源」/「高级」、预设 chip、添加多条与非法 URL 校验报错、上移/下移/删除（按 `aria-label` 定位）、保存后页脚摘要变为多源；通过 `/versions/download` 用本地镜像源回退安装成功；恢复默认后 `bases` 回到 `https://github.com/fatedier/frp/releases`、`releases_apis` 为默认 GitHub API、`customized=false`；事件不含 URL、无 JS 异常。另用 `/tmp/toml_btn_check.mjs` 验证：鼠标移到 `frpc.toml` 按钮上无 `.cfg-pop`/预览文案，点击直接打开「frpc.toml 配置文件」弹窗。截图 `/tmp/frpcert-shots/frpc-source-clean.png`（默认，最终版）、`frpc-source-modal.png`（3 条源）、`frpc-source-modal-saved.png`、`frpc-source-restored.png`、`frpc-toml-modal.png`。
  - **GitHub 实时版本列表**：`GET /api/frpc/versions/available` 经本机代理返回 `0.72.1, 0.72.0, 0.71.1, 0.71.0, 0.70.1`（`live=true`）。
- **未验证**：经本机代理从 GitHub 实际下载 frpc **未能成功实测**——代理 `http://127.0.0.1:65288` 访问 GitHub 间歇 502 / timeout（`tunnel error: unsuccessful`），5 次 curl 也全部超时，判定为环境代理不稳定而非代码问题；下载链路的真实成功路径仍由本地镜像 / axum mock 源验证。Docker 环境（同前）。

### 自定义上传证书（2026-12-26 第十批）

- **背景 / 原因**：用户把旧 `frpc.toml` 里的 `evo`（`https` + `https2http` 自有证书 `/app/frp/cert/koeika.cn.pem`）导入成自定义代理后问「evo 是不是可以通过添加证书实现自动配置？」，得知面板只支持自动签发、不支持导入已有证书后提出「能否添加可自定义添加证书的方式？添加的时候可以选择自定义上传的」。
- **数据模型**：`migrations/0003_domain_cert_source.sql` → `ALTER TABLE domains ADD COLUMN cert_source TEXT NOT NULL DEFAULT 'acme'`。`src/domains.rs`：`CERT_SOURCE_ACME` / `CERT_SOURCE_UPLOAD` 常量、`DomainRow.cert_source`、`CertInfo.cert_source`（空值回落 `acme`）、`record_uploaded`（写 `cert_source='upload'` + `cert_not_after` + `last_renew_at`=上传时间 + 清 `last_error`）、`mark_acme`（切回 `acme` 并清 `last_error`）；`list`/`get`/`find_by_domain`/`insert`/`update` 的 SQL 都带上该列。
- **上传校验**（`src/acme/certfile.rs::prepare_uploaded_cert`）：① 证书/私钥非空、体积上限（证书 256 KiB、私钥 64 KiB）；② 证书链至少一个 `CERTIFICATE` 块且 base64 合法；③ 叶子证书（链上第一张）可解析、未过期；④ SAN 覆盖主域名 + 附加域名（`san_covers` 支持单级泛域名；未覆盖时报「证书 SAN 未覆盖：…（第一张证书 SAN：…；证书链第一张应为叶子证书）」）；⑤ **公私钥匹配**：PKCS#8（`PRIVATE KEY`）用 `rcgen::KeyPair::from_pem` 导出公钥与证书 SPKI 整体比对；PKCS#1（`RSA PRIVATE KEY`）与 SEC1（`EC PRIVATE KEY`）用内置的最小 DER 读取器（`der_tlv` / `der_expect` / `strip_leading_zeros` / `bit_string_bytes` / `spki_public_bits` / `rsa_modulus_from_pkcs1` / `rsa_modulus_from_spki` / `ec_point_from_sec1`）分别比对 RSA 模数与 EC 公钥点；SEC1 缺少 `[1]` 公钥字段时明确报错并提示用 `openssl pkcs8 -topk8 -nocrypt` 转换。校验通过后 `write_cert_files` 原子写入 `certs/<域名>/{fullchain,cert,chain,privkey}.pem`（私钥 0600、目录 0700），失败不影响已有证书。
- **接口**（`src/api/domains.rs`）：
  - `POST /api/domains`：新增 `cert_source`（`acme` / `upload`，缺省 `acme`）、`cert_pem`、`key_pem`；`upload` 时先校验并写证书文件，再插入域名并 `record_uploaded`，不触发签发；`acme` 时行为不变（触发签发）。
  - `PUT /api/domains/{id}/cert`（新增）：`{cert_pem, key_pem}` → 校验 → `state.certs.wait_idle(domain)` 等正在进行的签发结束 → 写文件 → `record_uploaded` → 写事件「上传自定义证书：<域名>（有效期至 …）」→ `trigger_apply`；返回最新 `DomainView`。校验失败 400 且不动旧证书。
  - `PUT /api/domains/{id}`：`cert_source: "acme"` 可把 `upload` 域名切回自动签发（`mark_acme` + 触发签发）；请求切到 `upload` 返回 400（提示用上传接口）；`upload` 域名改主域名/附加域名时只写 `last_error`「域名或附加域名已变更，自定义上传证书可能不再匹配，请重新上传证书」，不触发签发。
  - `POST /api/domains/{id}/renew`：`upload` 域名返回 400「…使用自定义上传证书，不支持自动续签；请在「域名管理」重新上传证书」。
  - `src/certs.rs`：`trigger` / `issue_domain` / `needs_issue` 对 `cert_source = upload` 一律跳过（返回 false / false / Err），新增 `wait_idle(domain)`（拿该域名的签发互斥锁，保证上传写入不会被在途签发覆盖）。
- **前端**（`web/src/views/Domains.vue`、`web/src/api/types.ts`）：新增抽屉「证书方式」单选（`自动签发（Let's Encrypt）` / `自定义上传`），选上传时出现证书链与私钥两个文件选择框（前端只读文件文本，校验交给后端）；列表操作列对所有域名提供「上传」按钮（`upload` 域名用于替换证书，`acme` 域名用于切换为自定义上传），弹窗「上传自定义证书」说明「上传后会覆盖该域名当前的证书文件，并把证书方式切换为「自定义上传」——不会自动续签，到期前需要重新上传」；证书列对 `upload` 域名加「自定义上传」标签、隐藏「续签」；详情面板显示证书方式（自定义上传（不自动续签））与上传时间；编辑抽屉对 `upload` 域名显示提示并提供切回自动签发的选项。
- **验证**：
  - 单元（`src/acme/certfile.rs`，6 个上传相关）：`prepare_uploaded_cert_accepts_valid_chain_and_wildcard_coverage`、`prepare_uploaded_cert_rejects_mismatched_key`（PKCS#8）、`prepare_uploaded_cert_rejects_expired_and_uncovered`、`prepare_uploaded_cert_rejects_malformed_input`、`der_helpers_read_rsa_and_ec_public_material`（DER 长短长度编码、PKCS#1 与 SPKI 模数一致、SEC1 `[1]` 与 SPKI 公钥点一致、缺 `[1]` 报错）、`prepare_uploaded_cert_rejects_pkcs1_and_sec1_key_mismatch`（PKCS#1 对 EC 证书、SEC1 公钥点不符、SEC1 缺公钥字段）。
  - 集成（`tests/api.rs` 新增 1 个）：`uploaded_cert_domains_create_replace_and_switch_source`（401/403；非法输入 400：缺证书、缺私钥、SAN 不覆盖、未知 `cert_source`、自动签发却带证书、公私钥不匹配——且失败不留域名记录；带证书新增 201 且 `cert.cert_source=upload` / `status=valid` / 四个证书文件落盘 / `privkey.pem` 0600 / 响应不含 `key_pem`；`renew` 400；编辑时带 `cert_pem` 400；acme 域名不能经 `PUT /{id}` 改成 upload；改附加域名后 `status=error` 提示重新上传；`PUT /{id}/cert` 替换成功；上传接口对不匹配私钥 400 且不破坏已有证书；给 acme 域名上传证书切到 `upload`、再 `PUT /{id}` 切回 `acme`；事件不含私钥内容）。
  - 全量：`cargo test --all-targets` **156 通过**、`cargo clippy --all-targets` 0 告警、`cd web && npm run build`（含 `vue-tsc`）通过。
  - **本地实例实测**（8090，openssl 生成材料）：PKCS#1（`RSA PRIVATE KEY`）与 SEC1（`EC PRIVATE KEY`）匹配上传均 201；`PUT /api/domains/{id}/cert` 换成不匹配的 RSA / EC 私钥均 400「证书与私钥不匹配」且原证书保留；`upload` 域名 `renew` 400；`data/certs/<域名>/privkey.pem` 为 0600，`data/frpc.toml` 生成对应 `web-<id>` 代理且 frpc 0.72.1 正常运行。
  - **浏览器 E2E**（`/tmp/upload_cert_e2e.mjs`）：新增域名 → 选「自定义上传」→ 选证书/私钥文件 → 保存 → 列表出现该域名与「自定义上传」标签 → 行内「上传」打开弹窗；截图 `/tmp/frpcert-shots/upload-drawer.png`、`upload-domains-page.png`、`upload-modal.png`，无 JS 异常。
- **未验证 / 注意**：真实 Let's Encrypt 签发仍未跑过（与上传路径无关）；上传的证书**不会自动续签**，到期前需管理员重新上传；`upload` 域名若同时被其它服务（Nginx 等）使用同一份证书，那些服务不会跟着更新。

---

## 4. 目录与文件地图

```
/Users/eika/works/e-cert/
├── AGENTS.md                    # 给编码 agent 的约定（留在仓库根目录；构建顺序、硬性规则、当前阻塞、环境注意）
├── README.md                    # 项目说明（用途、快速开始、环境变量、本地开发、目录）
├── docs/
│   ├── PLAN.md                  # 完整计划（未改动，由根目录移入）
│   └── PROGRESS.md              # 本文档（进度 / 交接）
├── Cargo.toml / Cargo.lock      # Rust 工程（lib + bin frpcert + bin frpcert-spike）
├── .cargo/config.toml           # rsproxy.cn 稀疏索引镜像
├── migrations/0001_init.sql     # settings / domains / events（PLAN §6）
├── migrations/0002_custom_proxies.sql  # 自定义代理（完整 [[proxies]] 块原文）
├── migrations/0003_domain_cert_source.sql  # 域名证书来源 acme / upload（自定义上传证书）
├── Dockerfile / docker-entrypoint.sh / docker-compose.yml / .dockerignore / .env.example
├── scripts/                     # 未创建（密码哈希改用 `frpcert hash-password` 子命令）
├── src/
│   ├── lib.rs                   # 模块导出 + init_crypto()（安装 ring 作为 rustls 进程默认 provider）
│   ├── main.rs                  # CLI：serve（默认）/ hash-password / healthcheck；启动 apply、优雅退出
│   ├── config.rs                # 环境变量解析与校验（含 parse_duration、单测）
│   ├── auth.rs                  # argon2 哈希/校验、会话 Cookie 签名、CSRF、常量时间比较、登录限速（单测）
│   ├── db.rs                    # SQLite 连接（WAL）、migrate!、now_iso()、log_event()
│   ├── domains.rs               # 域名校验（local_addr/extra/host rewrite）、CRUD SQL、证书状态推导、证书来源 acme/upload（record_uploaded / mark_acme）（单测）
│   ├── settings.rs              # settings 表读写、SettingsView（token 掩码）、字段与下载源列表校验（单测）
│   ├── events.rs                # 事件查询（过滤 + 分页上限）
│   ├── frpc.rs                  # 配置渲染（非默认才写 user/transport/log；受管代理后追加启用的自定义代理）/ verify / 备份 / 原子替换 / 回滚 / actor 守护 / 选中版本自动安装（单测）
│   ├── frpc_config.rs           # frpc.toml 反向解析：白名单校验/apply_to/managed_proxy_warning（受管代理整表比对）/expected_managed_proxies/log 三项（单测 9 个）
│   ├── custom_proxies.rs        # 自定义代理：解析/校验/保留原注释/冲突检查/CRUD/plan_sync 反向同步/视图（单测 8 个）
│   ├── frpc_versions.rs         # frpc 版本解析 / 源解析（resolve_source：releases 地址 → 下载前缀 + API）/ 多源下载（按序回退）/ SHA-256 / 解压 / 核对 / 原子安装 / 删除 / 多源 GitHub 列表 / describe_error（单测）
│   ├── certs.rs                 # CertManager：签发/续签、每域名互斥与 issuing、调度器、wait_idle；upload 域名不签发不续签（单测）
│   ├── acme/                    # mod.rs / alidns.rs / dns01.rs / certfile.rs（原子落盘、x509 解析、自定义上传证书校验 prepare_uploaded_cert + 公私钥匹配）/ instant.rs（单测）
│   ├── api/
│   │   ├── mod.rs               # AppState、router、ApiError（统一错误 JSON）、Authed 提取器（含 CSRF）、trigger_apply
│   │   ├── auth.rs              # login / logout / me
│   │   ├── overview.rs          # GET /api/overview
│   │   ├── domains.rs           # CRUD / cert / renew / PUT {id}/cert（自定义上传证书）
│   │   ├── settings.rs          # GET / PUT
│   │   ├── events.rs            # GET
│   │   ├── frpc.rs              # status / apply / restart / config（GET 脱敏配置，PUT 反向解析并同步自定义代理）/ proxies（自定义代理 CRUD）/ versions（列表 / GitHub 可用 / 下载 / 删除）
│   │   └── static_assets.rs     # rust-embed web/dist + SPA 回退
│   └── bin/spike.rs             # frpcert-spike
├── tests/
│   ├── api.rs                   # 18 个集成测试（oneshot 驱动 Router；含 PUT /api/frpc/config 反向解析、自定义代理 CRUD/冲突/同步、日志文件选项、自定义上传证书）
│   ├── certs.rs                 # 7 个证书签发/续签集成测试（Mock CertProvider）
│   ├── frpc.rs                  # 11 个 frpc 行为测试（假 frpc 脚本，unix；含 config_view）
│   └── frpc_versions.rs         # 15 个 frpc 版本/源解析/多源回退/GitHub 列表/配置预览/自动安装测试（本地 mock 服务，unix）
├── web/
│   ├── package.json / package-lock.json / index.html / vite.config.ts / tsconfig.json
│   └── src/
│       ├── main.ts / App.vue / env.d.ts
│       ├── api/http.ts          # axios 实例、X-CSRF-Token 注入、401 处理、errorMessage
│       ├── api/types.ts         # 与后端 JSON 对应的类型
│       ├── stores/auth.ts       # pinia 登录态
│       ├── router/index.ts      # 路由 + 守卫 + 标题
│       ├── layouts/MainLayout.vue   # 侧边菜单 + 顶栏 + 用户下拉（退出登录）
│       ├── components/CertStatusTag.vue
│       ├── components/FrpcVersionSelect.vue   # frpc 进程卡片内的版本下拉（托管版本：选用 / 安装 / 卸载 / 手动输入）+「配置下载源」弹窗（列表卡片式下载源多源/排序/预设/恢复默认；只有下载源一个列表，无版本列表源配置；操作区走 #footer）
│       └── views/{Login,Overview,Domains,Frpc,Settings,Events}.vue   # Frpc.vue 含高级配置、frpc.toml 点击弹窗编辑/反向解析（无悬浮预览）、自定义代理卡片与编辑弹窗、日志文件选项；Domains.vue 含证书方式单选（自动签发 / 自定义上传）、行内「上传」与上传弹窗、证书详情
└── .zcode/                      # ZCode 工具自身的工作区配置（保留；已 gitignore）
```

---

## 5. 关键设计与行为备忘

### 配置（环境变量，见 `.env.example`）
- `LISTEN_ADDR`（默认 `0.0.0.0:8090`）、`DATA_DIR`（`/data`）、`FRPC_VERSION`（`0.68.0`：未在「frpc 管理」页选择版本时的默认版本，也是镜像构建/预装 frpc 的版本；**已移除 `FRPC_BIN`**）、`ADMIN_USER`（`admin`）、`ADMIN_PASSWORD_HASH`（argon2 PHC，`$argon2` 开头）或开发用 `ADMIN_PASSWORD`（启动时现场哈希）、`SESSION_SECRET`（≥32 字节）、`ALI_KEY`/`ALI_SECRET`、`ACME_EMAIL`、`ACME_STAGING`（bool，默认 false）、`RENEW_DAYS`（1..365，默认 30）、`CHECK_INTERVAL`（`30s/15m/12h/7d`，默认 12h）、`TZ`、`FRP_DOWNLOAD_BASE`（frpc release 下载前缀，默认 GitHub；**第九批起只是默认兜底**：下载源可在 frpc 页「配置下载源」里配置多源，未设置 `frpc.download_bases` 时用它，镜像构建也共用）、`FRP_RELEASES_API`（GitHub releases API，默认 `https://api.github.com/repos/fatedier/frp/releases`；**同样只是版本列表源的默认兜底**，对应设置 `frpc.releases_apis`）。
- 启动时缺 `ALI_KEY`/`ALI_SECRET` **只告警不退出**（方便无凭据跑 UI；M3 接入签发时需在签发入口校验）。`ADMIN_PASSWORD_HASH` 与 `ADMIN_PASSWORD` 至少一个，否则启动失败；`SESSION_SECRET` 缺失或 <32 字节启动失败。
- `frpcert hash-password`：从 stdin 读一行密码 → 输出 argon2id PHC 字符串（`read -s "?密码: " PW && printf %s "$PW" | ./target/debug/frpcert hash-password`）。
- `frpcert healthcheck`：请求 `http://127.0.0.1:${LISTEN_ADDR 的端口}/api/healthz`（可用 `HEALTHCHECK_URL` 覆盖），用于 compose healthcheck。

### 认证与会话
- 无状态签名 Cookie `frpcert_session = base64url(claims_json).base64url(HMAC-SHA256)`；claims：`{u, csrf, iat, exp}`，TTL 12h；`HttpOnly; SameSite=Lax; Path=/`。
- 所有非 GET/HEAD/OPTIONS 的 `/api/*`（登录除外）必须带 `X-CSRF-Token`（等于 claims.csrf），否则 403 `forbidden`。实现方式：`Authed` 提取器（`src/api/mod.rs`）。
- 登录失败 5 次/5 分钟内锁定 → 429 `too_many_requests` + `Retry-After`（进程内限速；成功登录清零）。用户名与密码都完整校验（常量时间）。
- 错误格式统一：`{"error":{"code":"...","message":"..."}}`；`code` 取值：`unauthorized` `invalid_credentials` `forbidden` `bad_request` `conflict` `not_found` `too_many_requests` `internal_error`。
- 事件日志：登录失败（warn）、登录成功、退出登录、设置更新（只列改动的键名）、域名增/改/删、frpc 应用/失败/回滚/意外退出/手动重启。
- 未做：`Secure` Cookie 标志（管理页走内网 HTTP）、登出吊销（无状态 Cookie 只清浏览器侧）、多用户。

### 域名与证书状态
- 状态优先级：`last_error` 非空 → `error`；否则看证书（优先解析 `<DATA_DIR>/certs/<domain>/cert.pem`，没有则用 `domains.cert_not_after`）：无 → `missing`，已过期 → `expired`，`days_left <= renew_days` → `expiring`，否则 `valid`。`issuing` 已在前端 `CertStatusTag` 预留（M3 用）。
- `renew_days` 取自 settings 的 `renew.days_before`（未设置回落到环境变量 `RENEW_DAYS`）。
- 域名 JSON（`DomainView`）：`{id, domain, extra_domains, local_addr, host_header_rewrite, enabled, created_at, updated_at, cert:{status, cert_source, not_before, not_after, days_left, issuer, serial, san[], last_error, last_renew_at}}`（`cert_source`：`acme` 自动签发 / `upload` 自定义上传；`upload` 时 `last_renew_at` 表示上传时间）。
- 校验规则：主域名不能是泛域名；`extra_domains` 逗号分隔可含 `*.x`，与主域名重复会被剔除；`local_addr` 必须是 `host:port`（域名/IPv4/`[IPv6]`，端口 1..65535，不带协议/路径）；`host_header_rewrite` 为空或 `hostname[:port]`。

### frpc 版本管理与客户端配置（详见 §3 第四批、第六批、第七批、第八批、第九批）
- 托管路径 `<DATA_DIR>/frpc/versions/<x.y.z>/frpc`；**没有环境变量选择**：`frpc.version` 只存 `x.y.z`，未设置或非法时回落 `config.frpc_version`（`FRPC_VERSION`，默认 `0.68.0`）；`resolve_bin` 决定实际可执行文件；`FrpcStatus.bin` / `selected_version` 反映当前选择。
- 版本列表 `installed_versions` 只统计含 `frpc` 文件的合法目录、新版本在前；`VersionsView.versions` 只列已安装托管版本 + 当前选中但未安装的 pending 项（`installed:false, active:true`），不再有 `env_bin` / `kind`。
- **自动安装**：`Actor::ensure_selected_installed` 在 `apply()` / `restart()` 中检查选中的托管版本，文件不存在则从 `FRP_DOWNLOAD_BASE` 下载并走完整校验链安装；失败写入 `last_apply`（ok=false）与错误事件，状态保持选中项不回退。
- 下载源（第九批；**第九批后续三改为「源 = 仓库 releases 地址」**）：`Settings.frpc_download_bases`（settings 键 `frpc.download_bases`；默认/已存值归一化为 `source_display(config.frp_download_base)`，GitHub 官方即 `https://github.com/fatedier/frp/releases`）与 `Settings.frpc_releases_apis`（键 `frpc.releases_apis`，默认 `[config.frp_releases_api]`）。`resolve_source(raw)` 解析源：GitHub 仓库 releases 地址（`/releases`、`/releases/download`、仓库根，可带镜像/加速前缀如 `https://gh-proxy.com/https://github.com/fatedier/frp/releases`，或 `api.github.com/repos/{owner}/{repo}/releases`）→ `download_base = {前缀}https://github.com/{owner}/{repo}/releases/download`、`releases_api = https://api.github.com/repos/{owner}/{repo}/releases`；其它前缀（自建/本地镜像）原样作 `download_base`、无 `releases_api`。`download_and_install_from_sources` 对每个源先 `resolve_source` 再拼 `v{version}/...` 下载（日志/错误汇总展示配置的原始源）；`source_display` 用于默认源/展示归一化；`Config.frp_download_base`（`FRP_DOWNLOAD_BASE`，去尾斜杠）与 `Config.frp_releases_api` 只作默认兜底。版本列表 API：`api::frpc::effective_releases_apis(config, settings)` —— 显式自定义的 `frpc.releases_apis` 优先，否则 `releases_apis_from_sources(&frpc_download_bases)`，推导不出时回落 `frpc.releases_apis`。`available_versions_view_sources` 按顺序请求首个成功即用；`validate_source_url`/`validate_source_list` 校验（http/https、主机名、无 userinfo/query/fragment、≤512 字符、≤8 个、保序去重）；「仅修改下载源」不触发 apply，事件只记键名。第九批后续二起**界面只暴露下载源**（`PUT /api/settings` 仍接受 `frpc.download.releases_apis`，环境变量 `FRP_RELEASES_API` 仍作默认兜底；前端保存下载源时提交 `releases_apis: []` 恢复默认）。`Settings::view` 的 `default_base` 展示 releases 地址，`customized` 按解析后的 `download_base` 等价比较（`/releases` 与 `/releases/download` 均算默认）。`download_supported` 在非 linux/macOS 为 false。
- 注意：`http_client()` 必须 `crate::init_crypto()` 后再 `reqwest::Client::builder()`，否则测试进程/其它入口会因未安装 rustls provider 而 panic；`reqwest` 已启用 `system-proxy`（`Cargo.toml`），会遵循 `HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY` 及系统代理；网络错误用 `describe_error` 输出完整错误链。
- **客户端配置键**（`settings` 表，默认值）：`frpc.user`（空）、`frpc.transport.protocol`（tcp）、`frpc.transport.pool_count`（0）、`frpc.transport.tcp_mux`（true）、`frpc.transport.heartbeat_interval`（30；-1 禁用）、`frpc.transport.heartbeat_timeout`（90）、`frpc.transport.tls_enable`（true）、`frpc.log.level`（info）、`frpc.log.to`（空 = 输出到控制台，≤512 字符且无控制字符）、`frpc.log.max_days`（3，1..=365）、`frpc.log.disable_print_color`（false）。`render_config` 只输出非默认值（默认 transport/log 与官方一致），`user` 非空才输出。
- **自定义代理**（`src/custom_proxies.rs`）：`custom_proxies.content` 存完整 `[[proxies]]` 块原文（含紧邻 `#` 注释），渲染时原样追加；只有文本与解析表不等价时才用 `serialize_proxy_block` 重新序列化。`is_managed_name`（`web-<数字>`）保留给域名管理，自定义代理不可用。冲突：启用中的自定义代理之间名称 / `customDomains` / `subdomain` / `(协议, remotePort)`（tcp/udp/tcpmux）不可重复；与受管域名（主域 + extra）双向校验。`parse_proxy_block` 拒绝全局键、超 32 KiB、非法类型与缺失必填字段。`check_conflicts` 只在「启用」集合上做。
- **反向解析**（`src/frpc_config.rs`）：`parse_config_text` 白名单（`LOG_KEYS = level/to/maxDays/disablePrintColor`）+ 类型/取值校验；`TokenField::{Absent, Placeholder, Value}`（`<redacted>`/空白/缺失 → Placeholder 保留原 token）；`apply_to` 只返回变更键名；`managed_proxy_warning` 仅比较 `web-<数字>` 代理的完整表（排序后 `managed_signature`），只提示不写回；`expected_managed_proxies` 生成受管代理 `Table` 列表；`custom_proxy_blocks` 给出全部非受管块，经 `plan_sync` 同步自定义代理（新增 / 更新 / 删除启用中但未出现者 / 停用保留并 warning）；`PUT /api/frpc/config` 返回 `{applied, parsed:{changed, warnings, proxy_count, token_updated, custom_proxies:{added, updated, removed, total, disabled_present}}, settings, proxies}`；`apply=false` 只保存设置/代理不重启，`apply=true` 保存后 `trigger_apply()`；冲突 400 时不写任何数据。

### 前端页面与菜单
- 侧边栏顺序（第十一批起）：首页 `/`、服务管理 `/frpc`、域名管理 `/domains`、系统设置 `/settings`、日志列表 `/events`（路由 path 不变，只改 `meta.title` 与菜单文案/顺序）。
- 「系统设置」页（第十二批重排）：顶部「配置引导」卡片按顺序列 6 步（部署环境 → 连接 frps → frpc 版本与进程 → 添加域名 → 证书签发凭证 → 签发环境与续签策略），每步按 `/api/settings` + `/api/overview` 的实时状态显示「已完成 / 待配置 / 需注意」+ 说明 + 跳转按钮，右上角显示「已完成 n / 6」；下方两栏：左「证书签发（ACME）」（未配置 AK/SK 时顶部告警）+「自动续签」（7/14/30/60 预设、提示 `CHECK_INTERVAL`），右「运行环境」（只读 `env` 列表）+「配置在哪改」（配置位置速查）；底部 sticky 操作条显示「有未保存的修改 / 所有修改已保存」与「放弃修改 / 重新加载 / 保存设置」。frps 连接设置、frpc 配置查看与版本管理仍在「服务管理」页（后端 `PUT /api/settings` 仍接受 frps/frpc 部分字段）。
- 「使用帮助」页（`/help`，第十三批新增）：菜单第六项，路由 `name: help`；内容全部写在 `web/src/views/Help.vue`（纯前端，无后端改动）：① 顶部简介 + 「打开配置引导 / 添加域名」入口；② 左侧 sticky 目录 10 节（IntersectionObserver 滚动高亮 + `scrollIntoView` 跳转，窄屏收成标签）；③ 正文：会做什么 / 不会做什么、五步上手、页面导览、证书两种方式对比 + 上传校验 + 状态含义、frpc 变更流程 / 版本与下载源 / 自定义代理、环境变量速查（14 项）、部署备份与迁移、常见问题（14 条，支持关键词搜索，搜索时全部展开，无命中显示空状态）、安全须知、当前限制（含「真实签发尚未实测」「证书不会同步到阿里云云产品」）。窄屏表格用 `.table-wrap` 横向滚动（`.table` 在 ≤640px 设 `min-width: 560px`），避免说明列被压成竖排单字。
- **子路径部署（第十四批）**：`BASE_PATH=/frpcert` 时整个面板挂到前缀下（`nest_service` + 根路径只留 `/api/healthz`），`index.html` 的 `<base href>` 被改写成 `/frpcert/`；前端构建用 `base: './'`（资源与动态 import 均为相对路径）、`http.ts` 的 `baseURL = ${basePath}/api`、vue-router 自动读取 `<base href>`；会话 Cookie `Path` 跟随前缀。nginx 侧必须用不带结尾斜杠的 `proxy_pass`（保留完整路径），不能用「剥前缀」写法。
- `GET/PUT /api/settings` 的只读 `env` 段：`{listen_addr, data_dir, admin_user, ali_key_set, ali_secret_set, cert_provider_ready, check_interval_secs}`；密钥只给「是否已设置」，`cert_provider_ready` 由 `AppState::settings_view()` 用 `CertManager::has_provider()` 覆盖（`Settings::view()` 仅按两个环境变量推断）。
- **说明文字统一收进图标**（`web/src/components/InfoTip.vue`）：顶栏标题旁、首页统计卡、卡片标题（`#header` 插槽里的 `.card-title`）、表单标签（`n-form-item` 的 `#label` 插槽，替代 `#feedback`）、选项行标题、各弹窗标题都挂一个「?」图标，悬浮显示多行说明（`white-space: pre-line`）；`App.vue` 里统一 `.card-title` / `.n-form-item-label .info-tip` 等的间距。写静态 `text="…"` 属性时换行用 `&#10;`、尖括号用 `&lt;`/`&gt;`（HTML 实体），动态 `:text` 里用 `\n`。
- 「服务管理」页的版本选择是进程卡片里的下拉组件 `FrpcVersionSelect.vue`（**仅托管版本**：已安装 / 当前未安装待安装 / 可选版本列表；选用、卸载、安装并使用、手动输入版本号下载）；未安装版本选中后由 apply/重启自动安装。下拉页脚显示下载源摘要 +「配置下载源」链接，点击打开「下载源」弹窗：列表卡片内直接编辑/排序（↑↓× 图标按钮）/删除下载源 + 添加行 + 「常用」预设（`GitHub 官方` → `https://github.com/fatedier/frp/releases` / `gh-proxy 加速` → `https://gh-proxy.com/https://github.com/fatedier/frp/releases`），footer 为恢复默认/取消/保存，保存即写 `frpc.download` 设置并刷新列表（界面不再提供版本列表源配置；版本列表由源推导或走默认）。
- 「服务管理」页的表单：连接 frps（地址/端口/token/user）+ `loginFailExit` 独立选项行 + 「传输与日志（高级）」可收起区（protocol/poolCount/heartbeatInterval/heartbeatTimeout/TLS/tcpMux/log.level/log.to/log.maxDays/log.disablePrintColor，收起时显示摘要）；右上角 `frpc.toml` 按钮点击打开编辑/反向解析弹窗（无悬浮预览）。
- 「服务管理」页的「自定义代理」卡片：列出全部自定义代理（启用开关、名称、类型、摘要、编辑/删除）；新增/编辑弹窗提供 TCP / UDP / HTTPS 自有证书 / TCPMUX 模板与原始 TOML 编辑；删除用 `n-dialog` 二次确认。
- `Frpc.vue` 的 `frpc.toml` 弹窗：来源标签/路径/代理数/备份/修改时间/重新加载/复制 + 说明 + 错误 alert + textarea + 「解析到界面」「解析并应用」；解析成功后回填表单与自定义代理列表、关闭弹窗、toast 变更数（含自定义代理 `+a ~u -r`）并逐条 warning；`configActionError` 在弹窗内显示解析错误不关闭。复制用 `navigator.clipboard`（localhost/https 可用，失败提示手动复制）；token 脱敏由后端完成，前端拿不到明文。

### frpc 守护（详见 §3 M4）
- 关键常量（`src/frpc.rs` 顶部）：`INITIAL_BACKOFF=500ms`、`MAX_BACKOFF=30s`、`STABLE_RUN=60s`、`STOP_GRACE=3s`、`DEFAULT_OBSERVE=1500ms`。
- `FrpcManager::start(&config, db)`；测试用 `start_with_observe(config, db, observe)`。`installed`/`version` 在 `start` 里**同步**探测（避免启动竞态）。
- 配置渲染只纳入「启用 + 证书文件存在」的域名；无证书的启用域名会被跳过并在 `message` 里列出。所以「域名启用但还没证 → frpc 不包含它」是预期行为，M3 签发成功后需 `trigger_apply()` 才会纳入。
- 文件：`<DATA_DIR>/frpc.toml`、`frpc.toml.bak`、临时 `frpc.toml.tmp`（失败/成功都会清理）；三者都含 frps token，权限 0600。`frpc` 子进程输出与 `verify` 报错里的 token 会替换为 `<redacted>`。
- 最近应用结果 `last_apply` 持久化在 settings 内部键 `frpc.last_apply`（JSON `ApplyResult`），`FrpcManager` 启动时从 DB 恢复；主进程启动时仍会先 `apply()` 一次，所以页面上的「最近应用」会是启动那次的最新结果。`last_exit` / `restarts` 仅在内存。

### ACME 相关（已写好，待实测）
- 账户文件：`<account_dir>/account-staging.json` / `account-prod.json`（0600，`AccountCredentials` 的 JSON）。
- 签名：ECDSA P-256（`rcgen::PKCS_ECDSA_P256_SHA256`），CSR 跳过 subject；私钥输出 PKCS#8 PEM（`-----BEGIN PRIVATE KEY-----`）。
- staging / 生产 URL 用 `LetsEncrypt::Staging.url()` / `Production.url()`。
- `RetryPolicy`：`poll_ready` 300s、`poll_certificate` 180s、初始延迟 2s；传播轮询 5s/次、默认超时 300s；传播确认后再等 5s（`settle_delay`）。
- `instant-acme` **0.8.6 是 handle 式 API**（与旧版不同）：`Account::builder()?.create(&NewAccount{..}, url, None)` / `.from_credentials(creds)`；`account.new_order(&NewOrder::new(&identifiers))`；`order.authorizations()` 流 → `authz.challenge(ChallengeType::Dns01)` → `challenge.identifier().to_string()`、`challenge.key_authorization().dns_value()`、`challenge.set_ready()`；`order.poll_ready(&policy)`；`order.finalize_csr(csr_der)`；`order.poll_certificate(&policy)`。

### 已实现接口清单
| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/api/healthz` | 免登录，`{status:"ok",version}` |
| POST | `/api/auth/login` | `{username,password}` → `{username,csrf_token}` + Set-Cookie；错误 401 `invalid_credentials`；限速 429 |
| POST | `/api/auth/logout` | 需登录 + CSRF；清 Cookie |
| GET | `/api/auth/me` | 需登录；`{username,csrf_token}` |
| GET | `/api/overview` | 需登录；`{version, frpc:{installed,running,pid,version,config_path,last_apply,last_exit,restarts,message}, domains:{total,enabled,expiring,expired,error}, recent_events[≤10], server_time}` |
| GET | `/api/domains` | 需登录；`DomainView[]` |
| POST | `/api/domains` | 需登录 + CSRF；`{domain, extra_domains?, local_addr, host_header_rewrite?, enabled?, cert_source?, cert_pem?, key_pem?}` → 201；400/409（409 也用于与启用中的自定义代理域名冲突）；`cert_source=upload` 时必须带 `cert_pem`+`key_pem`（先校验并落盘，不触发签发），`acme` 时不接受证书内容；成功触发 `trigger_apply` |
| PUT | `/api/domains/{id}` | 同上（全量字段，不含证书内容）；改主域名会清空证书字段；`cert_source: "acme"` 可把上传域名切回自动签发，请求切到 `upload` 返回 400（请用上传接口）；`upload` 域名改主域名/附加域名只写 `last_error` 提示重新上传；404/409（含与自定义代理域名冲突） |
| DELETE | `/api/domains/{id}?delete_certs=0\|1` | 需登录 + CSRF；`{ok, deleted_files}` |
| GET | `/api/domains/{id}/cert` | `CertInfo`；没有证书文件时 404；签发中 `status` 为 `issuing` |
| PUT | `/api/domains/{id}/cert` | 需登录 + CSRF；`{cert_pem, key_pem}` 上传/替换自定义证书并把来源切为 `upload`（校验 PEM/有效期/SAN 覆盖/公私钥匹配，原子写入 `certs/<域名>/`，随后 `trigger_apply`）；校验失败 400 且不动旧证书；返回最新 `DomainView` |
| POST | `/api/domains/{id}/renew` | 需登录 + CSRF；强制重新签发（不受阈值限制，也用于重试失败），后台执行立即 202 `{ok:true,status:"issuing"}`；无 provider 400；已在签发中 409；不存在 404；`upload` 域名 400（不支持自动续签） |
| GET | `/api/settings` | `{frps:{server_addr,server_port,auth_token_set,login_fail_exit}, acme:{email,staging}, renew:{days_before}, frpc:{version,user,transport:{protocol,pool_count,tcp_mux,heartbeat_interval,heartbeat_timeout,tls_enable},log:{level,to,max_days,disable_print_color}, download:{bases,releases_apis,default_base,default_releases_api,customized}}}` |
| PUT | `/api/settings` | 部分更新（只处理出现的字段；`auth_token` 空 = 不改；`frpc.version` 只接受 `x.y.z`，未安装也可先选中，由 apply/重启自动下载安装；`frpc.user`/`transport`/`log`（含 `to`/`max_days`/`disable_print_color`）逐项校验并记录 `frpc.*` 变更键；`frpc.download.bases`/`releases_apis` 为有序源列表（空数组=恢复默认，非法 400），仅改这两项不触发 `trigger_apply`，事件只记键名不记 URL）；其余变更保存后触发 `trigger_apply` |
| GET | `/api/events` | `limit`（默认 50，上限 500）、`domain_id`、`level`（info/warn/error）、`before_id`（游标分页：`id < before_id`，取更早的一页） |
| GET | `/api/frpc/status` | `FrpcStatus`（含 `bin`、`selected_version`） |
| GET | `/api/frpc/config` | 需登录；`FrpcConfigView`（`source: file/preview`，`auth.token` 脱敏为 `<redacted>`，路径/大小/修改时间/备份信息） |
| PUT | `/api/frpc/config` | 需登录 + CSRF；`{content, apply?=true}` → 解析 `frpc.toml` 更新设置并同步自定义代理（`{applied, parsed:{changed, warnings, proxy_count, token_updated, custom_proxies:{added, updated, removed, total, disabled_present}}, settings, proxies}`）；非法 TOML/未知键/坏值/同步冲突 400；响应与事件不含 token 与代理内容；`apply=true` 触发 `trigger_apply` |
| GET | `/api/frpc/proxies` | 需登录；`CustomProxyView[]`（`{id, name, proxy_type, enabled, summary, local_target, domains, remote_port, content, created_at, updated_at}`） |
| POST | `/api/frpc/proxies` | 需登录 + CSRF；`{content, enabled?=true, apply?=true}` → 新增自定义代理并返回最新列表；非法块 400、重名 409、冲突 400；写事件；`apply` 触发 `trigger_apply` |
| PUT | `/api/frpc/proxies/{id}` | 需登录 + CSRF；`{content?, enabled?, apply?=true}`（缺省字段保持不变）→ 更新并返回最新列表；404 / 409 重名 / 400 冲突或非法；无变化直接返回列表 |
| DELETE | `/api/frpc/proxies/{id}?apply=true` | 需登录 + CSRF；删除并返回最新列表；404；`apply` 触发 `trigger_apply` |
| GET | `/api/frpc/versions/available` | 需登录；按 `effective_releases_apis` 顺序请求（显式 `frpc.releases_apis` 优先，否则从下载源推导 GitHub API，再回落默认 `FRP_RELEASES_API`），首个成功即返回 `{versions, source, live, message}`；全部失败回退内置常用版本并汇总原因；空列表提示未配置 |
| GET | `/api/frpc/versions` | 需登录；`VersionsView`（当前选择 / 托管版本列表（含未安装的当前选中项）/ 常用版本 / 平台 / 下载源 `download_base` + `download_bases` / 是否支持下载） |
| POST | `/api/frpc/versions/download` | 需登录 + CSRF；`{version}` → 按 `frpc.download_bases` 顺序回退下载、校验安装后返回 `VersionsView`；版本号非法 / 全部源失败（逐源原因）/ 校验失败 / 版本不符 400 |
| DELETE | `/api/frpc/versions/{version}` | 需登录 + CSRF；删除托管版本目录并返回 `VersionsView`；正在使用或未安装 400 |
| POST | `/api/frpc/apply` | 需登录 + CSRF；成功 200 + `FrpcStatus`；失败 400 `bad_request`（message 为原因） |
| POST | `/api/frpc/restart` | 需登录 + CSRF |
| — | 其他非 `/api/*` | 返回 `web/dist` 内嵌资源；未命中回退 `index.html`（SPA）；`/api/*` 未命中 404 JSON |

> **尚未实现**：`settings` 里的 `admin.username` 不落库（用 `ADMIN_USER` 环境变量）。`last_apply` 已持久化到 settings 内部键 `frpc.last_apply`（`FrpcManager` 重启后仍在；不通过设置接口暴露；主进程启动时会立即 apply 一次并更新）；`last_exit` / `restarts` 仍只在内存。

### 证书签发 / 续签（M3，详见 §3 M3）
- 触发：新增域名自动触发；编辑时主域名或 `extra_domains` 变化才触发；调度器每 `CHECK_INTERVAL`（启动 5s 后首轮）；手动 `POST /api/domains/{id}/renew`（202，强制重新签发，不受剩余天数阈值限制）。
- 同域名互斥（每域名 `tokio::sync::Mutex` + `issuing` 集合）：签发期间 `cert.status = "issuing"`（覆盖其他状态，其余字段仍取旧证书）；重复触发不新增任务、签发中 renew → 409。
- 成功：`cert_not_after`、`last_renew_at`、清 `last_error`，写事件，并在 frpc 可用时自动 `apply`（把拿到证书的域名纳入 `frpc.toml`）；失败：只写 `last_error` + error 事件，**旧证书文件与 `cert_not_after` 原样保留**（状态 `error`，调度器下轮继续重试）。
- 没有 `ALI_KEY` / `ALI_SECRET`（`provider = None`）时：创建 / 编辑 / 调度器都不触发签发、不写错误（域名保持 `missing`）；手动续签返回 400 并提示缺少环境变量。
- `acme.staging` / `acme.email` 来自 settings（未设置回落环境变量 `ACME_STAGING` / `ACME_EMAIL`）；证书目录 `<DATA_DIR>/certs/<domain>/`、ACME 账户 `<DATA_DIR>/acme/account-{staging,prod}.json`。

---

## 6. 数据库（`migrations/0001_init.sql` + `0002_custom_proxies.sql` + `0003_domain_cert_source.sql`，与 PLAN §6 一致，仅新增表/列）

- `settings(key, value)`：`frps.server_addr`、`frps.server_port`（默认 7000）、`frps.auth_token`（明文存 DB，API 不返回）、`frps.login_fail_exit`、`acme.email`、`acme.staging`、`renew.days_before`；frpc 客户端配置：`frpc.version`（仅 `x.y.z`，未设置回落 `FRPC_VERSION`）、`frpc.user`、`frpc.transport.protocol` / `frpc.transport.pool_count` / `frpc.transport.tcp_mux` / `frpc.transport.heartbeat_interval` / `frpc.transport.heartbeat_timeout` / `frpc.transport.tls_enable`、`frpc.log.level` / `frpc.log.to` / `frpc.log.max_days` / `frpc.log.disable_print_color`；下载源（第九批；后续三改存「源」）：`frpc.download_bases`（GitHub 源归一为 `.../releases` 展示/存储，读入时经 `source_display` 归一）、`frpc.releases_apis`（JSON 字符串数组，缺失/非法回落默认；`/available` 实际用 `effective_releases_apis` 从下载源推导，显式自定义时优先）。
- `domains(...)`：`cert_not_after` 只在 M3 写入（目前仅 `GET /cert` 与列表展示读取；M2 的删除/重置会清 `cert_not_after`/`last_renew_at`/`last_error`）；`cert_source TEXT NOT NULL DEFAULT 'acme'`（`0003_domain_cert_source.sql`）：`acme` = 自动签发/续签，`upload` = 自定义上传（`record_uploaded` 写入，`mark_acme` 切回）。
- `events(id, domain_id, level, message, created_at)`；时间统一 UTC ISO8601 秒精度（`2026-12-25T15:22:11Z`）。
- `custom_proxies(id, name UNIQUE, enabled, content, created_at, updated_at)`（`0002_custom_proxies.sql`）：`content` 为完整 `[[proxies]]` TOML 块原文（含注释），`enabled` 0/1；无外键（与域名仅靠冲突校验保证唯一）。
- `settings` 另有内部键 `frpc.last_apply`（`ApplyResult` JSON，仅后端读写，不进入 `SettingsView`）；`Settings::save` 只 upsert 已知键，不会清除它。

---

## 7. 环境与工具链（本机现状，macOS arm64）

| 项 | 状态 |
|---|---|
| 工作目录 | `/Users/eika/works/e-cert`（**不是 git 仓库**；FrpCert 就地建在根目录，未建 `frpcert/` 子目录；ZCode 脚手架残留已于 2026-12-26 清理，见 §9 第 10 条；`.zcode/` 是 ZCode 工具自身配置，保留） |
| Rust | 1.96.0（`rustc`/`cargo`/`clippy` 可用），edition 2024；`.cargo/config.toml` 用 `rsproxy.cn` 稀疏索引 |
| Node / npm | **26.15.1 / 11.21.3**，手动安装到 `~/.local/share/node/v26.15.1`，软链在 `~/.local/bin/{node,npm,npx,corepack}`（已在 PATH）。`brew install node` 因 ghcr.io 下载卡死被放弃。已安装 npm 依赖，`web/package-lock.json` 已生成 |
| Docker | **没有**（Docker Desktop / podman / colima 都没有）。Dockerfile/compose 已写好但**从未构建过** |
| frpc | 本机没有系统级 frpc；联调使用真实 frpc 0.68.0（`data/frpc/versions/0.68.0/frpc`，由本地 8077 镜像安装）或假脚本 `/tmp/frpcert-e2e/fake-frpc`（放到 `<DATA_DIR>/frpc/versions/0.68.0/frpc` 使用） |
| Python3 / openssl / jq | 可用（3.15 / OpenSSL 4.1 / jq 1.7）；Python 仅用于独立核算签名向量 |
| 网络 | crates（rsproxy）、npm（npmmirror）、GitHub、Let's Encrypt staging、alidns 均可访问；ghcr.io 很慢 |

**关键依赖与版本（`Cargo.toml`）**：axum 0.8.9、sqlx 0.9.1（features：`runtime-tokio,sqlite,migrate,macros`，`default-features=false`）、tokio 1.55（含 `io-util`）、instant-acme **0.8.6**（`default-features=false, features=["hyper-rustls","ring"]`）、rcgen 0.14.12、reqwest 0.13.5（`rustls-no-provider, json`）+ `rustls 0.23`（`ring, std, tls12`）、hickory-resolver 0.26.4、x509-parser 0.18.1、argon2 0.6.0、hmac 0.13 / sha1 0.11 / sha2 0.11、rust-embed 8.14、mime_guess 2、chrono 0.4.46、clap 4.6、dotenvy、uuid v4、thiserror 2、anyhow 1、toml 1.2（第七批反向解析）、`[target.'cfg(unix)'.dependencies] libc 0.2`；dev：tempfile、tower 0.5（util）。
**前端依赖**：vue 3.5.48、vue-router 5.7.7、pinia 4.1.1、naive-ui 2.45.3、axios 1.23.0、vite 8.4.6、@vitejs/plugin-vue 6.1.2、typescript 6.0.3、vue-tsc 3.4.4。

**重要构建顺序**：`src/api/static_assets.rs` 用 `#[derive(RustEmbed)] #[folder = "web/dist"]`，**`cargo build` 前必须存在 `web/dist`**（先 `cd web && npm run build`）。debug 构建运行时从磁盘读 `web/dist`（改前端只需重新 `npm run build`，不用重编 Rust）；release 构建内嵌。

---

## 8. 本地运行与复验命令

### 8.1 构建 & 测试

```bash
cd /Users/eika/works/e-cert
cd web && npm run build && cd ..          # vue-tsc 类型检查 + vite → web/dist（Rust 编译需要它）
cargo test --all-targets                  # 140 个：90 单元 + 17 api + 7 certs + 11 frpc + 15 frpc_versions
cargo clippy --all-targets                # 当前无告警
cargo build --bin frpcert                 # 调试二进制 target/debug/frpcert
```

### 8.2 任务清单里的「当前 demo 实例」（2026-12-26 状态）

- **第九批实测后的当前实例（运行中，`data/` 目录即仓库下 `/Users/eika/works/e-cert/data`，已被 `.gitignore` 忽略）**：`DATA_DIR=/Users/eika/works/e-cert/data LISTEN_ADDR=127.0.0.1:8090 SESSION_SECRET=0123456789abcdef0123456789abcdef ADMIN_USER=admin ADMIN_PASSWORD=local-dev-password-2026 ACME_STAGING=true ./target/debug/frpcert serve`（**不传 `FRPC_BIN`，也不再传 `FRP_DOWNLOAD_BASE`**，下载源/版本列表源用 GitHub 默认；日志重定向 `/tmp/frpcert-server.log`）；`8077` 为临时 release 镜像（`python3 -m http.server 8077 --directory /tmp/frp-mirror`，仅 /tmp 镜像仍在，不再作为实例默认源）。账号 `admin` / `local-dev-password-2026`（仅本地测试）。数据含域名 `app.smoke.example.com`（`*.smoke.example.com`、`127.0.0.1:8080`、Host 改写 `app.internal`）与自签证书；托管 `0.68.0` 与 `0.72.1` 为真实 frpc（第九批后续三重启后当前选中并运行 `0.72.1`，实例 pid 93671 / frpc pid 93690）；设置：frps `frps.example.com:7001`、token `local-test-token-123`、`loginFailExit=false`、`frpc.user=team-a`、`transport.protocol=quic`、`tcp_mux=true`、`heartbeat_interval=30`、`heartbeat_timeout=90`、`tls_enable=false`、`log.level=debug`（浏览器实测写入，仅本地测试值），第八批实测后 `log.to=""`、`log.max_days=3`、`log.disable_print_color=false` 已恢复默认；自定义代理已清空（E2E 用条目全部删除）；`frpc.download` 为 GitHub 默认（`bases=["https://github.com/fatedier/frp/releases"]`、`releases_apis=["https://api.github.com/repos/fatedier/frp/releases"]`、`customized=false`；旧库里存的 `/releases/download` 在 `Settings::load` 归一为 `.../releases`）；`data/frpc.toml` 含对应 `user/transport.*/log.level` 且 token 已脱敏，`last_apply` 为「已应用并重启 frpc（1 个代理）」。**13:38 按用户旧配置重配 demo 数据**：删除 smoke 域名（含证书）与旧设置，导入自定义代理 `evo`（https + 自有证书 https2http）、`evo.ssh`（tcpmux）、`evo.sni` / `evo.terraria` / `evo.mc`（tcp），设置 `frps.example.com:7000`、`user=eika`、`log.to=log/frpc.log`、其余传输/日志为默认；`data/frpc.toml` 含 5 个自定义代理且 token 已脱敏，`last_apply` 为「已应用并重启 frpc（5 个代理）」，frpc 0.72.1 运行中。**排查记录**：第八批 E2E 期间曾把 `frpc.version` 误选为镜像里没有的 `0.72.1` 导致启动 apply 失败，已用 `PUT /api/settings` 切回已安装的 `0.68.0` 恢复；第九批 E2E 期间又因下拉里点到「安装并使用」把 `frpc.version` 选成 `0.72.1`（未安装，且本机代理到 GitHub 不稳定自动下载失败），已用 `PUT /api/settings {"frpc":{"version":"0.68.0","download":{"bases":[],"releases_apis":[]}}}` 切回已安装的 `0.68.0` 并恢复默认下载源（当前 `last_apply.ok=true`「已应用并重启 frpc（1 个代理）」）；`/tmp/frpc-e2e.log` 已删除。**清理方法**：停服后 `rm -rf data/`（仅测试数据）。
- **第十批（自定义上传证书）后的实例状态**：已用最新二进制重启（不传 `FRPC_BIN` / `FRP_DOWNLOAD_BASE`）；域名 `upload.demo.example.com`（附加 `www.upload.demo.example.com`、后端 `127.0.0.1:8080`、`cert_source=upload`、openssl 自签证书、状态「有效」），`data/certs/upload.demo.example.com/privkey.pem` 为 0600；`data/frpc.toml` 含受管代理 `web-3`（指向该证书）+ 用户的 5 个自定义代理（`evo` / `evo.ssh` / `evo.sni` / `evo.terraria` / `evo.mc`），frpc 0.72.1 运行中。E2E 与 openssl 校验用的临时域名（`pkcs1.demo.example.com` / `sec1.demo.example.com`）已删除。第十一批（菜单改名 + 图标说明）后已用最新二进制重启并重新 apply，`data/frpc.toml` 头部注释为「推荐在「服务管理」页修改」，frpc 0.72.1 运行中（6 个代理）。
- 第二批的 `/tmp/frpcert-e2e` 假 frpc demo 当前未在跑（2026-12-26 第二批记录时曾在跑：`frpcert` pid 34064 + 假 frpc 34070；切换工具时被停掉，数据目录 `/tmp/frpcert-e2e/data` 完好、无遗留进程）。**注意 `FRPC_BIN` 已移除**：先把假脚本放进托管目录再启动：
  `mkdir -p /tmp/frpcert-e2e/data/frpc/versions/0.68.0 && cp -p /tmp/frpcert-e2e/fake-frpc /tmp/frpcert-e2e/data/frpc/versions/0.68.0/frpc`
  `DATA_DIR=/tmp/frpcert-e2e/data LISTEN_ADDR=127.0.0.1:8090 ADMIN_USER=admin ADMIN_PASSWORD_HASH="$(cat /tmp/frpcert-e2e-hash.txt)" SESSION_SECRET=0123456789abcdef0123456789abcdef ./target/debug/frpcert serve`
- 账号 `admin` / 密码 `e2e-password-123`（哈希在 `/tmp/frpcert-e2e-hash.txt`）；`SESSION_SECRET` 是测试值，**不要用于生产**。
- `/tmp/frpcert-e2e/data` 里有：一个测试域名 `app.demo.example.com`（`extra_domains=*.demo.example.com`、`local_addr=127.0.0.1:8080`、`host_header_rewrite=app.internal`）、一张 openssl 生成的真实 90 天自签证书 `certs/app.demo.example.com/{fullchain,cert,privkey}.pem`（SAN 含主域名 + `*.demo.example.com`，页面显示「有效 / ~89 天」）、`frpc.toml`、`app.db`；设置里 `frps.example.com:7002`、token `demo-token-123`。
- 该 demo 环境**未设置 `ALI_KEY`/`ALI_SECRET`**（`provider = None`）：点「续签」会返回 400「未配置 ALI_KEY / ALI_SECRET…」；手工放置的证书文件足以让该域名被纳入 frpc 配置（1 个代理，运行中）。
- 假 frpc 脚本 `/tmp/frpcert-e2e/fake-frpc`：`-v` 输出 `0.68.0`；`verify` 遇到 `TRIGGER_VERIFY_FAIL` 退出 1；`-c` 运行时遇到 `TRIGGER_CRASH` 退出 1，否则循环直到 SIGTERM。
- 重新起一个干净 demo（会清空现有 demo 的域名/证书；想保留现有数据就只跑上面那条启动命令）：

```bash
cd /Users/eika/works/e-cert
cargo build --bin frpcert
rm -rf /tmp/frpcert-e2e/data && mkdir -p /tmp/frpcert-e2e/data/frpc/versions/0.68.0
cp -p /tmp/frpcert-e2e/fake-frpc /tmp/frpcert-e2e/data/frpc/versions/0.68.0/frpc
DATA_DIR=/tmp/frpcert-e2e/data LISTEN_ADDR=127.0.0.1:8090 \
ADMIN_USER=admin ADMIN_PASSWORD='e2e-password-123' ADMIN_PASSWORD_HASH= \
SESSION_SECRET=0123456789abcdef0123456789abcdef ./target/debug/frpcert serve
# 浏览器打开 http://127.0.0.1:8090
```

### 8.3 curl 冒烟（登录 → 拿 CSRF → 带 Cookie 与 `X-CSRF-Token` 调接口）

```bash
J=/tmp/cj.txt; BASE=http://127.0.0.1:8090
curl -sS -c $J -H 'Content-Type: application/json' -d '{"username":"admin","password":"e2e-password-123"}' $BASE/api/auth/login > /tmp/login.json
CSRF=$(jq -r .csrf_token /tmp/login.json)
curl -sS -b $J $BASE/api/settings
curl -sS -b $J -H "X-CSRF-Token: $CSRF" -H 'Content-Type: application/json' -X POST \
  -d '{"domain":"app.example.com","extra_domains":"*.example.com","local_addr":"127.0.0.1:8080"}' $BASE/api/domains
curl -sS -b $J $BASE/api/frpc/status | jq .
curl -sS -b $J -H "X-CSRF-Token: $CSRF" -X POST $BASE/api/frpc/apply
curl -sS -b $J -H "X-CSRF-Token: $CSRF" -X POST $BASE/api/domains/1/renew   # 已配 ALI_KEY/SECRET 时 202（status issuing），否则 400；签发中再点 409
# frpc.toml 反向解析（apply=false 只保存设置；token 保持 <redacted> 不改）
curl -sS -b $J $BASE/api/frpc/config | jq -r .content > /tmp/frpc.toml
curl -sS -b $J -H "X-CSRF-Token: $CSRF" -H 'Content-Type: application/json' -X PUT \
  -d "$(jq -n --rawfile c /tmp/frpc.toml '{content:$c,apply:false}')" $BASE/api/frpc/config | jq '{applied, parsed, frpc: .settings.frpc}'
```

### 8.4 staging 签发 spike（等用户提供域名 + `.env` 后执行）

```bash
cd /Users/eika/works/e-cert
# 1) 先只读检查 AK/SK 与签名、托管主域名解析（不改任何 DNS 记录）
cargo run --bin frpcert-spike -- --domain <测试域名> --check-only
#    期望：打印「托管主域名 / 主机记录(_acme-challenge[.子域]) / 当前 TXT 记录 N 条」
#    常见失败：
#      - timeout / connect：网络或 endpoint 不通
#      - code=SignatureDoesNotMatch / InvalidAccessKeyId：AK/SK 不对
#      - code=Forbidden.RAM：RAM 权限不足
#      - 找不到托管主域名（ZoneNotFound）：域名没接入阿里云云解析，或 AK 不是该账号
# 2) 再跑 staging 签发（默认 staging；会临时加/删一条 _acme-challenge 的 TXT，不改其它记录）
cargo run --bin frpcert-spike -- --domain <测试域名> [--extra '<*.测试域名>'] [--email you@example.com]
#    输出：SAN / 颁发者 / 序列号 / notBefore / notAfter 及 .spike/certs/<domain>/ 下 4 个文件
# 3) 核对产物（staging 证书颁发者为 (STAGING) Let's Encrypt）
openssl x509 -in .spike/certs/<domain>/cert.pem -noout -subject -issuer -dates -ext subjectAltName
ls -l .spike/certs/<domain>/        # privkey.pem 应为 0600；.spike/ 已在 .gitignore
```

spike 产物位置：`.spike/certs/<domain>/`、ACME 账户 `.spike/acme/account-staging.json`（均已 gitignore）。
**如果 spike 失败**：按 PLAN §5.2 先修 `src/acme/alidns.rs` / `instant.rs`；若短时间内无法打通，再考虑 B2 fallback（调用 `acme.sh` 的 `dns_ali` 流程，Rust 管理面对话框里只暴露 `CertProvider` trait，换实现不影响上层）。

---

## 9. 与 PLAN.md 的偏差 / 取舍（接手前必读）

1. **依赖大版本比计划新**：sqlx **0.9.1**（不是 0.8）、argon2 **0.6.0**（不是 0.5）、axum **0.8.9**、instant-acme **0.8.6**、reqwest **0.13.5**、Vue Router **5**、Pinia **4**、Vite **8**、TS **6**。注意 sqlx 0.9 的 `query/query_as` 只接受 `impl SqlSafeStr`（`&'static str` 或 `sqlx::AssertSqlSafe(String)`，**不能用 `format!()` 出来的 `&String`**——SQL 都写成字面量或 `QueryBuilder`）；argon2 0.6 的用法：`Argon2::default().hash_password(pw)?.to_string()` / `PasswordHash::new(&hash)?` + `verify_password`。
2. **TLS 用 ring，不用 aws-lc-rs**：instant-acme/reqwest 的默认特性会引入 aws-lc-rs（需要 cmake，本机没有，Docker 里也会多一步）。改为 `instant-acme: default-features=false, features=["hyper-rustls","ring"]`、`reqwest: features=["rustls-no-provider","json"]`、显式 `rustls`（`ring,std,tls12`），并在进程启动时调用 `frpcert::init_crypto()` 安装 ring 为默认 provider。rustls 0.23.48 起把 ring provider 标了 deprecated（无后量子密钥交换），**这是有意保留的取舍**，代码里有注释；将来要后量子/FIPS：换 `rustls/aws-lc-rs`、`reqwest/rustls`、`instant-acme/aws-lc-rs` 并装 cmake。
3. **M4 在 M3 之前做**：PLAN §5.2 要求「先 spike 再后续里程碑」，但 spike 被用户输入阻塞；M4 不依赖 ACME 路径，先做。ACME 逻辑集中在 `src/acme/` 的 `CertProvider` 之后，失败/替换不影响已完成的 M1/M2/M4。
4. **启动不强制 `ALI_KEY`/`ALI_SECRET`**：缺失只在启动日志告警，便于无凭据跑 UI/测试；M3 的签发入口已做「缺凭证 → 明确报错」（手动续签 400；后台触发 / 调度器静默跳过，见第 15 条）。
5. **域名 JSON 里 `cert` 的推导**：从 `certs/<domain>/cert.pem` 解析得到 issuer/serial/san/not_before/not_after；没有文件时用 `domains.cert_not_after`。`GET /api/domains/{id}/cert` 在没有 `cert.pem` 且 `cert_not_after` 为空时返回 404。
6. **frpc 配置只包含「启用 + 证书文件存在」的域名**：缺证书的启用域名被跳过并在 `last_apply.message` 中列出（避免生成一份让 `frpc` 起不来的配置）。
7. **frpc 的 `last_apply` 只在内存**（`FrpcStatus.last_apply`），重启进程后清空；未持久化到 `settings`。
8. **前端构建产物不提交**（`web/dist` 在 `.gitignore`），但 `cargo build` 需要它；**先 build 前端**。
9. **`.gitignore` 已重写为干净版本**：只保留 FrpCert 相关条目（`.env*` 但保留 `.env.example`、`/target/`、`/web/dist/`、`node_modules/`、`/data/`、`/.spike/`、`.zcode/`、日志/编辑器/系统文件）；不再忽略 `.gitignore` 自身和 `.git/`；`Cargo.lock` 与 `web/package-lock.json` 均不忽略、应入库（PLAN §10 锁定依赖）。
10. **ZCode 脚手架已清理**（2026-12-26）：删除 `README_zcode.md`、`ZCODE_SETUP.md`、`ZCODE_TIPS.md`、`ZCODE_USAGE.md`、`config/`（`app.config.js`、`zcode.plugins.js`）、`src/index.js`、根 `package.json`、根 `.DS_Store` 和空 `docs/`（删除前已确认无代码引用）；`README.md` 改写为 FrpCert 说明，新增 `AGENTS.md`（留在仓库根目录）；`PLAN.md` 与本文档 `PROGRESS.md` 移入 `docs/`。仅保留 `.zcode/`（ZCode 工具的工作区配置：`project.config`、`README.md`、`.gitignore`），不要删。
11. **本机 Node 是手动安装的**（`~/.local/share/node/v26.15.1`）；Dockerfile 里用 `node:24-alpine` + `npm ci`（`web/package-lock.json` 里的 resolved 指向 npmmirror，构建时用 `ARG NPM_REGISTRY=https://registry.npmmirror.com`；Rust 用 `.cargo/config.toml` 的 rsproxy）。
12. **Dockerfile 运行阶段以 root 运行**（PLAN §9 允许 v1 如此，便于直接挂 `./data`）；需非 root 时 `--user 1000:1000` 并 chown `data/`。
13. **测试相关的环境事实**：`tests/frpc.rs` 和 `tests/api.rs` 的 frpc 测试用 unix shell 假脚本（`#![cfg(unix)]`）；浏览器 e2e 在本机 ZCode in-app browser 里 **Playwright 的 `.click()` / 角色定位 click 会 3s 超时**（`fill`、`press("Enter")` 正常），验证 UI 交互要用 `tab.cua.click({x,y})` 坐标点击（先 `evaluate` 取 `getBoundingClientRect` 中心；元素在视口外先 `scrollIntoView`）。这是环境限制，不是页面 bug。
14. **M3 也做在 spike 之前**（同第 3 条理由）：签发链路已接入应用（`AppState::new` 在 `ALI_KEY`/`ALI_SECRET` 存在时构造 `InstantAcmeProvider`），用 Mock `CertProvider` 做了 7 个集成测试；但**真实 Let's Encrypt 签发（staging/production）一次都没跑过**——spike 通过前不要认为签发可用。若 spike 暴露 `acme/alidns.rs` / `instant.rs` 的问题，修复范围限于这两个文件，上层（`certs.rs` / API / 前端）不受影响。
15. **无 provider（未配置 AK/SK）时的行为**：创建 / 编辑 / 调度器都不触发签发、不写 `last_error`（域名保持 `missing`）；手动续签返回 400 并提示缺少 `ALI_KEY`。这样无凭证环境（含既有测试）不会产生错误噪音。
16. **`last_renew_at` 只在通过应用签发成功后写入**；手工放入 `certs/<domain>/cert.pem` 的证书只影响状态 / 到期时间 / SAN 的推导（demo 数据里就是这样，页面显示「上次续签 —」）。
17. **`issuing` 覆盖其他状态**：签发期间 `cert.status` 固定为 `issuing`（即使有旧证书且仍有效），其余字段仍展示旧证书的到期时间 / 剩余天数；`finish` 先落库再取消 `issuing` 标记，保证「不再是 issuing」时数据库字段已经写好。
18. **`last_apply` 存在 settings 内部键而不是新表**：沿用 key/value 的 `settings` 表（`frpc.last_apply`），避免加迁移；`Settings::load` 忽略未知键，`Settings::save` 不会覆盖它，`GET /api/settings` 也只返回固定视图。持久化失败只 warn，不影响 apply 结果。
19. **事件分页用 `before_id` 游标**（不是 offset）：按 `id DESC` 稳定翻页，新事件插入不会导致重复/漏条；`limit` 仍限制 500。前端默认每页 200，静默轮询保持当前已加载条数（上限 500）。
20. **脱敏在输出边界做**：`Config` / `Settings` 的 `Debug` 手写脱敏；frpc 输出与错误消息里当前 frps token 替换为 `<redacted>`（包括 `frpc verify` 回显的配置行）。`AliyunDns` 的 `Debug` 原本就脱敏（有单测）。
21. **文件权限**：`DATA_DIR` 在 `db::open` 时 chmod 0700（既存目录也会被收紧）；`frpc.toml` / `.bak` / `.tmp` 0600（`frpc.toml.bak` 在每次 apply 时重新 chmod）。证书目录 0700、私钥/ACME 账户 0600 原样保留。
22. **移除 `FRPC_BIN`（第七批）**：不再支持「跟随环境变量」版本；`Config.frpc_version`（`FRPC_VERSION`，经 `normalize_version` 校验）只作为 `frpc.version` 未设置/非法时的回落值。`VersionsView` 删除 `env_bin`、`VersionEntry` 删除 `kind`；`ensure_selected_installed` 遇到非法版本号直接报错不回落。同步删除 `.env.example` / `Dockerfile` 中 `FRPC_BIN`，`README.md` 示例改为托管目录。
23. **容器镜像预装 frpc 的落位（未实测）**：镜像构建仍下载并校验 `FRPC_VERSION` 对应 frpc，但运行时只认托管目录 → 新增 `docker-entrypoint.sh`：首次启动若 `/opt/frpc/frpc` 存在且 `${DATA_DIR}/frpc/versions/${FRPC_VERSION}/frpc` 不存在则 `install -m 0755` 放入，然后 `exec /usr/local/bin/frpcert "$@"`。本机没有 Docker，需在 Linux 服务器上验证（§10.5）。
24. **反向解析采用白名单 + 不写回代理（第七批；第八批修订）**：`frpc_config.rs` 只认 `serverAddr/serverPort/loginFailExit/user/auth/transport/log/proxies` 及其子键，其他键一律 400（「暂不支持的配置项」），避免把未支持的 frpc 字段静默丢弃或写坏；`[[proxies]]` 只解析摘要与域名管理生成的代理比较并 warning，不写回 `domains` 表（代理由域名管理/证书路径生成，回写有误改后端地址/证书路径的风险）；`auth.token` 占位（`<redacted>`/空/缺失）保留已有 token，新明文才更新；`ParsedFrpcConfig` 不派生 `Debug` 防误日志泄露 token；响应 `changed` 只有 settings 键名。**第八批修订**：非受管 `[[proxies]]` 改为同步到独立的 `custom_proxies` 表（不回写 `domains`），受管 `web-<数字>` 仍只提示不写回，见第 27–29 条。
25. **`frpc.toml` 只渲染非默认值**：`user` 非空才输出；`transport.protocol` 非 `tcp`、`poolCount > 0`、`tcpMux == false`、`heartbeatInterval != 30`、`heartbeatTimeout != 90`、`tls.enable == false`、`log.level != info` 才输出对应行（与官方默认值一致）；反向解析缺省同样取这些默认值，因此渲染→解析是无损回环（单测覆盖）。
26. **设置保存事件不记值**：`PUT /api/settings` 与 `PUT /api/frpc/config` 的事件只记变更的 settings 键名（如 `frpc.transport.protocol`、`frps.auth_token`）与自定义代理计数（`+a ~u -r`），不记任何字段值 / token / 代理内容。
27. **自定义代理保存原文而非结构重排（第八批）**：`custom_proxies.content` 保存完整 `[[proxies]]` 块原文（含紧邻 `#` 注释），渲染时原样追加；只有文本与解析表不等价时才用 `serialize_proxy_block` 重新序列化，避免每次渲染改写用户格式或丢注释。`web-<数字>` 名称保留给受管代理。
28. **自定义代理冲突双向校验（第八批）**：启用中的自定义代理之间名称 / `customDomains` / `subdomain` / `(协议, remotePort)`（tcp/udp/tcpmux；tcp 与 udp 同端口不冲突）不可重复；与「域名管理」录入的域名（主域 + extra）双向检查（自定义代理侧 400，域名侧 409）。停用的自定义代理不参与冲突检查。
29. **反向同步语义（第八批修订第 24 条）**：`PUT /api/frpc/config` 中非受管 `[[proxies]]` 按名称匹配同步为自定义代理（新名称 → 新增启用；已存在且表不同 → 更新且保持原启用状态；启用中但未出现在文本里 → 删除；停用的保留不动，若出现在文本里只更新内容并给 `disabled_present` warning、不自动启用）；受管 `web-<数字>` 仍只提示不写回，且从「摘要签名」改为**整表比对**（含插件 `crtPath`/`keyPath`/`requestHeaders` 等全部字段，数量变化也提示）。
30. **日志文件配置只输出非默认值（第八批）**：`log.to` 非空、`log.maxDays != 3`、`log.disablePrintColor == true` 才写入 `frpc.toml`（与第七批 transport/log.level 一致）；反向解析缺省取同样的默认值，渲染→解析无损回环（单测 `parses_log_file_fields_and_round_trips`）。
31. **`LOG_KEYS` 白名单扩展（第八批）**：反向解析 `log` 子表接受 `level/to/maxDays/disablePrintColor`，其它子键仍 400；`log.to` 为空串或 ≤512 字符且无控制字符；`log.maxDays` 1..=365。
32. **下载源优先级改为「设置优先、环境变量/内置兜底」（第九批）**：`FRP_DOWNLOAD_BASE` / `FRP_RELEASES_API` 不再直接决定下载源，而是 `Settings::load` 未配置 `frpc.download_bases` / `frpc.releases_apis` 时的默认值（`DownloadView.default_base` / `default_releases_api` 公开展示，空数组 PUT 可恢复）；解决了「只改启动环境变量、界面看不见也改不了」的问题。`reqwest` 启用 `system-proxy` 是行为变化：出站请求会走 `HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY`（Node/npm 也会读同一组变量），部署环境有代理时无需额外配置；无代理环境无影响。

---

## 10. 剩余工作（按顺序）

### 10.1【阻塞中】跑通 staging spike（用户提供域名 + `.env` 后）
- 步骤见 §8.4；把 `--check-only` 与签发两次运行的输出、以及 `openssl x509` 结果记录下来（**不要记录 AK/SK 和私钥内容**）。
- M3 的签发链路已就绪（§3 M3）：spike 通过后把 `ALI_KEY` / `ALI_SECRET` 写进 `.env`（`ACME_STAGING=true`）重启服务，创建域名或点「续签」即可用真实 provider 走一遍 staging 签发（复验步骤见 §10.2）。
- 通过标准：staging 证书写入 `.spike/certs/<domain>/{fullchain,cert,chain,privkey}.pem`，`privkey.pem` 权限 0600，SAN 包含主域名及全部 `--extra`，TXT 记录已被清理（`frpcert-spike --check-only` 再查应为 0 条）。
- 如果失败：定位在 `alidns.rs`（签名/参数/权限/域名校验）还是 `instant.rs`（订单/挑战/CSR/轮询）还是 `dns01.rs`（传播确认）；对应 PLAN §13 的风险对策（staging 调试、失败保留旧证书、手动重试）。

### 10.2 M3：证书签发 / 续签接入（**已完成：代码 + Mock 测试**；真实签发待 spike 复验）
- 已交付：`src/certs.rs`（`CertManager`：每域名互斥、`issuing`、`trigger` / `issue_domain` / `scheduler_pass` / `spawn_scheduler`）、`POST /api/domains/{id}/renew`（202 / 400 / 409 / 404）、创建与编辑自动触发、删除前等锁、`domains::record_issued` / `record_error` / `apply_issuing`、前端「续签」确认框 + 「详情」证书弹窗 + staging 提示；测试见 §11（`src/certs.rs` 3 个单测 + `tests/certs.rs` 7 个集成测试）。细节见 §3 M3。
- 真实 provider 复验（spike 通过后）：`.env` 配好 `ALI_KEY` / `ALI_SECRET` + `ACME_STAGING=true` → 启动 → 添加测试域名（或对 demo 域名点「续签」）→ 观察事件「手动触发续签 / 证书签发成功 / frpc 配置已应用」→ 页面由「签发中」变「有效」、`<DATA_DIR>/certs/<domain>/` 出现新证书 → `openssl x509` 核对（staging 颁发者带 `(STAGING)`）。失败时看 `last_error`、事件和服务日志（tracing 有 `acme::instant` / `certs` 上下文）。
- 兜底：需要手动重应用 frpc 时用 `POST /api/frpc/apply` 或设置页「应用并重启 frpc」。

### 10.3 M5：真实签发与端到端 HTTPS 联调
- 需要用户给：`frps` 地址/端口/token、各域名的宿主机后端 `localAddr`；以及**正式** Let's Encrypt 签发（`ACME_STAGING=false` 或设置页关闭 staging）。
- 检查项：`/data/certs/<domain>/` 证书链正确（`openssl verify`）、浏览器经 frps 访问 `https://<domain>` 证书链与域名正确、证书到期前触发续签（调大 `RENEW_DAYS` 或手动 renew）后 frpc 重启并加载新证书、frpc 日志无报错；迁移现有 `public/frpc` 的域名与设置（在页面重新录入，FrpCert 接管 `frpc.toml`，先备份旧的）。
- 注意 frpc 0.68.0 的 `https` proxy + `https2http` 插件要求 `customDomains`、`crtPath`、`keyPath` 字段名与 PLAN §7.3 模板一致（已在 golden test 覆盖）；**泛域名放在 `customDomains` 里已被真实 frpc 0.68.0 的 `frpc verify` 接受**（2026-12-26 本地校验，见 §3 M6），真实 frps 下是否正常转发仍需在 M5 实测确认。

### 10.4 M6：收尾（**已完成**，2026-12-26 第三批）
- 已交付：
  - `README.md` 补齐「从现有 frpc 部署迁移」完整步骤与回滚、「备份与恢复」（`data/` 内容、停服打包/恢复、`.env` 单独备份、SQLite 热备份提示）、「故障排查」；`.env.example` 修正 `frpcert hash-password` 说明。
  - 安全清单逐条自查并记录在 §14（密码哈希、Cookie 属性、CSRF、限速、私钥 0600、密钥不入日志/仓库、API 不返回 token/私钥、frpc verify + 回滚、事件日志不记密钥）；新增加固：`Config`/`Settings` `Debug` 脱敏、frpc 输出与 verify 报错 token 脱敏、`DATA_DIR` 0700、`frpc.toml`/`.bak` 0600。
  - `last_apply` 持久化（settings 内部键 `frpc.last_apply`，重启后恢复）；`events` 增加 `before_id` 游标分页（后端 + 前端「加载更早」）。
  - 仓库就是工作目录（没有 `.git`）；`.gitignore` 已覆盖 `.env*`（保留 `.env.example`）、`/data/`、`/.spike/`、`/target/`、`web/dist/`、`node_modules/`；当前目录下不存在 `.env` / `data/` / `.spike/`。
- 按「视情况」项全部完成，无需后续补做。

### 10.5 容器验收（需在装有 Docker 的 Linux 服务器上补）
```bash
# 服务器上是 Linux（部署目标），不是本机 macOS
cp .env.example .env && chmod 600 .env   # 填好 ADMIN_PASSWORD_HASH / SESSION_SECRET / ALI_KEY / ALI_SECRET 等
docker compose build          # 验证 Dockerfile：web 阶段 npm ci + build；backend 阶段 cargo build --release --locked；下载 frpc 0.68.0 并校验版本
docker compose up -d
curl -sS http://127.0.0.1:8090/api/healthz       # 200
docker inspect --format '{{.State.Health.Status}}' frpcert   # healthy
ls -l ./data/frpc/versions/0.68.0/frpc          # docker-entrypoint.sh 应把镜像内置 frpc 预置进托管目录（0755）
# 浏览器登录 → /frpc 状态为运行中/已安装（未联网下载）→ 重启容器（docker compose restart）→ 数据仍在（./data/app.db 等）
```
- 预期风险点：`rust:1-bookworm` 里编译 `ring`（需要 gcc，镜像自带）；`cargo build --release --locked` 会走 rsproxy；`docker compose build` 的 `TARGETARCH` 用于下载对应架构 frpc（amd64/arm64）；`./data` 由容器 root 写入；**第七批新增 `docker-entrypoint.sh`（首次启动把 `/opt/frpc/frpc` 放到 `${DATA_DIR}/frpc/versions/${FRPC_VERSION}/frpc`）本机无 Docker 未实测**——若入口脚本异常，检查脚本是否可执行、`install` 命令是否存在、`DATA_DIR` 是否可写，并确认 `/frpc` 显示 `installed=true`。

---

## 11. 测试清单（156 个，按文件）

- `src/` 内单元测试（102）：`acme::alidns`（percent_encode / canonical_query / **rpc 签名固定向量** / challenge_fqdn / zone_candidates / split_rr / not_exist / api 错误解析 / Debug 不泄密）、`acme::instant`（staging/prod URL、CSR 生成）、`acme::certfile`（pem 拆分、四文件写入与 0600/0700、旧文件保护、叶子解析 SAN/有效期、days_left、**自定义上传校验 `prepare_uploaded_cert`（合法链与泛域名、PKCS#8 不匹配、过期与未覆盖、畸形输入）与 DER 公私钥匹配（PKCS#1 模数 / SEC1 公钥点 / 缺公钥字段报错）**）、`acme`（normalize_names/domain 校验表）、`config`（默认值/覆盖/必填/校验/时长解析/空值回落/**Debug 脱敏**）、`auth`（argon2 往返、会话签名/篡改/过期/换密钥/格式错误、CSRF 随机性、Cookie 属性、Cookie 解析、常量时间比较、限速器锁定与恢复）、`api::tests`（cookie 提取、错误形状/Retry-After）、`settings`（地址/邮箱/端口/天数校验 + **`validate_log_to` / `validate_log_max_days`**、`frpc_version_selection_accepts_only_semver`、`frpc_user_and_transport_values_are_validated`、**`version_sources_are_validated_deduped_and_ordered`（下载源/版本列表源校验、保序去重、上限 8、错误前缀）**、**Debug 脱敏**）、`domains`（local_addr 正反例、extra 去重、host rewrite、hostname 规则、**证书状态状态机**、证书文件优先于 DB 列）、`db`（打开库 + **数据目录 0700**）、`frpc`（**render golden**、转义、空列表、skipped、ApplyResult 序列化、**redact_secret 脱敏**、**render_config_includes_extended_client_options（含 log.to/maxDays/disablePrintColor）**、**render_config_appends_enabled_custom_proxies**）、`frpc_config`（**9 个**：渲染→解析回环、完整配置与 `<redacted>` 保留、缺省默认值与缺 token warning、占位 token 不改、明文 token 仅更新一次、**受管代理整表比对（顺序无关 / localAddr / crtPath / 数量变化）**、**日志文件字段回环 `parses_log_file_fields_and_round_trips`**、**自定义代理不触发受管 warning**、22 组非法配置 + 超长拒绝）、`custom_proxies`（**8 个**：tcp 解析保留注释、https 插件嵌套 `requestHeaders.set`、tcpmux 与无头字段体、序列化回退、18 组非法输入中文报错、冲突检查（名称/域名/端口/受管域名、tcp 与 udp 同端口不冲突）、整份配置提取受管与自定义、`plan_sync` 增删改并保留停用）、`certs`（`needs_issue`：缺证书文件 / SAN 不覆盖 / 即将过期 / 已过期 / 上次失败重试 / 有效匹配不触发 / **自定义上传域名不触发**）、`frpc_versions`（normalize_version / asset_name / checksum_for / sha256_hex / extract_frpc_from_tar_gz / **parse_github_releases** / installed_versions / platform_triplet / describe_error / **resolve_source 与 source_display / releases_apis_from_sources**）。
- `tests/api.rs`（21）：healthz 免登录；登录失败记事件；畸形 JSON 400；me/logout/CSRF 流程（403、正确 CSRF 200 + 清 Cookie、伪造 Cookie 401）；登录限速 429；overview 统计；内嵌前端 + SPA 回退 + `/api/nope` 404；重启数据持久化（关库重开 + 迁移幂等）；settings 掩码/留空不改/校验（含 frpc 高级字段与非法值）/事件无 token；domains CRUD/校验/冲突/删除证书行为/事件过滤；**events `before_id` 游标分页（预置托管 frpc 占位使后台 apply 不写额外事件；与一次性取全部一致、每页递减、与 domain/level 过滤组合）**；cert 接口从证书文件解析；frpc 状态/apply/restart 接口（假 frpc）；**frpc 版本列表/切换校验（非法 400、未安装可先选中 200 并进入 pending）/使用中删除 400/切回后删除成功与目录移除/事件**；**`frpc_config_parses_back_into_settings`（PUT /api/frpc/config 的 401/403/解析保存/占位不改 token/明文 token 更新/无变更/apply 触发/非法内容 400/畸形体 400/事件不含 token/受管 warning/自定义代理同步与反向删除/来源代理事件文案）**；**`settings_log_file_options_round_trip`（日志三项默认值、PUT 回显、预览字段、非法值 400、清空 to）**；**`custom_proxies_crud_conflicts_and_config_sync`（401/403、新增/摘要、重名 409、保留名/受管域名/端口冲突/全局键 400、域名再冲突 409、预览三类代理、停用后消失、编辑改名、停用代理保留、反解析同步 +1 ~1 -1、反解析冲突 400 且库不变、删除 404/200、事件文案）**；**`uploaded_cert_domains_create_replace_and_switch_source`（401/403、非法上传 400 且不留记录、带证书新增 201 与四文件落盘 + 私钥 0600 + 响应无私钥、续签 400、编辑带证书 400、acme 不能直接改 upload、改附加域名提示重新上传、`PUT /{id}/cert` 替换成功、不匹配私钥 400 不破坏旧证书、acme 域名上传后切回 acme、事件无私钥）**；**`settings_env_view_is_read_only_and_never_leaks_secrets`（`env` 段默认值、`check_interval_secs`、响应不含 SESSION_SECRET / 管理员密码 / AK / SK 明文、密钥只给 `*_set` 布尔；配置 AK/SK 后 `cert_provider_ready=true` 且仍不回显密钥）**；**`base_path_serves_panel_under_prefix`（`BASE_PATH=/frpcert`：根路径只剩 `/api/healthz`、根路径页面与其它接口 404、前缀下 API 正常、登录 Cookie 为 `Path=/frpcert`、index.html 注入 `<base href="/frpcert/">` 且资源为相对路径、SPA 回退带注入、前缀下未知 API 仍是 404 JSON、`env.base_path` 回显）**；**`root_deployment_keeps_base_href_root`（默认部署不改写 `<base>`、不注入前缀）**。
- `tests/certs.rs`（7，Mock `CertProvider`）：签发成功写证书 / 更新 DB / 事件 / 请求参数 / `/cert` 无私钥；失败保留旧证书字节并写 `last_error` + error 事件、重试恢复；`renew` 的 CSRF 403 / 404 / 无 provider 400 / 无 provider 不自动触发；签发中再 renew 409 + 同域名串行；调度器只触发该触发的域名且第二轮不重复；签发成功后自动 apply frpc（假 frpc）。
- `tests/frpc.rs`（11，unix）：apply 写配置启动并生成 `.bak`（**`frpc.toml` 与 `.bak` 权限 0600**）；**`last_apply` 持久化（manager 重启后恢复）**；verify 失败不动旧配置/进程/清 tmp（**报错回显的 token 被脱敏**）；启动崩溃回滚旧配置并重启用旧 pid→新 pid（stderr 进消息 + error 事件、**stderr 里 token 被脱敏**）；无旧配置时移除新文件；SIGKILL 后自动重启（退避）；缺 binary 报告不崩（提示尚未安装，apply 报自动安装失败）；未配置 frps；缺证书 skipping；**托管版本切换后使用该二进制、重启后恢复选择、选中未安装版本明确报错不回退**；**`config_view` 预览 → apply 文件+备份 → token 始终脱敏（含新旧 token）**。
- `tests/frpc_versions.rs`（15，unix）：本地 axum release 镜像 → 校验和通过后安装（0755、重复安装无 `.tmp-*` 残留）；校验和不符拒绝；`frpc -v` 报错版本不符拒绝；坏版本号/不可达镜像在联网前明确报错；完整 API 流程（下载→列表→切换→状态同步→使用中删除 400→切回默认版本删除→事件日志）；**版本列表（200 解析 / 403 回退 / 连不上回退）**；**API：未登录 401、`/frpc/versions/available` 实时列表、`/frpc/config` 预览**；**自动安装：apply 自动安装选中缺失版本、restart 自动安装选中缺失版本、API 选中未安装版本后后台 apply 自动安装**；**`available_versions_tries_multiple_sources_in_order`（首源 503 → 次源成功且 `source` 为实际源；全失败回退并汇总原因；空列表「未配置版本列表源」）**；**`download_from_sources_falls_back_to_next_source`（不可达 + 校验和不符 → 第三源成功；全失败逐源原因、无残留；空源「下载源地址为空」）**；**`api_uses_configured_download_sources_and_resets_to_default`（默认视图、非法源 400 不落库、多源保存与顺序、仅改下载源不触发 apply、`/available` 用第二源、`/versions` 含 `download_base(s)`、`/versions/download` 回退成功、空数组恢复默认、事件含键名不含 URL）**；**`download_uses_resolved_base_from_releases_source_behind_mirror`（「镜像前缀 + `https://github.com/fatedier/frp/releases`」解析成 `{前缀}https://github.com/.../releases/download` 再下载成功）**；**`settings_accept_releases_source_and_derive_versions_api`（默认源展示 `.../releases`；`.../releases/download` 等价默认；镜像前缀 releases 源算 customized；`/frpc/versions` 展示原样源；`effective_releases_apis` 从源推导/自建前缀回落/显式 `releases_apis` 优先；空数组恢复为 `.../releases`）**。

---

## 12. 已修问题 / 踩坑记录（避免重踩）

1. **事件列表时间被压成 1 字宽竖排**：`n-list-item` 的 `#suffix` 插槽被主内容压扁 → 改为整行 flex（`.event-row`，时间 `white-space: nowrap; flex-shrink: 0`）。
2. **登录页回车提交两次**：`@keyup.enter="submit"` 与表单原生 submit 各触发一次（两条「登录成功」事件）→ 去掉 keyup 处理，只靠 `<form @submit.prevent>` + `submit` 按钮；`submit()` 加 `if (loading.value) return`。
3. **长页面把侧边栏一起滚走**：内层 `n-layout` 没有高度约束，滚动的是 `window` → 内层 `n-layout` 加 `height:100%; display:flex; flex-direction:column;`，`n-layout-content` 用 `:native-scrollbar="false"` + `flex:1; min-height:0`。
4. **FrpcManager 启动竞态**：`installed/version` 原本在 actor 里异步探测，`start()` 返回后立刻查状态可能读到 `installed=false` → 改成在 `start_with_observe` 里同步探测 `-v`。
5. **`constant_time_eq` 写错**：最初用 `Hmac::verify_slice(b)`（比较的是 HMAC 标签和 `b`）→ 改为两侧各做一次带固定密钥的 HMAC 再比摘要。
6. **sqlx 0.9 拒绝动态 SQL**（编译期 `SqlSafeStr`）→ SQL 全部写成字符串字面量或用 `QueryBuilder`（`events::list`）。
7. **axum 0.8 的 `Result<Json<T>, JsonRejection>` 必须放在处理器参数最后**（它消费请求体，其余参数要 `FromRequestParts`）。
8. **`enum Command` 与 `tokio::process::Command` 重名** → actor 命令枚举改名 `ActorCmd`。
9. **IAB 浏览器里 `.click()` 超时** → 见 §9 第 13 条，用 `cua.click({x,y})`；`fill`、`press` 正常。
10. **`n-input-number` 绑定 `number` 会与 `null` 类型冲突** → state 用 `number | null`，保存前校验非空；`n-input-number` 的按钮开关是 `:show-button`（不是 show-number）。
11. **`IpAddr::from([..])` 不能用于 `const`** → 用 `IpAddr::V4(Ipv4Addr::new(..))`；hickory 0.26 的 `Record::data` 是字段不是方法；x509-parser 0.18 的 `subject_alternative_name()` 返回 `BasicExtension<&SubjectAlternativeName>`（有 `.value.general_names`）。
12. **rcgen 的 `CertificateParams::new` 不校验域名合法性**（`"not a domain"` 也能生成 CSR）→ 域名合法性统一由 `normalize_names`（`src/acme/mod.rs`）把关，`make_csr` 只接收已规范化的名字。
13. **brew 装 Node 卡在 ghcr.io** → 用 nodejs.org 的 `SHASUMS256.txt` 校验 + npmmirror 下载 tarball 手动安装（§7）。
14. **`npm run build` 脚本是 `vue-tsc --noEmit && vite build`**，改 Vue/TS 后必须过了类型检查才会产出 `web/dist`。
15. **`finish` 必须先落库再取消 `issuing` 标记**：最初顺序是 `do_issue → unmark → finish(写 DB)`，provider 写完证书文件后、DB 还没写 `last_renew_at` 的窗口里，列表已经是 `valid` 但 `last_renew_at=null`（`tests/certs.rs` 里偶发失败）→ 改成 `do_issue → finish → unmark`。
16. **无 provider 不要触发**：`CertManager::trigger` 在 `provider.is_none()` 时直接返回 `false`，调度器整轮跳过；否则无 `ALI_KEY` 的环境里每个域名都会被写上「未配置 ALI_KEY…」的 `last_error`，既有测试（如 cert 接口 404）也会受影响。
17. **IAB 里 `n-modal` 动画期间点不中**：`waitFor(visible)` 后立刻取 `getBoundingClientRect()` 再 `cua.click` 会点偏（toast 不出现、弹窗不关）→ 等 ~400–500ms 再量坐标；弹窗关闭也有动画，刚点完「取消」可能还能查到 `.n-modal` 节点。
18. **M3 的定时刷新**：前端在创建/续签成功后会在 1s/3s/7s 各刷一次列表（`scheduleFastRefresh`），加上 15s 轮询；测试里等签发结果用轮询（`wait_domain_status`，40ms 一次，上限 5s），不要用固定 sleep。
19. **新 reqwest 客户端早于 `init_crypto()`**：`frpc_versions::http_client()` 新建 `reqwest::Client` 时 panic「No rustls crypto provider is configured」→ 在 builder 前显式 `crate::init_crypto()`（二进制启动路径已装过，但测试进程里只有部分用例调用过）。
20. **GitHub 直连超时 / 限速**：`download_and_install` 默认源在开发机不可直连 → 用 `FRP_DOWNLOAD_BASE` 指向本地镜像（`python3 -m http.server`）测试真实 tar.gz/校验和流程；`frp_sha256_checksums.txt` 可由 `https://gh-proxy.com/https://github.com/fatedier/frp/releases/download/v0.68.0/frp_sha256_checksums.txt` 取到并与本地 tar.gz 的 SHA-256 核对一致。
21. **无头 Chrome 在本机沙箱需要 `--no-sandbox --disable-gpu --disable-gpu-sandbox --disable-software-rasterizer`**；且纯 JS `el.click()` 对 Naive UI 下拉选项/popconfirm/幽灵按钮不生效，必须用 CDP `Input.dispatchMouseEvent` 真实鼠标事件（先取元素中心坐标）。
22. **切版本后状态行刷新有约 1s 延迟**：`useVersion` 后前端在 800ms/2200ms 再 `loadFrpc()`，后端 Actor 需重启子进程；不是 bug，测试采样要等 ≥1.2s（或轮询）。
23. **全屏布局高度**：`#app` 下用 `height:100%` 在部分场景会塌陷（新增长卡片后尤其明显）→ `MainLayout` 的 `.layout` 用 `height:100vh; height:100dvh`，`Login` 的 `.login-page` 用 `min-height:100dvh`。
24. **`n-layout` 内部包了 `.n-layout-scroll-container`**：把 `.main` 设成 flex 列还不够，scroll-container 是普通块级元素，其子项 `.content` 的 `flex:1` 不生效、内容区背景撑不满视口（短页面底部漏白）→ 需要 `:deep(.n-layout-scroll-container){height:100%;display:flex;flex-direction:column}`，同时 `.content :deep(.n-scrollbar/.n-scrollbar-container){height:100%}`；无头 Chrome 里滚动截屏也要滚 `.content .n-scrollbar-container` 而不是 `.n-layout-content`。
25. **Naive UI 弹窗/下拉的点击与可见性**：`n-popover` 关闭后内容节点仍留在 DOM（不可见时 `innerText` 为空、`offsetParent` 为 null），测试里判断下拉是否展开要检查 `offsetParent` 而不是 `querySelector`；在 popover 内触发 `n-dialog` 后 popover 会被点外关闭，需重新点触发器；弹窗确认按钮用真实鼠标事件点 `.n-dialog__action button`。
26. **自动安装相关测试不要连真实 GitHub**：`PUT /api/settings` 选未安装版本会触发后台 apply 自动下载 → `tests/api.rs` 的 `test_app_with` 默认把 `FRP_DOWNLOAD_BASE` 指向 `http://127.0.0.1:1`；`tests/frpc.rs` 里测试缺失版本报错时也把 `frp_download_base` 指向不可达地址；成功路径用本地 axum release 镜像。
27. **事件分页测试的异步事件干扰**：新增/修改域名会 `trigger_apply`，无 frpc 时后台 apply 会异步写「应用 frpc 配置失败」事件，导致 `events_pagination_uses_before_id_cursor` 里基准条数漂移（曾出现 `left: 9 / 11, right: 6`）→ 该测试在 `test_app` 前预置托管目录 `frpc/versions/0.68.0/frpc` 占位文件：apply 会停在「未配置 frps」分支（只写 `last_apply`、不写事件），基准稳定为登录 1 + 新增 5 = 6 条。其它测试若断言事件列表，记得过滤或等待后台 apply。
28. **`ParsedFrpcConfig` 不派生 `Debug`**：结构里有 `TokenField::Value(明文 token)`，派生 `Debug` 会在 `unwrap_err`/日志里带出明文；单测里用 `match` 取错误（`unwrap_err()` 需要 Ok 类型实现 Debug，编译失败后改为 `match`）；响应/事件只出现 settings 键名。
29. **浏览器测试点「重新加载」要限定在弹窗内**：`Frpc.vue` 卡片页脚和弹窗工具栏各有一个「重新加载」按钮，按 `document.querySelectorAll('button')` 找会点到页脚按钮（被模态遮罩挡住 → 点到 overlay 关闭弹窗）；应限定 `.n-modal button` 再按文本找，并用 CDP 真实鼠标事件点击（Naive UI 组件对合成 `el.click()` 不一定响应）。
30. **toast 默认约 3 秒消失**：验证「解析并应用」类异步操作要在 ~1s 内读取 `.n-message`，之后用接口/状态断言最终结果（本次 3.5s 后读 toast 为空但磁盘配置与 `last_apply` 已成功，属脚本采样问题不是功能问题）。
31. **Naive UI 的 `n-popover` / `n-modal` 都是渲染到 body 的浮层**：检查是否展开/可见用 `getBoundingClientRect().width/height > 0`，不要用 `offsetParent`（fixed 定位时可能为 null）；关闭动画期间节点可能仍在 DOM 中。
32. **自定义代理块里的全局键与默认 `localIP`**：`serverAddr` 等全局键会被 `parse_proxy_block` 拒绝（「自定义代理只能包含一个 [[proxies]] 块，不能包含全局配置项「…」」）；只写 `localPort` 不写 `localIP` 时本地地址默认 `127.0.0.1` 仍算有后端地址，「缺少后端地址」的用例不能只写 `localPort`。
33. **受管代理变成整表比对后，测试夹具要写全**：`frpc_config` 测试里受管 `[[proxies]]` 必须带 `type` 与插件 `crtPath`/`keyPath`，否则解析报「缺少代理类型 type」或值校验失败；`Table` 比较与字段顺序无关，但字段本身要齐全。
34. **反向同步事件文案**：`同步自定义代理 +a ~u -r`（新增/更新/删除）；`changed` 非空时是「从 frpc.toml 解析并更新设置…：键；同步自定义代理 +…」；`apply=false` 时在动词后加「（未应用，等待「保存并应用」）」；`changed` 为空只同步代理时是「从 frpc.toml 同步自定义代理…：+a ~u -r」。
35. **浏览器测试删除自定义代理的确认框**：点「删除」后 `n-dialog` 会出现，但确认后弹窗关闭有动画、`.proxy-row` 也要等接口返回后才消失；探针脚本要先点确认按钮、等弹窗消失再轮询行数，不要在点击后立刻断言。
36. **clippy 在第八批的 3 条告警**：`else if let Some(_) = table.get("plugin")` → `else if table.get("plugin").is_some()`；`"tcp" | "udp" => { if remote_port.is_none() {…} }` → 守卫分支 `"tcp" | "udp" if remote_port.is_none() => {…}`；`out.push_str("\n")` → `out.push('\n')`。
37. **下载看起来「从本地下载」的根因是启动环境变量**：实例带了 `FRP_DOWNLOAD_BASE=http://127.0.0.1:8077`，页面此前不可见。排查此类问题先看进程启动参数/环境与 `settings` 里的 `frpc.download_bases`；`GET /api/settings` 的 `frpc.download` 会同时给 `bases` 与 `default_base`（环境变量/内置默认），`customized` 表示是否偏离默认。
38. **`reqwest` 默认不读 `HTTP_PROXY`/`HTTPS_PROXY`**：本机环境有 `HTTP_PROXY=http://127.0.0.1:65288`，curl 能访问 GitHub 而 reqwest 直连超时/失败 → 在 `Cargo.toml` 给 reqwest 加 `system-proxy` feature（等价于 builder 的代理探测）后才会遵循代理与 `NO_PROXY`。另外代理本身不稳定时会返回 `tunnel error: unsuccessful`（CONNECT 502/超时），报错信息要拼出错误链（`describe_error`）才能看出是代理隧道失败而不是代码问题。
39. **Naive UI 弹窗保存后 popover 也会关闭**：`FrpcVersionSelect` 的弹窗是从版本下拉（`n-popover`）里打开的，保存后 popover 与 modal 同时关闭，页脚摘要节点不在 DOM/不可见；E2E 断言前要先重新点开 `.version-trigger`。弹窗保存后后端会去掉源地址末尾的 `/`，测「保存后回显」要按规范化后的值断言（或重新打开弹窗读取）。
40. **E2E 下拉操作可能误触「安装并使用」**：版本下拉里对未安装版本有「安装并使用」入口，浏览器自动化在列表里点偏会把 `frpc.version` 选成未安装版本（如 `0.72.1`），随后后台 apply 自动下载失败并写入 `last_apply.ok=false` 与错误事件；测试结束要核对 `/api/frpc/status` 的 `selected_version`/`installed`，并用 `PUT /api/settings` 切回已安装版本。
41. **`GET /api/frpc/versions/available` 失败语义变了**：从「单个 `FRP_RELEASES_API` 失败」改为「多源全部失败」；测试断言的消息前缀改为「无法从版本列表源获取版本列表」，并包含各源地址与原因；空列表是「未配置版本列表源」而不是去访问默认源。
42. **空数组与省略字段在 `PUT /api/settings` 中语义不同**：`frpc.download.bases: None`（未出现）= 不改；`Some(vec![])` = 恢复默认（`config.frp_download_base`）；`Some([...])` = 校验、保序去重后保存（全非法/超限 400 且不落库）。只改下载源时不 `trigger_apply()`，也不应出现在「已应用」事件里。
43. **下载源弹窗布局返工（第九批后续）**：用户反馈「布局太乱、版本源和下载源要分开配吗」→ 弹窗标题改「下载源」，主区只留下载源列表，行内按钮由文字「上移/下移/删除」改为紧凑的 `↑`/`↓`/`×`（`title`/`aria-label` 保留语义，E2E 用 `aria-label` 定位），版本列表源收进默认折叠的 `.adv-toggle` 高级区（仅当已自定义版本列表源时自动展开），「恢复默认」同时收起。前端改动只需 `cd web && npm run build`，debug 实例从磁盘读 `web/dist`，刷新页面即生效。（**第九批后续二已把版本列表源整块从界面移除，见第 47 条**）
44. **移除 `frpc.toml` 悬浮预览（第九批后续）**：用户要求「配置文件不要悬浮预览了，只保留点击那个效果」。`Frpc.vue` 删掉 `n-popover` 包裹（触发按钮直接用 `n-button` 调 `openConfigModal`），随之删除只服务预览的 `previewLines`、`formatBytes`、`.cfg-pop*` 样式；`configSourceLabel` / `proxyCount` 仍被弹窗使用而保留；卡片右上角「刷新」按钮不变。
45. **下载源弹窗第三次排版（第九批后续）**：用户仍反馈「页面还是很乱」→ 改为无嵌套边框的列表卡片式：去掉与弹窗标题重复的「下载源」小标题；输入框 `:bordered="false"` 铺在行内（等宽字体），操作按钮换 SVG 图标（仍保留 `title`/`aria-label` 供无障碍与 E2E）；预设由虚线胶囊改实心浅灰圆角块；「版本列表源」折叠行放在分隔线下，箭头从向下改向右、展开旋转 90°；操作区移进 `n-modal preset="card"` 的 `#footer` 插槽（`Frpc.vue` 的 config modal 同用法）。E2E 依赖的 class（`.src-section`/`.src-row`/`.src-presets`/`.adv-toggle`/`.adv-value`/`.src-error`/`.link-btn` 等）保持不变。
46. **E2E 等待文本「frpc 版本」已不存在**：该文本只在版本下拉展开后的 `.menu-title` 里，页面加载完成时不可见；`/tmp/frpc_source_e2e.mjs` 的两处 `waitText('frpc 版本')` 改为等待 `.version-trigger` 出现（再等「运行中」）。前端改动只需 `cd web && npm run build`，debug 实例从磁盘读 `web/dist`，刷新页面即生效（不必重编 Rust / 重启服务）。
47. **界面只保留下载源、移除版本列表源配置（第九批后续二）**：用户质疑「为什么还是有版本源？直接配一个源不是包含版本和下载了吗？」——版本列表（GitHub releases API 的 JSON）与下载（release 文件前缀）是两类地址，镜像/加速前缀只代理后者，后端仍分别保存 `frpc.download_bases` / `frpc.releases_apis`；但界面不再暴露版本列表源：删掉 `FrpcVersionSelect.vue` 的 `.src-adv` 高级折叠区与 `sourceApis`/`newApi`/`showApiSection`/`apiCustomized`/`apiSummary`/`RELEASES_PRESETS`/`addApi`/`moveApi` 及相关 CSS；`saveSources` 提交 `bases` 与 `releases_apis: []`（恢复默认），`resetSources` 只重置下载源；`openSourceModal` 先 `open.value = false` 收起版本下拉。后端接口与 137 个测试不变（`tests/frpc_versions.rs` 仍覆盖多源版本列表 API）。E2E `/tmp/frpc_source_e2e.mjs` 删掉高级区/版本列表源步骤，新增「弹窗只有下载源、不含版本列表源/高级、无 `.adv-toggle`」断言，重跑 18/18 通过。
48. **源改成 releases 地址并自动推导（第九批后续三）**：用户问「源不是配置 `https://github.com/fatedier/frp/releases` 吗？获取到信息就知道下载地址了？」→ 引入 `resolve_source(raw)`：`.../releases`、`.../releases/download`、仓库根、`api.github.com/repos/{owner}/{repo}/releases` 或带镜像/加速前缀的 releases 地址都归一到 `download_base = {前缀}https://github.com/{owner}/{repo}/releases/download` 与 `releases_api = https://api.github.com/repos/{owner}/{repo}/releases`；非 GitHub 前缀（自建镜像）原样作下载前缀。踩坑：拼接 `github.com` 前缀时，`https://github.com/...` 的 scheme 部分与 `https://gh-proxy.com/https://github.com/...` 的半截协议都是「前缀」，用 `lower.ends_with("http://") || lower.ends_with("https://")` 判断已带协议（`github_origin`），否则出现 `https://https://github.com` 或 `.../https://https://github.com`。旧库设置值是 `/releases/download` 形态 → `Settings::load` 读入时统一 `source_display`；`Settings::view.customized` 改按解析后的 `download_base` 等价比较，避免「`/releases` 与 `/releases/download` 被判自定义」。`effective_releases_apis`：显式改过的 `frpc.releases_apis` 优先（沿用旧测试语义），否则用从下载源推导的 API（GitHub 源 → 官方 api.github.com；自建前缀 → 回落默认），`/available` 因此不再依赖单独配置版本列表源。E2E 默认源断言、预设 URL、页脚期望改为 `https://github.com/fatedier/frp/releases`；`cargo test` 140 全过。
49. **自定义上传证书最初只校验 PKCS#8 的公私钥匹配**（第十批返工）：`rcgen`（ring 后端）的 `KeyPair::from_pem` 只接受 PKCS#8 `PRIVATE KEY`，最初的实现对 `RSA PRIVATE KEY`（PKCS#1）与 `EC PRIVATE KEY`（SEC1）只校验 base64 就放行——不匹配的私钥会落盘，直到 frpc 启动才失败。改为在 `src/acme/certfile.rs` 内置最小 DER 读取器（`der_tlv` / `der_expect` / `bit_string_bytes` / `spki_public_bits` / `rsa_modulus_from_pkcs1` / `rsa_modulus_from_spki` / `ec_point_from_sec1`）分别比对 RSA 模数与 EC 公钥点；SEC1 缺 `[1]` 公钥字段时直接报错并提示 `openssl pkcs8 -topk8 -nocrypt`。单测只用合成 DER 结构，**不要往仓库里放真实私钥**（用 openssl 在 `/tmp` 生成材料做端到端验证）。
50. **上传证书与在途签发的竞态**：`PUT /api/domains/{id}/cert` 写文件前先 `state.certs.wait_idle(domain)`（拿该域名的签发互斥锁），否则刚上传的文件可能被随后完成的自动签发写回覆盖；`upload` 域名必须在 `CertManager::trigger` / `issue_domain` / `needs_issue` 三处都跳过，否则调度器会把自定义证书当成待签发（`needs_issue` 尤其容易漏）。
51. **Vue 模板属性里的撇号**：`Domains.vue` 里写 `: '自动签发（Let\'s Encrypt）'` 会让 `vue-tsc` 报模板表达式错误——模板属性值用双引号包裹时，表达式里的 `\'` 不被接受；改为直接写中文文案 + 普通 `Let's Encrypt`（放在双引号属性内）或把整段表达式挪进 `<script setup>`。
52. **说明文字改成图标悬浮时的坑**（第十一批）：① `tsconfig` 开了 `noUnusedLocals`，删掉模板里的 `n-text` / `router-link` 后必须同步删掉 `NText` / `RouterLink` 导入，否则 `vue-tsc` 直接失败；② 静态属性 `text="…"` 里的换行要写 `&#10;`、`web-<id>` 要写 `web-&lt;id&gt;`，而动态 `:text` 里用 `\n`（HTML 实体只在静态属性里被解码）；③ Vue 模板属性里不要写 `Let\'s`——双引号属性内的 `\'` 会原样保留成反斜杠，直接写 `Let's` 即可；④ `n-modal` / `n-card` 改用 `#header` 插槽放「标题 + 图标」时要把原来的 `title="…"` 属性删掉，否则标题会重复；⑤ 改完记得回归既有 E2E（下载源 18/18 仍通过），并清理不再使用的样式类（`.section-note` / `.footer-note` / `.page-note` / `.option-desc` / `.modal-foot-note`）。
53. **本机没有 Playwright 时用 Chrome CDP 做页面验证**（第十二批）：`/Applications/Google Chrome.app/Contents/MacOS/Google Chrome --headless=new --remote-debugging-port=<port> --user-data-dir=<临时目录>`，再用 Node 内置 `WebSocket` + `fetch` 走 CDP（`Page.navigate` / `Runtime.evaluate` / `Page.captureScreenshot` / `Emulation.setDeviceMetricsOverride`）。踩坑：① 必须加 `--disable-gpu`（否则 headless 下 GPU 进程崩溃直接退出）；② 页面内容在 `n-layout` 内部滚动容器里，`captureBeyondViewport` 截不到下半部分——先把视口高度设成 `.page` 的实际高度再截图；③ 登录用 `Runtime.evaluate` 里的 `fetch("/api/auth/login", { credentials: "same-origin" })` 拿会话 Cookie，再导航到目标页；④ 脚本结束时 `chrome.kill()`，并用不同端口 / 临时 profile 目录避免与上一次实例冲突。
54. **只读运行环境信息不要回显密钥**：配置引导需要知道「阿里云 AK/SK 是否已配置」，但接口只能给 `ali_key_set` / `ali_secret_set` / `cert_provider_ready` 这类布尔值；`cert_provider_ready` 要用 `CertManager::has_provider()`（真实 provider 是否构造成功）覆盖按环境变量推断的值，否则 DNS 客户端初始化失败时界面会误报「已配置」。集成测试要断言响应里不含 `SESSION_SECRET` / 管理员密码 / AK / SK 明文。
55. **axum 的 `nest` 会丢掉内层 fallback**（第十四批）：`PathRouter::nest` 只合并内层**路由**（源码里明确写着忽略内层 fallback 配置），所以把带 `.fallback(static_assets::serve)` 的 Router 直接 `nest("/frpcert", inner)` 后，`/frpcert/` 这类未命中路由的请求会落到外层 fallback（404），SPA 回退就没了。改用 `Router::nest_service(&base_path, inner)`：它注册 `{prefix}/{*rest}` + 前缀本身 + `{prefix}/` 并用 `StripPrefix` 剥前缀，内层 Router 作为整体服务（含自己的 fallback）被调用。
56. **子路径部署要让构建产物用相对路径**（第十四批）：`vite.config.ts` 设 `base: './'` 后，`index.html` 里的资源是 `./assets/...`、动态 import 是 `` import(`./Xxx-hash.js`) ``（相对模块 URL 解析），配合后端注入的 `<base href="/前缀/">` 就能挂在任意前缀下；`createWebHistory()` 不传参数时会自动读取 `<base href>`（`normalizeBase`），所以路由不用改。坑：① 别忘了 `http.ts` 的 `baseURL` 要从 `<base href>` 推导，否则接口请求打到站点根路径；② 子路径下浏览器仍会去**站点根路径**请求 `/favicon.ico`（与前缀无关），用内联 `data:` 图标消掉这条 404；③ nginx 侧 `proxy_pass` 结尾**不能**加 `/`（那是剥前缀），必须是 `proxy_pass http://127.0.0.1:8090;`。

---

## 13. 常用路径速查

| 用途 | 路径 |
|---|---|
| 构建产物（调试） | `target/debug/frpcert`、`target/debug/frpcert-spike` |
| 前端产物（被 rust-embed 引用） | `web/dist/`（每次改前端后 `cd web && npm run build`） |
| spike 输出 | `.spike/certs/<domain>/`、`.spike/acme/`（gitignore） |
| 运行时数据（容器/默认） | `/data/app.db`、`/data/frpc.toml`、`/data/frpc.toml.bak`、`/data/certs/<domain>/`、`/data/acme/`、`/data/frpc/versions/<x.y.z>/frpc`（托管 frpc 版本） |
| 本机 demo 数据 | `/tmp/frpcert-e2e/data`、假 frpc `/tmp/frpcert-e2e/fake-frpc`、测试密码哈希 `/tmp/frpcert-e2e-hash.txt` |
| frpc 管理页 | `http://127.0.0.1:8090/frpc`（进程状态与版本下拉 / 客户端配置含高级区 / 右上角 `frpc.toml` 点击打开弹窗编辑与反向解析，无悬浮预览） |
| 环境变量样例 | `.env.example`（复制为 `.env`，0600，不进 Git） |
| 依赖镜像 | `.cargo/config.toml`（rsproxy）；前端 npm `--registry=https://registry.npmmirror.com` |

---

## 14. 安全清单自查（对照 PLAN §10，2026-12-26）

| PLAN §10 条目 | 现状 | 代码位置 / 证据 |
|---|---|---|
| 单管理员；密码只存 argon2 哈希；支持 `ADMIN_PASSWORD_HASH` | ✅ | `src/auth.rs::hash_password`（argon2id PHC 默认参数）与 `verify_password`；`src/config.rs` 校验 `$argon2` 前缀与至少一个密码来源；`AppState::with_provider` 启动时解析 PHC；不落库明文密码 |
| 会话 HttpOnly + SameSite=Lax + 过期；`SESSION_SECRET` 足够随机 | ✅ | `session_cookie_header`（`HttpOnly; SameSite=Lax; Path=/; Max-Age=43200`）；`config.rs` 要求 `SESSION_SECRET` ≥32 字节；HMAC-SHA256 签名 + `exp` 校验（`verify_session`）；单测 `auth::cookie_header_has_security_attributes` 等 |
| 登录接口限速 | ✅ | `LoginLimiter`：5 分钟内失败 5 次锁定，返回 429 + `Retry-After`；单测 + 集成测试 `login_is_rate_limited_after_repeated_failures`；失败记事件（只记截断后的用户名） |
| CSRF：非 GET 校验 `X-CSRF-Token`；CORS 默认关闭 | ✅ | `Authed::from_request_parts` 对非 GET/HEAD/OPTIONS 做常量时间比较，失败 403；所有写接口与 logout 都用 `Authed`（仅 `POST /api/auth/login` 免鉴权）；未挂任何 CORS 层；集成测试覆盖 403 |
| 管理页默认只在内网/本机开放；不通过 frpc 暴露 | ✅（约定） | 监听 `0.0.0.0:8090` 由宿主机防火墙限制（README/Dockerfile 说明）；frpc 配置只来自用户录入的域名（`render_config`），不会自动加管理域名；README「从现有 frpc 部署迁移」与「安全提示」已写明不要把管理页域名录入面板 |
| AK/SK 只从环境变量读取、不进日志、`.env` 不进 Git | ✅ | `config.rs` 只读 `ALI_KEY`/`ALI_SECRET`；`AliyunDns` 的 `Debug` 脱敏；`Config` 的 `Debug` 本次改为脱敏；`.gitignore` 忽略 `.env` / `.env.*`（保留 `.env.example`）；全仓无真实密钥 |
| frps token 存 DB 但 API 掩码；更新时留空不覆盖 | ✅ | `SettingsView` 只给 `auth_token_set`；`api/settings.rs` 空串不修改；事件只记字段名；`Settings` 的 `Debug` 本次改为脱敏 |
| 私钥文件 0600，`/data` 0700；证书 API 不返回私钥 | ✅ | `certfile.rs`：目录 0700、`privkey.pem` 0600、ACME 账户 0600、临时文件 + fsync + rename；`db::open` 本次增加 `DATA_DIR` chmod 0700；`domains::cert_info` 只含元信息，`/cert` 集成测试断言无 `privkey` |
| 子进程使用参数数组，不拼 shell | ✅ | `frpc.rs` 全部用 `Command::new(bin).arg(...)`；无 `sh -c`（`tests/` 里的 shell 脚本只用于假 frpc 替身） |
| frpc 配置先 verify 再替换；保留 `.bak` 回滚 | ✅ | `frpc.rs::apply`：写 tmp → `frpc verify -c tmp` → 备份 `.bak` → rename → 重启 → 观察 1.5s → 失败回滚；`tests/frpc.rs` 8+1 个行为测试；本次加固：tmp/配置/`.bak` 0600、verify 报错与 frpc stderr/stdout 的 token 脱敏 |
| 事件日志记录关键操作，不记录密钥 | ✅ | 登录失败/成功/退出、设置更新（仅改动的键名）、域名增改删、签发成功/失败、手动续签、frpc 应用/失败/回滚/意外退出/手动重启；事件消息不含 token/私钥/AK；本次测试断言 verify 失败与崩溃消息里的 token 变为 `<redacted>` |
| 依赖版本锁定 | ✅ | `Cargo.lock`、`web/package-lock.json` 均存在且不被 `.gitignore` 忽略；Dockerfile 用 `cargo build --release --locked`、`npm ci`；frpc 固定 `FRP_VERSION=0.68.0` 并在构建时校验版本 |

**自查结论**：本次无未解决的高危项；新增 4 处加固（配置/设置 `Debug` 脱敏、frpc 输出脱敏、`DATA_DIR` 0700、`frpc.toml`/`.bak` 0600）并补了对应测试。第四批 frpc 版本管理补充：下载走官方 release 的 SHA-256 校验和文件、校验压缩包后再解压、只提取 `frpc` 普通文件（忽略路径，防目录穿越）、体积上限 128MiB、安装前 `frpc -v` 核对版本、临时文件 + rename 原子替换；下载/删除接口均要求登录 + CSRF；删除正在使用的版本被拒；第六批起允许先选未安装版本，但 apply/重启只从受信任的 `FRP_DOWNLOAD_BASE` 下载并强制 SHA-256 校验与 `frpc -v` 版本核对（不符不落盘），失败会在最近应用与事件中明确报错且不会悄悄回退；事件只记版本号与操作。**第七批补充**：`PUT /api/frpc/config` 需登录 + CSRF；解析白名单 + 类型/取值校验、256 KiB 上限；`auth.token` 占位/留空不改已有 token，新明文才更新；响应 `parsed.changed` 只含 settings 键名、`warnings` 只含提示文本，**任何响应/事件都不回显 token**；`[[proxies]]` 仅对比提示、不写回域名表（防止经配置文本篡改后端地址/证书路径）；`ParsedFrpcConfig` 不派生 `Debug`；`FRPC_BIN` 环境变量已删除，所有 frpc 只从托管目录运行，镜像内置 frpc 由入口脚本放入托管目录。**第八批补充**：自定义代理 CRUD 与 `PUT /api/frpc/config` 均需登录 + CSRF；代理块只允许单个 `[[proxies]]`（拒绝全局键，避免经块注入 `serverAddr`/`auth.token` 等服务端配置）、单块 ≤32 KiB、类型白名单与必填字段校验；`web-<数字>` 名称保留给受管代理，自定义代理不能占用；启用中的自定义代理之间及与受管域名双向冲突校验，冲突时不写库；事件只记代理名称/类型/操作计数，不记代理内容；`PUT /api/frpc/config` 响应不返回 token 与完整代理文本（`proxies` 仅返回当前自定义代理列表，前端本就有权查看）。仓库目录本身未 `git init`，`.gitignore` 规则已核对覆盖 `.env*`（保留 `.env.example`）、`/data/`、`/.spike/`、`/target/`、`web/dist/`、`node_modules/`；当前工作区存在 `data/`（本地测试数据，600 权限）与构建产物，无真实密钥。 **第九批补充**：下载源/版本列表源仅允许 `http`/`https`、有主机名、禁止 userinfo（不把凭据写进 URL/设置库）、禁止 query/fragment、长度 ≤512、数量 ≤8；`PUT /api/settings` 的 `frpc.download` 仅管理员可改（登录 + CSRF），事件只记键名 `frpc.download_bases` / `frpc.releases_apis` 不记 URL；下载仍强制 SHA-256 校验和与 `frpc -v` 版本核对（每个源独立校验，失败不落盘），只从受信任的设置源/默认源下载；版本列表与下载请求均先 `init_crypto()` 并遵循系统代理环境变量。**第九批后续三补充**：源解析只接受 http/https 且沿用 `validate_source_url` 的约束（无 userinfo/query/fragment、≤512 字符、≤8 个）；`resolve_source` 仅从 URL 结构推导 downloads/api 地址，`{owner}/{repo}` 只允许字母数字与 `._-`，不会把任意输入拼成其他主机；下载仍逐源 SHA-256 校验与 `frpc -v` 核对。
