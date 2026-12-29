//! frpc 配置渲染、校验、原子替换与进程守护（PLAN.md §7.3）。
//!
//! 所有对 frpc 的操作（应用配置、重启、停止、崩溃后自动重启）都由一个后台 actor 串行执行：
//!
//! 1. 按设置 + 启用的域名渲染 `frpc.toml`（没有证书文件的启用域名会被跳过并在结果里列出）；
//! 2. 写临时文件后执行 `frpc verify -c <tmp>`，非 0 直接中止，不动现有配置和进程；
//! 3. 备份现有 `frpc.toml` 为 `frpc.toml.bak`，原子 rename 替换；
//! 4. 重启 frpc 子进程并观察一小段时间；期间退出则恢复 `.bak` 并用旧配置重启；
//! 5. 运行中意外退出：按指数退避重启（500ms 起，上限 30s）。
//!
//! frpc 不存在（例如本地开发机）时不会报错崩掉：状态里 `installed=false`，`apply` 返回明确错误。

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot};
use tracing::{debug, info, warn};

use crate::config::Config;
use crate::custom_proxies::{self, CustomProxy};
use crate::db::{self, Db};
use crate::domains::{self, DomainRow};
use crate::frpc_versions;
use crate::nginx::NGINX_HTTP_BIND;
use crate::settings::{
    self, DEFAULT_HEARTBEAT_INTERVAL, DEFAULT_HEARTBEAT_TIMEOUT, DEFAULT_LOG_DISABLE_PRINT_COLOR,
    DEFAULT_LOG_LEVEL, DEFAULT_LOG_MAX_DAYS, DEFAULT_TRANSPORT_PROTOCOL, Settings,
};

pub const FRPC_CONFIG_FILE: &str = "frpc.toml";
pub const FRPC_BACKUP_FILE: &str = "frpc.toml.bak";
pub const FRPC_TEMP_FILE: &str = "frpc.toml.tmp";

const INITIAL_BACKOFF: Duration = Duration::from_millis(500);
const MAX_BACKOFF: Duration = Duration::from_secs(30);
/// 稳定运行超过这个时长后，退避重置。
const STABLE_RUN: Duration = Duration::from_secs(60);
const STOP_GRACE: Duration = Duration::from_secs(3);
/// 应用新配置后观察子进程是否存活的时长。
const DEFAULT_OBSERVE: Duration = Duration::from_millis(1500);
const STDERR_TAIL_LINES: usize = 5;
/// 等待 `frpc reload`（admin API 调用）的超时时间。
const RELOAD_TIMEOUT: Duration = Duration::from_secs(10);

// ── 配置渲染 ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkippedProxy {
    pub domain: String,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct RenderOutput {
    pub toml: String,
    pub proxy_count: usize,
    /// 启用但没有证书文件、因而没有生成代理的域名。
    pub skipped: Vec<SkippedProxy>,
}

/// 域名代理的 `customDomains` 列表：主域名 + 附加域名（去空、去重，保持顺序）。
fn proxy_custom_domains(row: &DomainRow) -> Vec<String> {
    let mut names = vec![row.domain.clone()];
    for extra in row
        .extra_domains
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        if !names.iter().any(|existing| existing == extra) {
            names.push(extra.to_string());
        }
    }
    names
}

/// 渲染 `frpc.toml`（不使用 nginx 路由；供测试与不关心 nginx 的调用方使用）。
pub fn render_config(
    settings: &Settings,
    domains: &[DomainRow],
    custom_proxies: &[CustomProxy],
    data_dir: &Path,
) -> RenderOutput {
    render_config_with_nginx(settings, domains, custom_proxies, &HashMap::new(), data_dir)
}

