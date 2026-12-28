//! FrpCert 入口：
//!
//! - `frpcert` / `frpcert serve`：启动管理面板与 API（默认）
//! - `frpcert hash-password`：从标准输入读密码，输出带 `{argon2}` 前缀的 argon2 哈希（写入 `ADMIN_PASSWORD`）
//! - `frpcert healthcheck`：请求本机 `/api/healthz`，用于容器健康检查

use std::io::BufRead;
use std::time::Duration;

use anyhow::Context;
use clap::{Parser, Subcommand};
use frpcert::api::{self, AppState};
use frpcert::config::Config;
use frpcert::db;
use tracing_subscriber::EnvFilter;

#[derive(Parser)]
#[command(
    name = "frpcert",
    version,
    about = "给 frpc 用的域名、证书与 HTTPS 代理管理面板"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// 启动管理面板（默认）
    Serve,
    /// 从标准输入读取密码，输出带 {argon2} 前缀的 argon2 哈希（用作 ADMIN_PASSWORD）
    HashPassword,
    /// 请求本机 /api/healthz，用于容器健康检查
    Healthcheck,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    frpcert::init_crypto();

    match Cli::parse().command.unwrap_or(Command::Serve) {
        Command::HashPassword => hash_password_command(),
        Command::Healthcheck => healthcheck_command().await,
        Command::Serve => serve_command().await,
    }
}

fn hash_password_command() -> anyhow::Result<()> {
    let mut password = String::new();
    std::io::stdin().lock().read_line(&mut password)?;
    let password = password.trim_end_matches(['\r', '\n']);
    if password.is_empty() {
        anyhow::bail!(
            "密码为空。请通过标准输入传入，例如：read -s \"?密码: \" PW && printf %s \"$PW\" | frpcert hash-password"
        );
    }
    let hash = frpcert::auth::hash_password(password).map_err(|err| anyhow::anyhow!(err))?;
    println!("{}{hash}", frpcert::auth::PASSWORD_PREFIX_ARGON2);
    Ok(())
}

async fn healthcheck_command() -> anyhow::Result<()> {
    let url = std::env::var("HEALTHCHECK_URL").unwrap_or_else(|_| default_health_url());
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()?;
    let response = client
        .get(&url)
        .send()
        .await
        .with_context(|| format!("请求 {url} 失败"))?;
    if !response.status().is_success() {
        anyhow::bail!("{url} 返回 HTTP {}", response.status());
    }
    println!("ok");
    Ok(())
}

fn default_health_url() -> String {
    let listen = std::env::var("LISTEN_ADDR").unwrap_or_else(|_| "0.0.0.0:8090".to_string());
    let port = listen
        .rsplit_once(':')
        .map(|(_, port)| port.to_string())
        .unwrap_or_else(|| "8090".to_string());
    format!("http://127.0.0.1:{port}/api/healthz")
}

async fn serve_command() -> anyhow::Result<()> {
    if std::env::var("ADMIN_PASSWORD_HASH")
        .is_ok_and(|value| !value.trim().is_empty())
    {
        tracing::warn!(
            "ADMIN_PASSWORD_HASH 已移除并被忽略：请把哈希填到 ADMIN_PASSWORD，并在前面加 {{argon2}} 前缀（如 ADMIN_PASSWORD='{{argon2}}$argon2id$...'）"
        );
    }
    let config = Config::from_env()?;
    let pool = db::open(&config.data_dir).await?;
    let state = AppState::new(config.clone(), pool.clone())?;
    // 载入系统设置里的云平台凭证（优先）并据此初始化签发 / 同步客户端；凭证缺失只告警不阻断启动
    let settings = frpcert::settings::Settings::load(&pool, &config).await?;
    state.apply_cloud_settings(&settings);
    // 启动时按数据库里的站点配置应用一次 nginx（未启用或未安装 nginx 时只记录状态）
    if let Err(err) = state.nginx.apply().await {
        tracing::info!(%err, "启动时应用 nginx 配置未成功");
    }
    // 启动时按数据库里的域名/设置应用一次 frpc 配置（未安装 frpc 或未配置 frps 时只记录状态）
    if let Err(err) = state.frpc.apply().await {
        tracing::info!(%err, "启动时应用 frpc 配置未成功");
    }
    // 证书调度器：启动 5 秒后检查一次，之后按系统设置里的检查间隔运行（默认 12h）
    state.certs.spawn_scheduler(Duration::from_secs(5));
    // Webhook 通知轮询（10s 一次）与过期事件清理（启动时一次，之后每 6h）
    state.notifier.clone().spawn();
    frpcert::notify::spawn_retention_task(pool.clone(), std::sync::Arc::new(config.clone()));
    let app = api::router(state.clone());

    let listener = tokio::net::TcpListener::bind(&config.listen_addr)
        .await
        .with_context(|| format!("无法监听 {}", config.listen_addr))?;
    tracing::info!(
        addr = %listener.local_addr()?,
        base_path = %config.base_path,
        data_dir = %config.data_dir.display(),
        version = env!("CARGO_PKG_VERSION"),
        "FrpCert 管理页已启动"
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    tracing::info!("FrpCert 已停止");
    // 优雅停止 frpc / nginx 子进程后再关数据库
    state.frpc.shutdown().await;
    state.nginx.shutdown().await;
    pool.close().await;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(err) => {
                tracing::warn!(%err, "无法监听 SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => tracing::info!("收到 Ctrl-C，开始优雅退出"),
        _ = terminate => tracing::info!("收到 SIGTERM，开始优雅退出"),
    }
}