/// 渲染 `frpc.toml`：
/// - 每个**启用且证书文件存在**的域名生成一个受管的 `https2http` 代理（名称默认 `web-<id>`，可在域名里自定义）；
/// - `nginx_routes` 里的域名（启用的 Nginx HTTP 站点）把 `localAddr` 改为本机 nginx 端口，
///   并把 Host 重写为该域名（保证 nginx 的 `server_name` 能匹配）；
/// - 每个启用的自定义代理按原样追加其 `[[proxies]]` 块（见 `custom_proxies` 模块）。
pub fn render_config_with_nginx(
    settings: &Settings,
    domains: &[DomainRow],
    custom_proxies: &[CustomProxy],
    nginx_routes: &HashMap<String, u16>,
    data_dir: &Path,
) -> RenderOutput {
    let mut out = String::new();
    out.push_str(
        "# 本文件由 FrpCert 自动生成；推荐在「穿透服务」页修改，也可在 frpc.toml 弹窗中编辑后解析回设置。\n\n",
    );
    out.push_str(&format!(
        "serverAddr = {}\n",
        toml_string(&settings.frps_server_addr)
    ));
    out.push_str(&format!("serverPort = {}\n", settings.frps_server_port));
    out.push_str(&format!(
        "loginFailExit = {}\n",
        settings.frps_login_fail_exit
    ));
    if !settings.frpc_user.is_empty() {
        out.push_str(&format!("user = {}\n", toml_string(&settings.frpc_user)));
    }
    out.push_str("\nauth.method = \"token\"\n");
    out.push_str(&format!(
        "auth.token = {}\n",
        toml_string(&settings.frps_auth_token)
    ));

    // frpc 内置 admin API：仅监听回环地址，供 `frpc reload` 热重载代理配置使用。
    // 密码由 SESSION_SECRET 派生（见 settings::derive_frpc_admin_password），不出现在 API / 日志里。
    out.push_str("\nwebServer.addr = \"127.0.0.1\"\n");
    out.push_str(&format!(
        "webServer.port = {}\n",
        settings.frpc_admin_port_or_default()
    ));
    out.push_str(&format!(
        "webServer.user = {}\n",
        toml_string(crate::settings::FRPC_ADMIN_USER)
    ));
    out.push_str(&format!(
        "webServer.password = {}\n",
        toml_string(&settings.frpc_admin_password)
    ));

    // 客户端通用配置：只写非默认值，保持生成的 frpc.toml 简洁。
    let transport = &settings.frpc_transport;
    let mut transport_lines = String::new();
    if transport.protocol != DEFAULT_TRANSPORT_PROTOCOL {
        transport_lines.push_str(&format!(
            "transport.protocol = {}\n",
            toml_string(&transport.protocol)
        ));
    }
    if transport.pool_count > 0 {
        transport_lines.push_str(&format!("transport.poolCount = {}\n", transport.pool_count));
    }
    if !transport.tcp_mux {
        transport_lines.push_str("transport.tcpMux = false\n");
    }
    if transport.heartbeat_interval != DEFAULT_HEARTBEAT_INTERVAL {
        transport_lines.push_str(&format!(
            "transport.heartbeatInterval = {}\n",
            transport.heartbeat_interval
        ));
    }
    if transport.heartbeat_timeout != DEFAULT_HEARTBEAT_TIMEOUT {
        transport_lines.push_str(&format!(
            "transport.heartbeatTimeout = {}\n",
            transport.heartbeat_timeout
        ));
    }
    if !transport.tls_enable {
        transport_lines.push_str("transport.tls.enable = false\n");
    }
    if !transport_lines.is_empty() {
        out.push('\n');
        out.push_str(&transport_lines);
    }
    // 日志配置：只输出非默认值，保持 frpc.toml 简洁。
    let mut log_lines = String::new();
    if settings.frpc_log_level != DEFAULT_LOG_LEVEL {
        log_lines.push_str(&format!(
            "log.level = {}\n",
            toml_string(&settings.frpc_log_level)
        ));
    }
    if !settings.frpc_log_to.is_empty() {
        log_lines.push_str(&format!(
            "log.to = {}\n",
            toml_string(&settings.frpc_log_to)
        ));
    }
    if settings.frpc_log_max_days != DEFAULT_LOG_MAX_DAYS {
        log_lines.push_str(&format!("log.maxDays = {}\n", settings.frpc_log_max_days));
    }
    if settings.frpc_log_disable_print_color != DEFAULT_LOG_DISABLE_PRINT_COLOR {
        log_lines.push_str("log.disablePrintColor = true\n");
    }
    if !log_lines.is_empty() {
        out.push('\n');
        out.push_str(&log_lines);
    }

    let mut proxy_count = 0usize;
    let mut skipped = Vec::new();
    for row in domains {
        if row.enabled == 0 {
            continue;
        }
        let cert_dir = domains::cert_dir(data_dir, &row.domain);
        let crt = cert_dir.join("fullchain.pem");
        let key = cert_dir.join("privkey.pem");
        if !crt.is_file() || !key.is_file() {
            skipped.push(SkippedProxy {
                domain: row.domain.clone(),
                reason: "证书文件不存在".into(),
            });
            continue;
        }
        let names = proxy_custom_domains(row);

        out.push_str("\n[[proxies]]\n");
        out.push_str(&format!(
            "name = {}\n",
            toml_string(&domains::effective_proxy_name(row))
        ));
        out.push_str("type = \"https\"\n");
        out.push_str(&format!(
            "customDomains = [{}]\n",
            names
                .iter()
                .map(|name| toml_string(name))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        let via_nginx = nginx_routes.get(&row.domain).copied();
        let local_addr = match via_nginx {
            Some(port) => format!("{NGINX_HTTP_BIND}:{port}"),
            None => row.local_addr.clone(),
        };
        // 走 nginx 时固定把 Host 重写为主域名，确保 nginx 的 server_name 命中该站点
        // （直连模式仍按域名配置里的 host_header_rewrite）。
        let host_header_rewrite = match via_nginx {
            Some(_) => row.domain.clone(),
            None => row.host_header_rewrite.clone(),
        };
        out.push_str("\n[proxies.plugin]\n");
        out.push_str("type = \"https2http\"\n");
        out.push_str(&format!("localAddr = {}\n", toml_string(&local_addr)));
        out.push_str(&format!("crtPath = {}\n", toml_string(&path_str(&crt))));
        out.push_str(&format!("keyPath = {}\n", toml_string(&path_str(&key))));
        if !host_header_rewrite.is_empty() {
            out.push_str(&format!(
                "hostHeaderRewrite = {}\n",
                toml_string(&host_header_rewrite)
            ));
        }
        out.push_str("requestHeaders.set.x-from-where = \"frp\"\n");
        proxy_count += 1;
    }

    // 自定义代理：原样追加已保存的 [[proxies]] 块（停用的跳过）。
    for custom in custom_proxies.iter().filter(|proxy| proxy.enabled != 0) {
        out.push('\n');
        out.push_str(custom.content.trim());
        out.push('\n');
        proxy_count += 1;
    }

    RenderOutput {
        toml: out,
        proxy_count,
        skipped,
    }
}

/// TOML 基本字符串（双引号）转义。
pub fn toml_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 || ch as u32 == 0x7f => {
                out.push_str(&format!("\\u{:04X}", ch as u32));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn path_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// 生成一条成功的应用结果说明：`<动作>（N 个代理）`，附带跳过域名信息。
fn apply_success_message(prefix: &str, proxy_count: usize, skipped: &[SkippedProxy]) -> String {
    let mut message = format!("{prefix}（{proxy_count} 个代理）");
    if !skipped.is_empty() {
        message.push_str(&format!(
            "；{} 个启用域名暂无证书，已跳过：{}",
            skipped.len(),
            skipped
                .iter()
                .map(|skip| skip.domain.clone())
                .collect::<Vec<_>>()
                .join("、")
        ));
    }
    message
}

/// `apply_success_message` 的英文版，用于事件日志的 `message_en`。
fn apply_success_message_en(prefix: &str, proxy_count: usize, skipped: &[SkippedProxy]) -> String {
    let mut message = format!("{prefix} ({proxy_count} proxies)");
    if !skipped.is_empty() {
        message.push_str(&format!(
            "; {} enabled domain(s) have no certificate yet and were skipped: {}",
            skipped.len(),
            skipped
                .iter()
                .map(|skip| skip.domain.clone())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    message
}

/// `frpc.toml` 里 `[[proxies]]` 之前的客户端通用配置段（不含首尾空白），用于判断能否热重载。
fn common_section(toml: &str) -> &str {
    let index = toml.find("[[proxies]]").unwrap_or(toml.len());
    toml[..index].trim_end()
}

/// 每个被代理域名当前证书文件的内容摘要（路径 -> sha256）。
/// 仅用于判断「已加载的证书内容是否变化」：变化（续签 / 重新上传）必须重启 frpc 才能重新加载；
/// 新增/移除域名对应的新证书路径由代理配置变化体现，可以热重载。
fn cert_file_hashes(domains: &[DomainRow], data_dir: &Path) -> BTreeMap<String, String> {
    use sha2::{Digest, Sha256};
    let mut hashes = BTreeMap::new();
    for row in domains.iter().filter(|row| row.enabled != 0) {
        let dir = domains::cert_dir(data_dir, &row.domain);
        for name in ["fullchain.pem", "privkey.pem"] {
            let path = dir.join(name);
            if let Ok(bytes) = std::fs::read(&path) {
                let digest = Sha256::digest(&bytes);
                let mut hex = String::with_capacity(digest.len() * 2);
                for byte in digest {
                    use std::fmt::Write as _;
                    let _ = write!(hex, "{byte:02x}");
                }
                hashes.insert(path_str(&path), hex);
            }
        }
    }
    hashes
}

/// 上一次启动/重载时已知的证书内容是否都未变化（新增/删除的证书路径不算变化）。
fn cert_contents_unchanged(
    previous: Option<&BTreeMap<String, String>>,
    current: &BTreeMap<String, String>,
) -> bool {
    let Some(previous) = previous else {
        return false;
    };
    previous
        .iter()
        .all(|(path, hash)| current.get(path).is_none_or(|now| now == hash))
}

/// 选一个本机回环地址上的空闲端口，作为 frpc admin API（热重载）监听端口。
fn pick_free_local_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .ok()
        .and_then(|listener| listener.local_addr().ok())
        .map(|addr| addr.port())
        .unwrap_or(settings::DEFAULT_FRPC_ADMIN_PORT)
}

/// 把文本里的 frps token 与 frpc admin 密码替换成 `<redacted>`。
fn redact_settings_secrets(text: &str, settings: &Settings) -> String {
    let masked = redact_secret(text, &settings.frps_auth_token);
    redact_secret(&masked, &settings.frpc_admin_password)
}

// ── 状态 ─────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyResult {
    pub ok: bool,
    pub at: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExitInfo {
    pub code: Option<i32>,
    pub at: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct FrpcStatus {
    pub installed: bool,
    pub running: bool,
    pub pid: Option<u32>,
    pub version: Option<String>,
    /// 实际使用的 frpc 可执行文件（托管版本目录下的 frpc）。
    pub bin: String,
    /// 设置里选中的托管版本 `x.y.z`。
    pub selected_version: String,
    pub config_path: String,
    pub last_apply: Option<ApplyResult>,
    pub last_exit: Option<ExitInfo>,
    pub restarts: u32,
    /// 人类可读的当前状态。
    pub message: String,
}

#[derive(Default)]
struct Snapshot {
    installed: bool,
    running: bool,
    pid: Option<u32>,
    version: Option<String>,
    bin: PathBuf,
    selected_version: String,
    last_apply: Option<ApplyResult>,
    last_exit: Option<ExitInfo>,
    restarts: u32,
}

enum ActorCmd {
    Apply {
        reply: oneshot::Sender<Result<ApplyResult, String>>,
    },
    Restart {
        reply: oneshot::Sender<Result<(), String>>,
    },
    Shutdown {
        reply: oneshot::Sender<()>,
    },
}

/// 对外句柄：`clone` 共享同一个守护 actor。
#[derive(Clone)]
pub struct FrpcManager {
    tx: mpsc::Sender<ActorCmd>,
    snapshot: Arc<RwLock<Snapshot>>,
    config_path: PathBuf,
}

impl FrpcManager {
    /// 用默认观察时长启动守护任务。
    pub fn start(config: &Config, db: Db) -> Self {
        Self::start_with_observe(config, db, DEFAULT_OBSERVE)
    }

    /// `observe` 是应用新配置后观察子进程是否存活的时长（测试里会调短）。
    pub fn start_with_observe(config: &Config, db: Db, observe: Duration) -> Self {
        // 先用内置默认版本同步探测一次（保证 start 返回后 status() 立刻有值）；
        // 真正的选中版本由守护任务启动后立刻从设置里读取并刷新（未选择时为空）。
        let selected = frpc_versions::DEFAULT_FRPC_VERSION.to_string();
        let bin = frpc_versions::managed_bin(&config.data_dir, &selected);
        let installed = bin.is_file();
        let version = if installed {
            detect_version(&bin)
        } else {
            None
        };
        let (tx, rx) = mpsc::channel(8);
        let snapshot = Arc::new(RwLock::new(Snapshot {
            installed,
            version,
            bin: bin.clone(),
            selected_version: selected,
            ..Snapshot::default()
        }));
        let actor = Actor {
            config: config.clone(),
            db,
            snapshot: snapshot.clone(),
            bin,
            running_bin: None,
            cert_hashes: None,
            child: None,
            started_at: None,
            last_exit: None,
            last_apply: None,
            restarts: 0,
            next_restart: None,
            backoff: INITIAL_BACKOFF,
            observe,
            stderr_tail: Arc::new(StdMutex::new(VecDeque::new())),
            secret: Arc::new(StdMutex::new(String::new())),
        };
        tokio::spawn(actor.run(rx));
        Self {
            tx,
            snapshot,
            config_path: config.data_dir.join(FRPC_CONFIG_FILE),
        }
    }

    pub fn status(&self) -> FrpcStatus {
        let snap = self.snapshot.read().expect("snapshot 锁未被污染");
        let message = if snap.selected_version.is_empty() {
            "尚未选择 frpc 版本：请在「穿透服务」页选择并下载合适的版本".to_string()
        } else if !snap.installed {
            format!(
                "frpc {} 尚未安装：{}（应用或重启时会自动下载安装）",
                snap.selected_version,
                snap.bin.display()
            )
        } else if snap.running {
            "运行中".to_string()
        } else if let Some(apply) = &snap.last_apply
            && !apply.ok
        {
            format!("未运行（{}）", apply.message)
        } else if snap.last_exit.is_some() {
            "已退出，等待重启".to_string()
        } else {
            "未运行".to_string()
        };
        FrpcStatus {
            installed: snap.installed,
            running: snap.running,
            pid: snap.pid,
            version: snap.version.clone(),
            bin: path_str(&snap.bin),
            selected_version: snap.selected_version.clone(),
            config_path: path_str(&self.config_path),
            last_apply: snap.last_apply.clone(),
            last_exit: snap.last_exit.clone(),
            restarts: snap.restarts,
            message,
        }
    }

    /// 渲染 + 校验 + 原子替换 + 重启 + 观察，失败时回滚。
    pub async fn apply(&self) -> Result<ApplyResult, String> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(ActorCmd::Apply { reply })
            .await
            .map_err(|_| "frpc 守护任务已退出".to_string())?;
        rx.await.map_err(|_| "frpc 守护任务已退出".to_string())?
    }

    /// 只重启进程，不改配置。
    pub async fn restart(&self) -> Result<(), String> {
        let (reply, rx) = oneshot::channel();
        self.tx
            .send(ActorCmd::Restart { reply })
            .await
            .map_err(|_| "frpc 守护任务已退出".to_string())?;
        rx.await.map_err(|_| "frpc 守护任务已退出".to_string())?
    }

    /// 优雅停止 frpc 并退出守护任务。
    pub async fn shutdown(&self) {
        let (reply, rx) = oneshot::channel();
        if self.tx.send(ActorCmd::Shutdown { reply }).await.is_ok() {
            let _ = rx.await;
        }
    }
}

// ── 守护 actor ───────────────────────────────────────────────────────

enum Event {
    Cmd(Option<ActorCmd>),
    Exited(std::io::Result<std::process::ExitStatus>),
    RestartDue,
}

struct Actor {
    config: Config,
    db: Db,
    snapshot: Arc<RwLock<Snapshot>>,
    /// 当前使用的 frpc 可执行文件（随设置里的 `frpc.version` 更新）。
    bin: PathBuf,
    /// 当前运行中子进程所使用的 frpc 可执行文件：只有一致时才允许热重载（切换版本必须重启）。
    running_bin: Option<PathBuf>,
    /// 上一次启动/重载时引用的证书文件摘要：已加载的证书内容变化（续签）必须重启才能重新加载。
    cert_hashes: Option<BTreeMap<String, String>>,
    child: Option<Child>,
    started_at: Option<Instant>,
    last_exit: Option<ExitInfo>,
    last_apply: Option<ApplyResult>,
    restarts: u32,
    next_restart: Option<Instant>,
    backoff: Duration,
    observe: Duration,
    stderr_tail: Arc<StdMutex<VecDeque<String>>>,
    /// 当前 frps token，用于在转发 frpc 输出 / 错误消息前做脱敏。
    secret: Arc<StdMutex<String>>,
}

impl Actor {
    /// 进程重启后恢复最近一次应用结果（让「最近应用」在重启后依然可见）。
    async fn load_persisted_last_apply(&self) -> Option<ApplyResult> {
        let raw = settings::get_value(&self.db, settings::KEY_FRPC_LAST_APPLY)
            .await
            .ok()??;
        match serde_json::from_str::<ApplyResult>(&raw) {
            Ok(result) => Some(result),
            Err(err) => {
                warn!(%err, "读取持久化的 frpc 最近应用结果失败，已忽略");
                None
            }
        }
    }

    /// 按设置里的 `frpc.version` 更新当前使用的二进制（同时刷新状态里的 installed/version/bin）。
    fn set_bin(&mut self, selection: &str) {
        let selection = frpc_versions::normalize_version(selection).unwrap_or_default();
        let bin = frpc_versions::resolve_bin(&self.config, &selection);
        let installed = !selection.is_empty() && bin.is_file();
        let version = if installed {
            detect_version(&bin)
        } else {
            None
        };
        self.bin = bin.clone();
        let mut snap = self.snapshot.write().expect("snapshot 锁未被污染");
        snap.installed = installed;
        snap.version = version;
        snap.bin = bin;
        snap.selected_version = selection;
    }

    async fn refresh_bin_from_settings(&mut self) {
        match Settings::load(&self.db, &self.config).await {
            Ok(settings) => self.set_bin(&settings.frpc_version),
            Err(err) => warn!(%err, "读取设置失败，frpc 版本保持未选择状态"),
        }
    }

    /// 选中的托管版本还没安装时，自动从 release 下载、校验并安装。
    ///
    /// - 版本号为空 / 非法直接报错（不会悄悄回退到别的版本）；
    /// - 已安装直接返回；
    /// - 安装失败返回带版本号的中文原因。
    async fn ensure_selected_installed(&mut self, selection: &str) -> Result<(), String> {
        let version = frpc_versions::normalize_version(selection)
            .map_err(|err| format!("frpc 版本号不合法：{err}"))?;
        let bin = frpc_versions::managed_bin(&self.config.data_dir, &version);
        if bin.is_file() {
            return Ok(());
        }
        info!(%version, "托管 frpc 版本未安装，开始自动下载安装");
        // 下载源来自设置（可多源按顺序回退）；读取失败时退回内置官方源。
        let bases = match Settings::load(&self.db, &self.config).await {
            Ok(settings) => settings.frpc_download_bases,
            Err(err) => {
                warn!(%err, "读取下载源设置失败，使用默认下载源");
                vec![frpc_versions::DEFAULT_FRP_DOWNLOAD_BASE.to_string()]
            }
        };
        let path = frpc_versions::download_and_install_from_sources(
            &self.config.data_dir,
            &version,
            &bases,
        )
        .await
        .map_err(|err| format!("自动安装 frpc {version} 失败：{err}"))?;
        self.set_bin(&version);
        let message = format!(
            "frpc {version} 未安装，已自动下载并安装（{}）",
            path.display()
        );
        let message_en = format!(
            "frpc {version} was not installed; downloaded and installed automatically ({})",
            path.display()
        );
        info!(%version, "已自动下载并安装 frpc");
        db::log_event(&self.db, None, "info", &message, &message_en).await;
        Ok(())
    }

    async fn run(mut self, mut rx: mpsc::Receiver<ActorCmd>) {
        let mut child: Option<Child> = None;
        self.refresh_bin_from_settings().await;
        if let Some(result) = self.load_persisted_last_apply().await {
            self.last_apply = Some(result.clone());
            self.snapshot
                .write()
                .expect("snapshot 锁未被污染")
                .last_apply = Some(result);
        }
        loop {
            let next_restart = self.next_restart;
            let event = tokio::select! {
                cmd = rx.recv() => Event::Cmd(cmd),
                status = wait_child(&mut child), if child.is_some() => Event::Exited(status),
                _ = sleep_until_opt(next_restart), if child.is_none() && next_restart.is_some() => Event::RestartDue,
            };
            match event {
                Event::Cmd(None) => {
                    self.child = child;
                    self.stop_child().await;
                    break;
                }
                Event::Cmd(Some(ActorCmd::Shutdown { reply })) => {
                    self.child = child;
                    self.stop_child().await;
                    let _ = reply.send(());
                    break;
                }
                Event::Cmd(Some(ActorCmd::Apply { reply })) => {
                    self.child = child;
                    let result = self.apply().await;
                    let _ = reply.send(result);
                    child = self.child.take();
                }
                Event::Cmd(Some(ActorCmd::Restart { reply })) => {
                    self.child = child;
                    let result = self.restart().await;
                    let _ = reply.send(result);
                    child = self.child.take();
                }
                Event::Exited(status) => {
                    child = None;
                    self.on_child_exit(status).await;
                }
                Event::RestartDue => {
                    match self.spawn_child().await {
                        Ok(()) => info!("frpc 已按退避计划重新启动"),
                        Err(err) => {
                            warn!(%err, "自动重启 frpc 失败，停止重试");
                            self.next_restart = None;
                            let message = format!("自动重启 frpc 失败：{err}");
                            let message_en = format!("Failed to auto-restart frpc: {err}");
                            self.record_last_apply(false, message.clone()).await;
                            db::log_event(&self.db, None, "error", &message, &message_en).await;
                        }
                    }
                    child = self.child.take();
                }
            }
        }
    }

    fn config_path(&self) -> PathBuf {
        self.config.data_dir.join(FRPC_CONFIG_FILE)
    }

    fn backup_path(&self) -> PathBuf {
        self.config.data_dir.join(FRPC_BACKUP_FILE)
    }

    fn temp_path(&self) -> PathBuf {
        self.config.data_dir.join(FRPC_TEMP_FILE)
    }

    fn sync_running(&self) {
        let mut snap = self.snapshot.write().expect("snapshot 锁未被污染");
        snap.running = self.child.is_some();
        snap.pid = self.child.as_ref().and_then(|child| child.id());
    }

    async fn record_last_apply(&mut self, ok: bool, message: String) -> ApplyResult {
        let result = ApplyResult {
            ok,
            at: db::now_iso(),
            message,
        };
        self.last_apply = Some(result.clone());
        self.snapshot
            .write()
            .expect("snapshot 锁未被污染")
            .last_apply = Some(result.clone());
        // 持久化到 settings 的内部键 `frpc.last_apply`（不通过设置接口暴露）。
        match serde_json::to_string(&result) {
            Ok(json) => {
                if let Err(err) =
                    settings::set_value(&self.db, settings::KEY_FRPC_LAST_APPLY, &json).await
                {
                    warn!(%err, "持久化 frpc 最近应用结果失败");
                }
            }
            Err(err) => warn!(%err, "序列化 frpc 最近应用结果失败"),
        }
        result
    }

    fn stderr_tail_text(&self) -> Option<String> {
        let tail = self.stderr_tail.lock().expect("stderr 缓冲锁未被污染");
        if tail.is_empty() {
            None
        } else {
            Some(tail.iter().cloned().collect::<Vec<_>>().join(" | "))
        }
    }

    /// 启动一个 frpc 子进程（不校验配置，调用方负责）。
    async fn spawn_child(&mut self) -> Result<(), String> {
        if !self.bin.is_file() {
            return Err(format!(
                "未找到 frpc 可执行文件：{}（请在「穿透服务」页选择版本或重新安装）",
                self.bin.display()
            ));
        }
        let config_path = self.config_path();
        if !config_path.is_file() {
            return Err(format!("frpc 配置不存在：{}", config_path.display()));
        }
        self.stderr_tail
            .lock()
            .expect("stderr 缓冲锁未被污染")
            .clear();
        let mut command = Command::new(&self.bin);
        command
            .arg("-c")
            .arg(&config_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|err| format!("启动 frpc 失败：{err}"))?;
        if let Some(stdout) = child.stdout.take() {
            spawn_log_reader(stdout, false, self.stderr_tail.clone(), self.secret.clone());
        }
        if let Some(stderr) = child.stderr.take() {
            spawn_log_reader(stderr, true, self.stderr_tail.clone(), self.secret.clone());
        }
        info!(pid = child.id(), bin = %self.bin.display(), "frpc 已启动");
        self.child = Some(child);
        self.running_bin = Some(self.bin.clone());
        self.started_at = Some(Instant::now());
        self.next_restart = None;
        self.sync_running();
        Ok(())
    }

    /// 停止子进程：先 SIGTERM，宽限期后仍在则强杀。
    async fn stop_child(&mut self) {
        self.running_bin = None;
        let Some(mut child) = self.child.take() else {
            self.sync_running();
            return;
        };
        let pid = child.id();
        #[cfg(unix)]
        if let Some(pid) = pid {
            // SAFETY: 给刚 spawn 的子进程发 SIGTERM；pid 来自仍存活的 Child 句柄。
            unsafe {
                libc::kill(pid as i32, libc::SIGTERM);
            }
        }
        #[cfg(not(unix))]
        let _ = pid;
        if tokio::time::timeout(STOP_GRACE, child.wait())
            .await
            .is_err()
        {
            warn!(?pid, "frpc 未在宽限期内退出，强制结束");
            let _ = child.start_kill();
            let _ = child.wait().await;
        }
        self.started_at = None;
        self.sync_running();
    }

    async fn apply(&mut self) -> Result<ApplyResult, String> {
        let mut settings = match Settings::load(&self.db, &self.config).await {
            Ok(settings) => settings,
            Err(err) => {
                let message = format!("读取设置失败：{err}");
                self.record_last_apply(false, message.clone()).await;
                return Err(message);
            }
        };
        self.set_bin(&settings.frpc_version);
        if settings.frpc_version.is_empty() {
            // 首次使用还没有选择过版本：不替用户自动下载默认版本，等用户在页面上挑。
            let message = "尚未选择 frpc 版本：请在「穿透服务」页选择并下载合适的版本".to_string();
            self.record_last_apply(false, message.clone()).await;
            return Err(message);
        }
        if let Err(message) = self.ensure_selected_installed(&settings.frpc_version).await {
            self.record_last_apply(false, message.clone()).await;
            db::log_event(
                &self.db,
                None,
                "error",
                &format!("应用 frpc 配置失败：{message}"),
                &format!("Failed to apply frpc config: {message}"),
            )
            .await;
            return Err(message);
        }
        if !self.bin.is_file() {
            let message = format!(
                "frpc {} 未安装或文件缺失：{}（请在「穿透服务」页重新选择或安装）",
                settings.frpc_version,
                self.bin.display()
            );
            self.record_last_apply(false, message.clone()).await;
            return Err(message);
        }
        if settings.frps_server_addr.is_empty() {
            let message = "尚未配置 frps 服务器地址（请先到「设置」填写）".to_string();
            self.record_last_apply(false, message.clone()).await;
            return Err(message);
        }
        // frpc 内置 admin API 端口（只监听 127.0.0.1，供热重载用）：首次为空时选一个空闲端口并持久化。
        if settings.frpc_admin_port == 0 {
            let port = pick_free_local_port();
            if let Err(err) =
                settings::set_value(&self.db, settings::KEY_FRPC_ADMIN_PORT, &port.to_string())
                    .await
            {
                warn!(%err, "保存 frpc admin 端口失败，本次仅在内存中使用");
            }
            settings.frpc_admin_port = port;
        }
        // 记录 token 供 frpc 日志/错误消息脱敏使用。
        *self.secret.lock().expect("secret 锁未被污染") = settings.frps_auth_token.clone();
        let domains = domains::list(&self.db)
            .await
            .map_err(|err| format!("读取域名失败：{err}"))?;
        let customs = custom_proxies::list(&self.db)
            .await
            .map_err(|err| format!("读取自定义代理失败：{err}"))?;
        let nginx_sites = crate::nginx::list_sites(&self.db)
            .await
            .map_err(|err| format!("读取 Nginx 站点失败：{err}"))?;
        let nginx_routes = crate::nginx::frpc_route_ports(&settings, &nginx_sites);
        let rendered = render_config_with_nginx(
            &settings,
            &domains,
            &customs,
            &nginx_routes,
            &self.config.data_dir,
        );
        let new_cert_hashes = cert_file_hashes(&domains, &self.config.data_dir);

        let temp = self.temp_path();
        let config_path = self.config_path();
        let backup_path = self.backup_path();

        if let Err(err) = write_config_file(&temp, rendered.toml.as_bytes()) {
            let message = format!("写入临时配置失败：{err}");
            return Err(self.fail_apply(message).await);
        }

        // 1. frpc verify
        let verify = Command::new(&self.bin)
            .arg("verify")
            .arg("-c")
            .arg(&temp)
            .output()
            .await;
        let verify_error = match verify {
            Ok(output) if output.status.success() => None,
            Ok(output) => Some(format!(
                "frpc verify 失败：{}",
                first_output_line(&output.stderr, &output.stdout)
                    .map(|line| redact_settings_secrets(&line, &settings))
                    .unwrap_or_else(|| format!("退出码 {:?}", output.status.code()))
            )),
            Err(err) => Some(format!("无法执行 frpc verify：{err}")),
        };
        if let Some(message) = verify_error {
            let _ = std::fs::remove_file(&temp);
            return Err(self.fail_apply(message).await);
        }

        // 2. 备份旧配置并原子替换（两者都含 frps token，权限 0600）
        let previous_config = std::fs::read_to_string(&config_path).ok();
        let had_previous = config_path.is_file();
        if had_previous && let Err(err) = copy_private_file(&config_path, &backup_path) {
            let _ = std::fs::remove_file(&temp);
            return Err(self.fail_apply(format!("备份 frpc.toml 失败：{err}")).await);
        }
        if let Err(err) = std::fs::rename(&temp, &config_path) {
            let _ = std::fs::remove_file(&temp);
            return Err(self.fail_apply(format!("替换 frpc.toml 失败：{err}")).await);
        }

        // 3. 代理/域名列表变化、而客户端通用配置与证书内容都没变（且 frpc 正在运行、二进制没切换）时，
        //    优先用 `frpc reload` 热重载，不重启进程、不断开已有连接。
        //    首次启动、通用配置变化、证书续签/上传、切换版本或热重载失败时仍走重启 + 回滚。
        let common_unchanged = previous_config
            .as_deref()
            .is_some_and(|old| common_section(old) == common_section(&rendered.toml));
        let can_reload = self.child.is_some()
            && self.running_bin.as_deref() == Some(self.bin.as_path())
            && cert_contents_unchanged(self.cert_hashes.as_ref(), &new_cert_hashes)
            && common_unchanged;
        if can_reload {
            match self.reload_running(&settings).await {
                Ok(()) => {
                    let message = apply_success_message(
                        "已应用配置并热重载 frpc",
                        rendered.proxy_count,
                        &rendered.skipped,
                    );
                    let message_en = apply_success_message_en(
                        "Applied config and hot-reloaded frpc",
                        rendered.proxy_count,
                        &rendered.skipped,
                    );
                    self.cert_hashes = Some(new_cert_hashes);
                    let result = self.record_last_apply(true, message.clone()).await;
                    db::log_event(
                        &self.db,
                        None,
                        "info",
                        &format!("frpc 配置已应用：{message}"),
                        &format!("frpc config applied: {message_en}"),
                    )
                    .await;
                    self.backoff = INITIAL_BACKOFF;
                    return Ok(result);
                }
                Err(err) => {
                    warn!(%err, "frpc 热重载失败，改为重启");
                    db::log_event(
                        &self.db,
                        None,
                        "warn",
                        &format!("frpc 热重载失败，改为重启：{err}"),
                        &format!("frpc hot reload failed, falling back to restart: {err}"),
                    )
                    .await;
                }
            }
        }

        // 4. 重启并观察
        self.stop_child().await;
        if let Err(err) = self.spawn_child().await {
            let message = self
                .rollback(had_previous, self.cert_hashes.clone(), err)
                .await;
            return Err(message);
        }
        if !self.observe.is_zero() {
            tokio::time::sleep(self.observe).await;
        }
        let exited = match self.child.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(Some(status)) => Some(status.code()),
                Ok(None) => None,
                Err(err) => {
                    warn!(%err, "查询 frpc 子进程状态失败");
                    None
                }
            },
            None => Some(None),
        };
        if let Some(code) = exited {
            self.child = None;
            self.sync_running();
            let code_text = code
                .map(|code| code.to_string())
                .unwrap_or_else(|| "未知".into());
            let reason = match self.stderr_tail_text() {
                Some(tail) => format!("frpc 启动后立即退出（退出码 {code_text}：{tail}）"),
                None => format!("frpc 启动后立即退出（退出码 {code_text}）"),
            };
            let message = self
                .rollback(had_previous, self.cert_hashes.clone(), reason)
                .await;
            return Err(message);
        }

        // 5. 成功
        self.cert_hashes = Some(new_cert_hashes);
        let message =
            apply_success_message("已应用并重启 frpc", rendered.proxy_count, &rendered.skipped);
        let message_en = apply_success_message_en(
            "Applied config and restarted frpc",
            rendered.proxy_count,
            &rendered.skipped,
        );
        let result = self.record_last_apply(true, message.clone()).await;
        db::log_event(
            &self.db,
            None,
            "info",
            &format!("frpc 配置已应用：{message}"),
            &format!("frpc config applied: {message_en}"),
        )
        .await;
        self.backoff = INITIAL_BACKOFF;
        Ok(result)
    }

    /// 用 `frpc reload -c <frpc.toml>` 通知运行中的 frpc 热重载代理配置（需要 webServer.* 已写入配置）。
    async fn reload_running(&self, settings: &Settings) -> Result<(), String> {
        let mut command = Command::new(&self.bin);
        command
            .arg("reload")
            .arg("-c")
            .arg(self.config_path())
            .stdin(Stdio::null());
        let output = tokio::time::timeout(RELOAD_TIMEOUT, command.output())
            .await
            .map_err(|_| "frpc reload 超时".to_string())?
            .map_err(|err| format!("无法执行 frpc reload：{err}"))?;
        if output.status.success() {
            return Ok(());
        }
        let detail = first_output_line(&output.stderr, &output.stdout)
            .map(|line| redact_settings_secrets(&line, settings))
            .unwrap_or_else(|| format!("退出码 {:?}", output.status.code()));
        Err(format!("frpc reload 失败：{detail}"))
    }

    /// 记录一次“没动现有进程”的失败（verify 失败等）。
    async fn fail_apply(&mut self, message: String) -> String {
        self.record_last_apply(false, message.clone()).await;
        db::log_event(
            &self.db,
            None,
            "error",
            &format!("应用 frpc 配置失败：{message}"),
            &format!("Failed to apply frpc config: {message}"),
        )
        .await;
        message
    }

    /// 新配置导致 frpc 起不来：恢复旧配置并重新拉起旧进程。
    async fn rollback(
        &mut self,
        had_previous: bool,
        previous_hashes: Option<BTreeMap<String, String>>,
        reason: String,
    ) -> String {
        self.stop_child().await;
        let config_path = self.config_path();
        let backup_path = self.backup_path();
        let mut message = reason;
        if had_previous {
            if let Err(err) = std::fs::copy(&backup_path, &config_path) {
                warn!(%err, "恢复 frpc.toml 备份失败");
                message = format!("{message}；且恢复备份失败：{err}");
            } else {
                match self.spawn_child().await {
                    Ok(()) => {
                        self.cert_hashes = previous_hashes;
                        message = format!("{message}；已回滚到上一份配置");
                    }
                    Err(err) => {
                        warn!(%err, "回滚后重启 frpc 失败");
                        message = format!("{message}；已恢复旧配置但重启 frpc 失败：{err}");
                    }
                }
            }
        } else {
            self.cert_hashes = None;
            let _ = std::fs::remove_file(&config_path);
            message = format!("{message}；没有可回滚的旧配置，已移除 frpc.toml");
        }
        self.record_last_apply(false, message.clone()).await;
        db::log_event(
            &self.db,
            None,
            "error",
            &format!("应用 frpc 配置失败：{message}"),
            &format!("Failed to apply frpc config: {message}"),
        )
        .await;
        message
    }

    async fn restart(&mut self) -> Result<(), String> {
        let settings = match Settings::load(&self.db, &self.config).await {
            Ok(settings) => settings,
            Err(err) => {
                let message = format!("读取设置失败：{err}");
                self.record_last_apply(false, message.clone()).await;
                return Err(message);
            }
        };
        self.set_bin(&settings.frpc_version);
        if settings.frpc_version.is_empty() {
            let message =
                "重启 frpc 失败：尚未选择 frpc 版本，请先在「穿透服务」页选择并下载".to_string();
            self.record_last_apply(false, message.clone()).await;
            return Err(message);
        }
        if let Err(err) = self.ensure_selected_installed(&settings.frpc_version).await {
            let message = format!("重启 frpc 失败：{err}");
            let message_en = format!("Failed to restart frpc: {err}");
            self.record_last_apply(false, message.clone()).await;
            db::log_event(&self.db, None, "error", &message, &message_en).await;
            return Err(err);
        }
        self.stop_child().await;
        match self.spawn_child().await {
            Ok(()) => {
                db::log_event(
                    &self.db,
                    None,
                    "info",
                    "手动重启 frpc 成功",
                    "Manually restarted frpc successfully",
                )
                .await;
                Ok(())
            }
            Err(err) => {
                let message = format!("重启 frpc 失败：{err}");
                let message_en = format!("Failed to restart frpc: {err}");
                self.record_last_apply(false, message.clone()).await;
                db::log_event(&self.db, None, "error", &message, &message_en).await;
                Err(message)
            }
        }
    }

    /// 运行中的 frpc 意外退出：记录并按退避计划重启。
    async fn on_child_exit(&mut self, status: std::io::Result<std::process::ExitStatus>) {
        let code = status.ok().and_then(|status| status.code());
        let exit = ExitInfo {
            code,
            at: db::now_iso(),
        };
        self.last_exit = Some(exit.clone());
        self.restarts += 1;
        {
            let mut snap = self.snapshot.write().expect("snapshot 锁未被污染");
            snap.running = false;
            snap.pid = None;
            snap.last_exit = Some(exit);
            snap.restarts = self.restarts;
        }
        if let Some(started) = self.started_at
            && started.elapsed() >= STABLE_RUN
        {
            self.backoff = INITIAL_BACKOFF;
        }
        self.running_bin = None;
        self.started_at = None;
        if !self.bin.is_file() {
            self.next_restart = None;
            return;
        }
        let delay = self.backoff;
        self.backoff = (self.backoff * 2).min(MAX_BACKOFF);
        self.next_restart = Some(Instant::now() + delay);
        let code_text = code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "未知".into());
        let code_text_en = code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "unknown".into());
        warn!(code = ?code, delay_ms = delay.as_millis() as u64, "frpc 意外退出，稍后重启");
        db::log_event(
            &self.db,
            None,
            "warn",
            &format!(
                "frpc 意外退出（退出码 {code_text}），{:.1} 秒后重启",
                delay.as_secs_f64()
            ),
            &format!(
                "frpc exited unexpectedly (exit code {code_text_en}), restarting in {:.1} seconds",
                delay.as_secs_f64()
            ),
        )
        .await;
    }
}

async fn wait_child(child: &mut Option<Child>) -> std::io::Result<std::process::ExitStatus> {
    child.as_mut().expect("仅在 child 存在时等待").wait().await
}

async fn sleep_until_opt(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)).await,
        None => std::future::pending().await,
    }
}

/// 同步读取 `frpc -v` 的版本号（只在启动 / 切换版本时调用）。
pub fn detect_version(bin: &Path) -> Option<String> {
    let output = std::process::Command::new(bin).arg("-v").output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let first = text.lines().next()?.trim().to_string();
    if first.is_empty() { None } else { Some(first) }
}

fn first_output_line(stderr: &[u8], stdout: &[u8]) -> Option<String> {
    for bytes in [stderr, stdout] {
        let text = String::from_utf8_lossy(bytes);
        if let Some(line) = text.lines().map(str::trim).find(|line| !line.is_empty()) {
            return Some(line.to_string());
        }
    }
    None
}

/// 把子进程输出转发到日志；stderr 额外保留最后几行用于失败诊断。
/// 每一行都会先把当前 frps token 替换成 `<redacted>`，避免子进程回显配置时泄露。
fn spawn_log_reader<R>(
    reader: R,
    is_stderr: bool,
    tail: Arc<StdMutex<VecDeque<String>>>,
    secret: Arc<StdMutex<String>>,
) where
    R: AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut lines = BufReader::new(reader).lines();
        loop {
            match lines.next_line().await {
                Ok(Some(raw_line)) => {
                    let token = secret.lock().expect("secret 锁未被污染").clone();
                    let line = redact_secret(&raw_line, &token);
                    if is_stderr {
                        warn!(target: "frpc", "{line}");
                        let mut tail = tail.lock().expect("stderr 缓冲锁未被污染");
                        if tail.len() >= STDERR_TAIL_LINES {
                            tail.pop_front();
                        }
                        tail.push_back(line);
                    } else {
                        info!(target: "frpc", "{line}");
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    debug!(%err, "读取 frpc 输出失败");
                    break;
                }
            }
        }
    });
}

/// 脱敏：把文本里出现的密钥替换成 `<redacted>`（空密钥原样返回）。
pub fn redact_secret(text: &str, secret: &str) -> String {
    if secret.is_empty() {
        text.to_string()
    } else {
        text.replace(secret, "<redacted>")
    }
}

/// 写入含 frps token 的配置文件：权限 0600（先写临时文件再 rename，由调用方完成替换）。
fn write_config_file(path: &Path, content: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(content)?;
    file.sync_all()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// 备份含 token 的配置（`frpc.toml.bak`），确保备份文件也是 0600。
fn copy_private_file(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::copy(from, to)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// `GET /api/frpc/config` 的响应：当前 `frpc.toml` 内容（token 圆整）或按设置+域名渲染的预览。
/// 由「域名管理」自动生成的受管代理（只读视图，穿透服务页按自定义代理样式展示）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ManagedProxyView {
    pub domain_id: i64,
    /// 实际写入 `frpc.toml` 的代理名（默认 `web-<id>` 或自定义名）。
    pub name: String,
    pub domain: String,
    pub custom_domains: Vec<String>,
    pub local_addr: String,
    pub host_header_rewrite: String,
    /// 是否经由内置 nginx 转发（启用 Nginx 且该域名有启用的 HTTP 站点）。
    pub via_nginx: bool,
    /// 域名是否启用。
    pub enabled: bool,
    /// 是否写入 `frpc.toml`（启用且证书文件存在）。
    pub in_config: bool,
    /// `active` 已写入配置；`disabled` 域名已停用；`missing_cert` 证书文件缺失。
    pub status: String,
    pub cert_source: String,
}

const MANAGED_ACTIVE: &str = "active";
const MANAGED_DISABLED: &str = "disabled";
const MANAGED_MISSING_CERT: &str = "missing_cert";

/// 按当前域名列表生成「域名管理自动生成的代理」视图（不使用 nginx 路由）。
pub fn managed_proxy_views(domains: &[DomainRow], data_dir: &Path) -> Vec<ManagedProxyView> {
    managed_proxy_views_with_nginx(domains, &HashMap::new(), data_dir)
}

/// 按当前域名列表生成「域名管理自动生成的代理」视图（与 `render_config_with_nginx` 的纳入规则一致）。
pub fn managed_proxy_views_with_nginx(
    domains: &[DomainRow],
    nginx_routes: &HashMap<String, u16>,
    data_dir: &Path,
) -> Vec<ManagedProxyView> {
    domains
        .iter()
        .map(|row| {
            let cert_dir = domains::cert_dir(data_dir, &row.domain);
            let has_cert =
                cert_dir.join("fullchain.pem").is_file() && cert_dir.join("privkey.pem").is_file();
            let enabled = row.enabled != 0;
            let status = if !enabled {
                MANAGED_DISABLED
            } else if !has_cert {
                MANAGED_MISSING_CERT
            } else {
                MANAGED_ACTIVE
            };
            let via_nginx = nginx_routes.get(&row.domain).copied();
            let local_addr = match via_nginx {
                Some(port) => format!("{NGINX_HTTP_BIND}:{port}"),
                None => row.local_addr.clone(),
            };
            let host_header_rewrite = match via_nginx {
                Some(_) => row.domain.clone(),
                None => row.host_header_rewrite.clone(),
            };
            ManagedProxyView {
                domain_id: row.id,
                name: domains::effective_proxy_name(row),
                domain: row.domain.clone(),
                custom_domains: proxy_custom_domains(row),
                local_addr,
                host_header_rewrite,
                via_nginx: via_nginx.is_some(),
                enabled,
                in_config: status == MANAGED_ACTIVE,
                status: status.to_string(),
                cert_source: if row.cert_source.is_empty() {
                    domains::CERT_SOURCE_ACME.to_string()
                } else {
                    row.cert_source.clone()
                },
            }
        })
        .collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct FrpcConfigView {
    pub path: String,
    pub exists: bool,
    /// `file` = 磁盘上的 `frpc.toml`；`preview` = 文件不存在，按当前设置与域名渲染的预览。
    pub source: String,
    /// `auth.token` 与 `webServer.password` 已脱敏为 `<redacted>`。
    pub content: String,
    pub token_redacted: bool,
    pub bytes: u64,
    pub modified_at: Option<String>,
    pub backup_exists: bool,
    pub backup_modified_at: Option<String>,
    /// 由「域名管理」自动生成的受管代理（只读展示）。
    pub managed_proxies: Vec<ManagedProxyView>,
}

fn file_meta(path: &Path) -> Option<(String, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let modified = meta.modified().ok()?;
    let at = chrono::DateTime::<chrono::Utc>::from(modified)
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    Some((at, meta.len()))
}

/// 把内容里所有 `auth.token = "..."` 与 `webServer.password = "..."` 行替换成 `<redacted>`
///（防止配置预览 / 编辑弹窗泄露 token 与 frpc admin 密码）。
fn mask_secret_lines(content: &str) -> String {
    let mut out = String::with_capacity(content.len());
    for line in content.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("auth.token") && trimmed.contains('=') {
            out.push_str("auth.token = \"<redacted>\"");
            if line.ends_with('\n') {
                out.push('\n');
            }
        } else if trimmed.starts_with("webServer.password") && trimmed.contains('=') {
            out.push_str("webServer.password = \"<redacted>\"");
            if line.ends_with('\n') {
                out.push('\n');
            }
        } else {
            out.push_str(line);
        }
    }
    out
}

/// 读取当前 `frpc.toml`（不存在则按当前设置与域名渲染预览），token 一律脱敏。
pub async fn config_view(
    config: &Config,
    pool: &sqlx::SqlitePool,
) -> Result<FrpcConfigView, String> {
    let settings = Settings::load(pool, config)
        .await
        .map_err(|err| format!("读取设置失败：{err}"))?;
    let rows = domains::list(pool)
        .await
        .map_err(|err| format!("读取域名失败：{err}"))?;
    let customs = custom_proxies::list(pool)
        .await
        .map_err(|err| format!("读取自定义代理失败：{err}"))?;
    let nginx_sites = crate::nginx::list_sites(pool)
        .await
        .map_err(|err| format!("读取 Nginx 站点失败：{err}"))?;
    let nginx_routes = crate::nginx::frpc_route_ports(&settings, &nginx_sites);
    let path = config.data_dir.join(FRPC_CONFIG_FILE);
    let backup_path = config.data_dir.join(FRPC_BACKUP_FILE);
    let (exists, raw) = match std::fs::read_to_string(&path) {
        Ok(text) => (true, text),
        Err(_) => (false, String::new()),
    };
    let (source, rendered) = if exists {
        ("file".to_string(), raw)
    } else {
        (
            "preview".to_string(),
            render_config_with_nginx(&settings, &rows, &customs, &nginx_routes, &config.data_dir)
                .toml,
        )
    };
    let token_redacted = rendered.contains("auth.token");
    let content = mask_secret_lines(&redact_settings_secrets(&rendered, &settings));
    let (modified_at, bytes) = if exists {
        match file_meta(&path) {
            Some((at, size)) => (Some(at), size),
            None => (None, content.len() as u64),
        }
    } else {
        (None, content.len() as u64)
    };
    let (backup_exists, backup_modified_at) = match file_meta(&backup_path) {
        Some((at, _)) => (true, Some(at)),
        None => (false, None),
    };
    let managed_proxies = managed_proxy_views_with_nginx(&rows, &nginx_routes, &config.data_dir);
    Ok(FrpcConfigView {
        path: path.display().to_string(),
        exists,
        source,
        content,
        token_redacted,
        bytes,
        modified_at,
        backup_exists,
        backup_modified_at,
        managed_proxies,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{SecondsFormat, Utc};

    fn settings() -> Settings {
        Settings {
            frps_server_addr: "frps.example.com".into(),
            frps_server_port: 7000,
            frps_auth_token: "secret-token".into(),
            frps_login_fail_exit: false,
            acme_email: String::new(),
            acme_staging: false,
            renew_days_before: 30,
            frpc_version: "0.68.0".into(),
            frpc_user: String::new(),
            frpc_transport: crate::settings::TransportSettings::default(),
            frpc_log_level: "info".into(),
            frpc_log_to: String::new(),
            frpc_log_max_days: 3,
            frpc_log_disable_print_color: false,
            frpc_admin_port: 17401,
            frpc_admin_password: "test-admin-password".into(),
            frpc_download_bases: vec!["https://github.com/fatedier/frp/releases/download".into()],
            frpc_releases_apis: vec!["https://api.github.com/repos/fatedier/frp/releases".into()],
            ali_key: None,
            ali_secret: None,
            tencent_secret_id: None,
            tencent_secret_key: None,
            check_interval_secs: crate::settings::DEFAULT_CHECK_INTERVAL_SECS,
            notify_webhook_url: String::new(),
            events_retention_days: crate::settings::DEFAULT_EVENTS_RETENTION_DAYS,
            nginx_enabled: false,
            nginx_http_port: crate::settings::DEFAULT_NGINX_HTTP_PORT,
            nginx_version: String::new(),
            nginx_download_bases: vec![
                crate::nginx_versions::DEFAULT_NGINX_DOWNLOAD_BASE.to_string(),
            ],
        }
    }

    fn row(id: i64, domain: &str) -> DomainRow {
        DomainRow {
            id,
            domain: domain.into(),
            extra_domains: "*.example.com, www.example.com".into(),
            proxy_name: String::new(),
            dns_provider: "aliyun".into(),
            local_addr: "127.0.0.1:8080".into(),
            host_header_rewrite: "app.internal".into(),
            enabled: 1,
            cert_source: "acme".into(),
            cert_not_after: None,
            last_renew_at: None,
            last_error: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn write_cert(data_dir: &Path, domain: &str) {
        let dir = domains::cert_dir(data_dir, domain);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("fullchain.pem"), "crt").unwrap();
        std::fs::write(dir.join("privkey.pem"), "key").unwrap();
    }

    #[test]
    fn managed_proxy_views_reflect_config_inclusion() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        write_cert(&data_dir, "app.example.com");
        write_cert(&data_dir, "disabled.example.com");

        let mut app = row(1, "app.example.com");
        app.proxy_name = "blog".into();
        let mut disabled = row(2, "disabled.example.com");
        disabled.enabled = 0;
        let mut no_cert = row(3, "nocert.example.com");
        no_cert.extra_domains = String::new();
        no_cert.host_header_rewrite = String::new();
        no_cert.cert_source = String::new();

        let views = managed_proxy_views(&[app, disabled, no_cert], &data_dir);
        assert_eq!(views.len(), 3);
        assert_eq!(views[0].domain_id, 1);
        assert_eq!(views[0].name, "blog");
        assert_eq!(views[0].domain, "app.example.com");
        assert_eq!(
            views[0].custom_domains,
            vec!["app.example.com", "*.example.com", "www.example.com"]
        );
        assert_eq!(views[0].local_addr, "127.0.0.1:8080");
        assert_eq!(views[0].host_header_rewrite, "app.internal");
        assert!(views[0].enabled && views[0].in_config);
        assert_eq!(views[0].status, "active");
        assert_eq!(views[0].cert_source, "acme");

        assert_eq!(views[1].status, "disabled");
        assert!(!views[1].enabled && !views[1].in_config);
        assert_eq!(views[1].name, "web-2");

        assert_eq!(views[2].status, "missing_cert");
        assert!(views[2].enabled && !views[2].in_config);
        assert_eq!(views[2].custom_domains, vec!["nocert.example.com"]);
        assert_eq!(views[2].cert_source, "acme");
    }

    #[test]
    fn render_config_golden() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        write_cert(&data_dir, "app.example.com");
        write_cert(&data_dir, "plain.example.com");
        write_cert(&data_dir, "disabled.example.com");

        let mut plain = row(2, "plain.example.com");
        plain.extra_domains = String::new();
        plain.host_header_rewrite = String::new();
        let mut disabled = row(3, "disabled.example.com");
        disabled.enabled = 0;
        let mut no_cert = row(4, "nocert.example.com");
        no_cert.extra_domains = String::new();

        let domains = vec![row(1, "app.example.com"), plain, disabled, no_cert];
        let rendered = render_config(&settings(), &domains, &[], &data_dir);

        let expected = format!(
            r#"# 本文件由 FrpCert 自动生成；推荐在「穿透服务」页修改，也可在 frpc.toml 弹窗中编辑后解析回设置。

serverAddr = "frps.example.com"
serverPort = 7000
loginFailExit = false

auth.method = "token"
auth.token = "secret-token"

webServer.addr = "127.0.0.1"
webServer.port = 17401
webServer.user = "frpcert"
webServer.password = "test-admin-password"

[[proxies]]
name = "web-1"
type = "https"
customDomains = ["app.example.com", "*.example.com", "www.example.com"]

[proxies.plugin]
type = "https2http"
localAddr = "127.0.0.1:8080"
crtPath = "{data}/certs/app.example.com/fullchain.pem"
keyPath = "{data}/certs/app.example.com/privkey.pem"
hostHeaderRewrite = "app.internal"
requestHeaders.set.x-from-where = "frp"

[[proxies]]
name = "web-2"
type = "https"
customDomains = ["plain.example.com"]

[proxies.plugin]
type = "https2http"
localAddr = "127.0.0.1:8080"
crtPath = "{data}/certs/plain.example.com/fullchain.pem"
keyPath = "{data}/certs/plain.example.com/privkey.pem"
requestHeaders.set.x-from-where = "frp"
"#,
            data = data_dir.display()
        );
        assert_eq!(rendered.toml, expected);
        assert_eq!(rendered.proxy_count, 2);
        assert_eq!(
            rendered.skipped,
            vec![SkippedProxy {
                domain: "nocert.example.com".into(),
                reason: "证书文件不存在".into(),
            }]
        );
    }

    #[test]
    fn render_config_uses_custom_proxy_name() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path();
        write_cert(data_dir, "blog.example.com");
        let mut blog = row(1, "blog.example.com");
        blog.proxy_name = "blog".into();
        let rendered = render_config(&settings(), &[blog], &[], data_dir);
        assert!(
            rendered.toml.contains("name = \"blog\"\n"),
            "{}",
            rendered.toml
        );
        assert!(
            !rendered.toml.contains("name = \"web-1\""),
            "{}",
            rendered.toml
        );
    }

    #[test]
    fn render_config_escapes_special_characters() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path();
        write_cert(data_dir, "app.example.com");
        let mut s = settings();
        s.frps_auth_token = "a\"b\\c\nd\te".into();
        s.frps_login_fail_exit = true;
        let rendered = render_config(&s, &[row(1, "app.example.com")], &[], data_dir);
        assert!(
            rendered
                .toml
                .contains("auth.token = \"a\\\"b\\\\c\\nd\\te\"")
        );
        assert!(rendered.toml.contains("loginFailExit = true"));
        assert_eq!(toml_string("a\u{1}b"), "\"a\\u0001b\"");
    }

    #[test]
    fn render_config_with_no_domains_is_still_valid() {
        let rendered = render_config(&settings(), &[], &[], Path::new("/data"));
        assert_eq!(rendered.proxy_count, 0);
        assert!(!rendered.toml.contains("[[proxies]]"));
        assert!(rendered.toml.contains("serverAddr = \"frps.example.com\""));
        // admin API 只监听回环地址（供热重载），不暴露到外网
        assert!(rendered.toml.contains("webServer.addr = \"127.0.0.1\""));
        assert!(rendered.toml.contains("webServer.port = 17401"));
        // 默认值不写进配置：保持文件简洁，也方便反向解析时用默认值补齐
        assert!(!rendered.toml.contains("transport."));
        assert!(!rendered.toml.contains("log.level"));
        assert!(
            !rendered.toml.lines().any(|line| line.starts_with("user =")),
            "{}",
            rendered.toml
        );
    }

    #[test]
    fn render_config_includes_extended_client_options() {
        let mut s = settings();
        s.frpc_user = "team-a".into();
        s.frpc_transport = crate::settings::TransportSettings {
            protocol: "quic".into(),
            pool_count: 4,
            tcp_mux: false,
            heartbeat_interval: 15,
            heartbeat_timeout: 45,
            tls_enable: false,
        };
        s.frpc_log_level = "debug".into();
        s.frpc_log_to = "log/frpc.log".into();
        s.frpc_log_max_days = 7;
        s.frpc_log_disable_print_color = true;
        let rendered = render_config(&s, &[], &[], Path::new("/data"));
        let toml = rendered.toml;
        assert!(toml.contains("user = \"team-a\"\n"), "{toml}");
        assert!(toml.contains("transport.protocol = \"quic\"\n"), "{toml}");
        assert!(toml.contains("transport.poolCount = 4\n"), "{toml}");
        assert!(toml.contains("transport.tcpMux = false\n"), "{toml}");
        assert!(
            toml.contains("transport.heartbeatInterval = 15\n"),
            "{toml}"
        );
        assert!(toml.contains("transport.heartbeatTimeout = 45\n"), "{toml}");
        assert!(toml.contains("transport.tls.enable = false\n"), "{toml}");
        assert!(toml.contains("log.level = \"debug\"\n"), "{toml}");
        assert!(toml.contains("log.to = \"log/frpc.log\"\n"), "{toml}");
        assert!(toml.contains("log.maxDays = 7\n"), "{toml}");
        assert!(toml.contains("log.disablePrintColor = true\n"), "{toml}");
        let parsed: toml::Table = toml::from_str(&toml).unwrap();
        assert_eq!(parsed["user"].as_str(), Some("team-a"));
        assert_eq!(parsed["transport"]["protocol"].as_str(), Some("quic"));
        assert_eq!(parsed["log"]["level"].as_str(), Some("debug"));
        assert_eq!(parsed["log"]["to"].as_str(), Some("log/frpc.log"));
        assert_eq!(parsed["log"]["maxDays"].as_integer(), Some(7));
        assert_eq!(parsed["log"]["disablePrintColor"].as_bool(), Some(true));
    }

    #[test]
    fn render_config_appends_enabled_custom_proxies() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path();
        write_cert(data_dir, "app.example.com");
        let customs = vec![
            CustomProxy {
                id: 1,
                name: "minecraft".into(),
                enabled: 1,
                content: "## 我的世界\n[[proxies]]\nname = \"minecraft\"\ntype = \"tcp\"\nlocalIP = \"127.0.0.1\"\nlocalPort = 25565\nremotePort = 25565\n".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
            },
            CustomProxy {
                id: 2,
                name: "paused".into(),
                enabled: 0,
                content: "[[proxies]]\nname = \"paused\"\ntype = \"tcp\"\nlocalPort = 22\nremotePort = 2222\n".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
                updated_at: "2026-01-01T00:00:00Z".into(),
            },
        ];
        let rendered = render_config(
            &settings(),
            &[row(1, "app.example.com")],
            &customs,
            data_dir,
        );
        assert_eq!(rendered.proxy_count, 2, "1 个受管 + 1 个启用中的自定义代理");
        assert!(
            rendered.toml.contains("name = \"minecraft\""),
            "{}",
            rendered.toml
        );
        assert!(rendered.toml.contains("## 我的世界"), "{}", rendered.toml);
        assert!(
            !rendered.toml.contains("name = \"paused\""),
            "{}",
            rendered.toml
        );
        // 合成后的配置必须是合法 TOML，且 proxies 数组有 2 项
        let parsed: toml::Table = toml::from_str(&rendered.toml).unwrap();
        assert_eq!(parsed["proxies"].as_array().unwrap().len(), 2);
        assert!(rendered.toml.find("web-1").unwrap() < rendered.toml.find("minecraft").unwrap());
    }

    #[test]
    fn skipped_lists_only_enabled_domains_without_certs() {
        let dir = tempfile::tempdir().unwrap();
        let mut disabled = row(2, "disabled.example.com");
        disabled.enabled = 0;
        let rendered = render_config(
            &settings(),
            &[disabled, row(3, "missing.example.com")],
            &[],
            dir.path(),
        );
        assert_eq!(rendered.proxy_count, 0);
        assert_eq!(rendered.skipped.len(), 1);
        assert_eq!(rendered.skipped[0].domain, "missing.example.com");
    }

    #[test]
    fn mask_secret_lines_hides_token_and_admin_password() {
        let raw = "auth.token = \"tok-123\"\nwebServer.password = \"admin-password\"\nserverPort = 7000\n";
        let masked = mask_secret_lines(raw);
        assert!(!masked.contains("tok-123"), "{masked}");
        assert!(!masked.contains("admin-password"), "{masked}");
        assert!(masked.contains("auth.token = \"<redacted>\""));
        assert!(masked.contains("webServer.password = \"<redacted>\""));
        assert!(masked.contains("serverPort = 7000"));
    }

    #[test]
    fn common_section_stops_at_first_proxies_block() {
        let a = "serverAddr = \"a\"\n[[proxies]]\nname = \"x\"\n";
        let b = "serverAddr = \"a\"\n\n[[proxies]]\nname = \"y\"\n";
        assert_eq!(common_section(a), "serverAddr = \"a\"");
        assert_eq!(common_section(a), common_section(b));
        let c = "serverAddr = \"b\"\n[[proxies]]\nname = \"x\"\n";
        assert_ne!(common_section(a), common_section(c));
    }

    #[test]
    fn redact_secret_masks_token_occurrences() {
        assert_eq!(redact_secret("plain line", "token"), "plain line");
        assert_eq!(redact_secret("plain line", ""), "plain line");
        assert_eq!(
            redact_secret("auth.token = \"secret-token\" failed", "secret-token"),
            "auth.token = \"<redacted>\" failed"
        );
    }

    #[test]
    fn apply_result_serializes() {
        let result = ApplyResult {
            ok: true,
            at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
            message: "ok".into(),
        };
        let json = serde_json::to_value(&result).unwrap();
        assert_eq!(json["ok"], true);
        assert!(json["message"].is_string());
    }
}
