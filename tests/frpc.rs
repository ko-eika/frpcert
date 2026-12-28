//! frpc 配置应用 / 守护的行为测试：用假 frpc 脚本替身，不依赖真实 frpc 二进制。

#![cfg(unix)]

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use frpcert::config::Config;
use frpcert::db::{self, Db};
use frpcert::domains::{self, ValidatedDomain};
use frpcert::frpc::{FRPC_BACKUP_FILE, FRPC_CONFIG_FILE, FrpcManager};
use frpcert::settings::Settings;

const SECRET: &str = "0123456789abcdef0123456789abcdef";
/// 应用后观察子进程的时间（测试里调短，加快回滚判定）。
const OBSERVE: Duration = Duration::from_millis(300);

/// 把一个假 frpc 脚本装进托管目录 `<DATA_DIR>/frpc/versions/<version>/frpc`。
fn fake_frpc(data_dir: &Path, version: &str) -> PathBuf {
    let dir = data_dir.join("frpc").join("versions").join(version);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("frpc");
    let script = format!(
        r#"#!/bin/sh
if [ "$1" = "-v" ] || [ "$1" = "--version" ]; then echo "{version}"; exit 0; fi
if [ "$1" = "verify" ]; then
  if grep -q "TRIGGER_VERIFY_FAIL" "$3"; then echo "verify failed: $(grep auth.token "$3" | head -1)" >&2; exit 1; fi
  echo "verify ok"
  exit 0
fi
if [ "$1" = "reload" ]; then
  if grep -q "TRIGGER_RELOAD_FAIL" "$3"; then echo "reload failed" >&2; exit 1; fi
  echo "reload success"
  exit 0
fi
if [ "$1" = "-c" ]; then
  if grep -q "TRIGGER_CRASH" "$2"; then echo "fatal: crash on start $(grep auth.token "$2" | head -1)" >&2; exit 1; fi
  trap 'exit 0' TERM INT
  while true; do sleep 0.1; done
fi
exit 2
"#
    );
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn config_for(data_dir: &Path) -> Config {
    let data = data_dir.to_str().unwrap().to_string();
    let map: HashMap<&str, &str> = [
        ("DATA_DIR", data.as_str()),
        ("ADMIN_PASSWORD", "pw"),
        ("SESSION_SECRET", SECRET),
    ]
    .into_iter()
    .collect();
    Config::from_lookup(|key| map.get(key).map(|value| value.to_string())).unwrap()
}

fn write_cert(data_dir: &Path, domain: &str) {
    let dir = domains::cert_dir(data_dir, domain);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("fullchain.pem"), "cert").unwrap();
    std::fs::write(dir.join("privkey.pem"), "key").unwrap();
}

struct Fixture {
    _dir: tempfile::TempDir,
    manager: FrpcManager,
    pool: Db,
    config: Config,
    data_dir: PathBuf,
}

impl Fixture {
    async fn new(with_cert: bool) -> Self {
        Self::with_token(with_cert, "good-token").await
    }

    async fn with_token(with_cert: bool, token: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        fake_frpc(&data_dir, "0.68.0");
        let config = config_for(&data_dir);
        let pool = db::open(&data_dir).await.unwrap();
        let mut settings = Settings::load(&pool, &config).await.unwrap();
        // 测试里显式选定 0.68.0，并把下载源指向不可达地址（缺版本自动安装时立刻失败，不访问真实 GitHub）
        settings.frpc_version = "0.68.0".into();
        settings.frpc_download_bases = vec!["http://127.0.0.1:1".into()];
        settings.frps_server_addr = "frps.example.com".into();
        settings.frps_server_port = 7000;
        settings.frps_auth_token = token.into();
        settings.save(&pool).await.unwrap();
        let domain = ValidatedDomain::new(
            "app.example.com",
            "*.example.com",
            "127.0.0.1:8080",
            "",
            true,
        )
        .unwrap();
        domains::insert(&pool, &domain).await.unwrap();
        if with_cert {
            write_cert(&data_dir, "app.example.com");
        }
        let manager = FrpcManager::start_with_observe(&config, pool.clone(), OBSERVE);
        Self {
            _dir: dir,
            manager,
            pool,
            config,
            data_dir,
        }
    }

    fn config_path(&self) -> PathBuf {
        self.data_dir.join(FRPC_CONFIG_FILE)
    }

    fn backup_path(&self) -> PathBuf {
        self.data_dir.join(FRPC_BACKUP_FILE)
    }

    async fn set_token(&self, token: &str) {
        sqlx::query("UPDATE settings SET value = ? WHERE key = 'frps.auth_token'")
            .bind(token)
            .execute(&self.pool)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn apply_writes_config_starts_frpc_and_creates_backup() {
    let fx = Fixture::new(true).await;
    let status = fx.manager.status();
    assert!(status.installed);
    assert_eq!(status.version.as_deref(), Some("0.68.0"));
    assert!(!status.running);

    let result = fx.manager.apply().await.unwrap();
    assert!(result.ok, "{}", result.message);
    assert!(result.message.contains("1 个代理"), "{}", result.message);

    let toml = std::fs::read_to_string(fx.config_path()).unwrap();
    assert!(toml.contains("serverAddr = \"frps.example.com\""));
    assert!(toml.contains("auth.token = \"good-token\""));
    assert!(toml.contains("name = \"web-1\""));
    assert!(toml.contains("customDomains = [\"app.example.com\", \"*.example.com\"]"));
    assert!(toml.contains(&format!(
        "crtPath = \"{}/certs/app.example.com/fullchain.pem\"",
        fx.data_dir.display()
    )));

    let status = fx.manager.status();
    assert!(status.running);
    assert!(status.pid.is_some());
    assert!(status.last_apply.as_ref().unwrap().ok);
    assert!(!fx.backup_path().exists(), "首次应用没有旧配置可备份");

    // 再应用一次：这次会生成 .bak
    let result = fx.manager.apply().await.unwrap();
    assert!(result.ok);
    assert!(fx.backup_path().is_file());
    assert!(fx.manager.status().running);

    // 配置与备份都含 frps token，权限必须是 0600
    let mode = std::fs::metadata(fx.config_path())
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "frpc.toml 含 token，应为 0600");
    let bak_mode = std::fs::metadata(fx.backup_path())
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(bak_mode, 0o600, "frpc.toml.bak 含 token，应为 0600");

    fx.manager.shutdown().await;
    assert!(!fx.manager.status().running);
}

#[tokio::test]
async fn last_apply_is_persisted_across_manager_restart() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    fake_frpc(&data_dir, "0.68.0");
    let config = config_for(&data_dir);
    let pool = db::open(&data_dir).await.unwrap();
    let mut settings = Settings::load(&pool, &config).await.unwrap();
    settings.frpc_version = "0.68.0".into();
    settings.frpc_download_bases = vec!["http://127.0.0.1:1".into()];
    settings.frps_server_addr = "frps.example.com".into();
    settings.frps_auth_token = "tok".into();
    settings.save(&pool).await.unwrap();

    let manager = FrpcManager::start_with_observe(&config, pool.clone(), OBSERVE);
    let result = manager.apply().await.unwrap();
    assert!(result.ok);
    manager.shutdown().await;

    // 新实例模拟进程重启：应从数据库恢复最近一次应用结果
    let manager2 = FrpcManager::start_with_observe(&config, pool.clone(), OBSERVE);
    let mut restored = None;
    for _ in 0..50 {
        if let Some(last) = manager2.status().last_apply {
            restored = Some(last);
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let restored = restored.expect("重启后应恢复最近应用结果");
    assert_eq!(restored.ok, result.ok);
    assert_eq!(restored.at, result.at);
    assert_eq!(restored.message, result.message);
    manager2.shutdown().await;
}

#[tokio::test]
async fn verify_failure_leaves_existing_config_and_process_untouched() {
    let fx = Fixture::new(true).await;
    fx.manager.apply().await.unwrap();
    let before = std::fs::read_to_string(fx.config_path()).unwrap();
    let pid_before = fx.manager.status().pid;
    assert!(pid_before.is_some());

    fx.set_token("x-TRIGGER_VERIFY_FAIL").await;
    let err = fx.manager.apply().await.unwrap_err();
    assert!(err.contains("verify failed"), "err = {err}");
    // frpc 回显了配置行，token 必须被脱敏
    assert!(!err.contains("x-TRIGGER_VERIFY_FAIL"), "token 泄露: {err}");
    assert!(err.contains("<redacted>"), "err = {err}");

    assert_eq!(
        std::fs::read_to_string(fx.config_path()).unwrap(),
        before,
        "verify 失败不应改动现有配置"
    );
    let status = fx.manager.status();
    assert!(status.running, "旧 frpc 应继续运行");
    assert_eq!(status.pid, pid_before, "旧进程不应被重启");
    let last = status.last_apply.unwrap();
    assert!(!last.ok);
    assert!(last.message.contains("verify failed"));
    assert!(
        !fx.data_dir.join("frpc.toml.tmp").exists(),
        "临时文件应被清理"
    );

    fx.manager.shutdown().await;
}

#[tokio::test]
async fn crash_on_start_rolls_back_to_previous_config() {
    let fx = Fixture::new(true).await;
    fx.manager.apply().await.unwrap();
    let good = std::fs::read_to_string(fx.config_path()).unwrap();
    assert!(good.contains("good-token"));
    let pid_before = fx.manager.status().pid;

    fx.set_token("x-TRIGGER_CRASH").await;
    let err = fx.manager.apply().await.unwrap_err();
    assert!(err.contains("立即退出"), "err = {err}");
    assert!(err.contains("已回滚到上一份配置"), "err = {err}");

    // 配置恢复成旧的，旧配置重新拉起
    let restored = std::fs::read_to_string(fx.config_path()).unwrap();
    assert_eq!(restored, good);
    let status = fx.manager.status();
    assert!(status.running, "回滚后 frpc 应重新运行");
    assert_ne!(status.pid, pid_before);
    let last = status.last_apply.unwrap();
    assert!(!last.ok);
    assert!(last.message.contains("已回滚"), "{}", last.message);
    // stderr 的报错信息被带进错误消息，且其中的 token 被脱敏
    assert!(last.message.contains("crash on start"), "{}", last.message);
    assert!(
        !last.message.contains("x-TRIGGER_CRASH"),
        "token 泄露: {}",
        last.message
    );
    assert!(last.message.contains("<redacted>"), "{}", last.message);

    // 事件里有 error 级别的回滚记录
    let events: Vec<(String, String)> =
        sqlx::query_as("SELECT level, message FROM events WHERE level = 'error' ORDER BY id DESC")
            .fetch_all(&fx.pool)
            .await
            .unwrap();
    assert!(
        events
            .iter()
            .any(|(_, message)| message.contains("已回滚到上一份配置"))
    );

    fx.manager.shutdown().await;
}

#[tokio::test]
async fn crash_without_previous_config_removes_generated_file() {
    let fx = Fixture::with_token(true, "x-TRIGGER_CRASH").await;
    let err = fx.manager.apply().await.unwrap_err();
    assert!(err.contains("没有可回滚的旧配置"), "err = {err}");
    assert!(
        !fx.config_path().exists(),
        "没有旧配置时应移除新生成的 frpc.toml"
    );
    let status = fx.manager.status();
    assert!(!status.running);
    assert!(!status.last_apply.unwrap().ok);
    fx.manager.shutdown().await;
}

#[tokio::test]
async fn supervisor_restarts_unexpectedly_exited_child() {
    let fx = Fixture::new(true).await;
    fx.manager.apply().await.unwrap();
    let pid_before = fx.manager.status().pid.unwrap();

    // 直接杀掉 frpc 模拟崩溃
    unsafe {
        libc::kill(pid_before as i32, libc::SIGKILL);
    }

    // 等守护任务按退避重启（初始 500ms）
    let mut restarted = false;
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let status = fx.manager.status();
        if status.running && status.pid.is_some_and(|pid| pid != pid_before) {
            restarted = true;
            break;
        }
    }
    assert!(
        restarted,
        "frpc 崩溃后应被自动重启，status = {:?}",
        fx.manager.status()
    );
    let status = fx.manager.status();
    assert!(status.last_exit.is_some());
    assert!(status.restarts >= 1);

    fx.manager.shutdown().await;
}

#[tokio::test]
async fn missing_binary_is_reported_not_crashed() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let config = config_for(&data_dir);
    let pool = db::open(&data_dir).await.unwrap();
    let manager = FrpcManager::start_with_observe(&config, pool.clone(), OBSERVE);
    // 等待守护任务读取设置：首次尚未选择版本
    for _ in 0..100 {
        if manager.status().selected_version.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let status = manager.status();
    assert!(!status.installed);
    assert!(!status.running);
    assert_eq!(status.selected_version, "");
    assert!(status.message.contains("尚未选择"), "{}", status.message);
    // 未选择版本时不会替用户自动下载：明确提示去页面选择
    let err = manager.apply().await.unwrap_err();
    assert!(err.contains("尚未选择 frpc 版本"), "err = {err}");
    // 选定版本后（下载源不可达）才会尝试自动安装并明确报错
    let mut settings = Settings::load(&pool, &config).await.unwrap();
    settings.frpc_version = "0.68.0".into();
    settings.frpc_download_bases = vec!["http://127.0.0.1:1".into()];
    settings.save(&pool).await.unwrap();
    let err = manager.apply().await.unwrap_err();
    assert!(err.contains("自动安装 frpc 0.68.0 失败"), "err = {err}");
    let status = manager.status();
    assert!(!status.installed);
    assert!(status.last_apply.as_ref().is_some_and(|apply| !apply.ok));
    manager.shutdown().await;
}

#[tokio::test]
async fn apply_without_frps_address_fails_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    fake_frpc(&data_dir, "0.68.0");
    let config = config_for(&data_dir);
    let pool = db::open(&data_dir).await.unwrap();
    let mut settings = Settings::load(&pool, &config).await.unwrap();
    settings.frpc_version = "0.68.0".into();
    settings.frpc_download_bases = vec!["http://127.0.0.1:1".into()];
    settings.save(&pool).await.unwrap();
    let manager = FrpcManager::start_with_observe(&config, pool.clone(), OBSERVE);
    let err = manager.apply().await.unwrap_err();
    assert!(err.contains("尚未配置 frps 服务器地址"), "err = {err}");
    assert!(!data_dir.join(FRPC_CONFIG_FILE).exists());
    assert!(!manager.status().running);
    manager.shutdown().await;
}

#[tokio::test]
async fn switching_managed_version_uses_that_binary_and_missing_version_does_not_fall_back() {
    let fx = Fixture::new(true).await;
    fx.manager.apply().await.unwrap();
    assert_eq!(fx.manager.status().version.as_deref(), Some("0.68.0"));
    let pid_default = fx.manager.status().pid.unwrap();
    let default_bin = fx.manager.status().bin.clone();
    assert!(
        default_bin.ends_with("frpc/versions/0.68.0/frpc"),
        "{default_bin}"
    );

    // 安装一个托管版本 0.61.2（假 frpc，-v 报 0.61.2）
    fake_frpc(&fx.data_dir, "0.61.2");

    // 选中 0.61.2 并 apply
    let mut settings = Settings::load(&fx.pool, &fx.config).await.unwrap();
    settings.frpc_version = "0.61.2".into();
    settings.save(&fx.pool).await.unwrap();
    let result = fx.manager.apply().await.unwrap();
    assert!(result.ok, "{}", result.message);
    let status = fx.manager.status();
    assert_eq!(status.selected_version, "0.61.2");
    assert_eq!(status.version.as_deref(), Some("0.61.2"));
    assert!(
        status.bin.ends_with("frpc/versions/0.61.2/frpc"),
        "{}",
        status.bin
    );
    assert_ne!(status.bin, default_bin);
    assert!(status.running);
    assert_ne!(status.pid, Some(pid_default));

    // 重启管理器（模拟进程重启）：应恢复选中版本并用 0.61.2 启动
    fx.manager.shutdown().await;
    let manager2 = FrpcManager::start_with_observe(&fx.config, fx.pool.clone(), OBSERVE);
    let mut restored = None;
    for _ in 0..50 {
        let status = manager2.status();
        if status.selected_version == "0.61.2" && status.version.as_deref() == Some("0.61.2") {
            restored = Some(status);
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let restored = restored.expect("重启后应恢复选中的托管版本");
    assert!(
        restored.bin.ends_with("frpc/versions/0.61.2/frpc"),
        "{}",
        restored.bin
    );
    let result = manager2.apply().await.unwrap();
    assert!(result.ok, "{}", result.message);
    assert!(manager2.status().running);

    // 选中的版本缺失：apply 会尝试自动下载安装；下载源不可达时报明确错误，不会悄悄换版本
    settings.frpc_version = "0.63.0".into();
    settings.save(&fx.pool).await.unwrap();
    let err = manager2.apply().await.unwrap_err();
    assert!(err.contains("自动安装 frpc 0.63.0 失败"), "err = {err}");
    assert!(err.contains("0.63.0"), "err = {err}");
    let status = manager2.status();
    assert_eq!(status.selected_version, "0.63.0");
    assert!(!status.installed);
    assert!(status.message.contains("尚未安装"), "{}", status.message);
    assert!(status.last_apply.as_ref().is_some_and(|a| !a.ok));
    assert!(!fx.data_dir.join("frpc/versions/0.63.0/frpc").exists());
    manager2.shutdown().await;
}

#[tokio::test]
async fn skipped_domains_are_reported_when_certs_missing() {
    let fx = Fixture::new(false).await; // 不写证书文件
    let result = fx.manager.apply().await.unwrap();
    assert!(result.ok);
    assert!(result.message.contains("0 个代理"), "{}", result.message);
    assert!(
        result.message.contains("app.example.com"),
        "{}",
        result.message
    );
    let toml = std::fs::read_to_string(fx.config_path()).unwrap();
    assert!(!toml.contains("[[proxies]]"));
    fx.manager.shutdown().await;
}

#[tokio::test]
async fn config_view_returns_redacted_preview_and_file() {
    let fx = Fixture::new(true).await;
    // 还没有 frpc.toml：返回按设置+域名渲染的预览
    let view = frpcert::frpc::config_view(&fx.config, &fx.pool)
        .await
        .unwrap();
    assert!(!view.exists);
    assert_eq!(view.source, "preview");
    assert!(view.content.contains("serverAddr = \"frps.example.com\""));
    assert!(view.content.contains("name = \"web-1\""));
    assert!(view.token_redacted);
    assert!(
        view.content.contains("auth.token = \"<redacted>\""),
        "{}",
        view.content
    );
    assert!(!view.content.contains("good-token"), "预览不能泄露 token");
    assert!(view.modified_at.is_none());
    assert!(!view.backup_exists);

    // apply 两次：文件与备份都存在
    assert!(fx.manager.apply().await.unwrap().ok);
    assert!(fx.manager.apply().await.unwrap().ok);
    let view = frpcert::frpc::config_view(&fx.config, &fx.pool)
        .await
        .unwrap();
    assert!(view.exists);
    assert_eq!(view.source, "file");
    assert!(view.path.ends_with("frpc.toml"));
    assert!(view.modified_at.is_some());
    assert!(view.backup_exists && view.backup_modified_at.is_some());
    assert!(view.bytes > 0);
    assert!(view.content.contains("auth.token = \"<redacted>\""));
    assert!(!view.content.contains("good-token"));

    // 即使设置里的 token 已改（磁盘文件仍是旧 token），配置文件内容也不回显任何 token
    fx.set_token("other-token-value").await;
    let view = frpcert::frpc::config_view(&fx.config, &fx.pool)
        .await
        .unwrap();
    assert!(!view.content.contains("good-token"), "{}", view.content);
    assert!(!view.content.contains("other-token-value"));
    assert!(view.content.contains("auth.token = \"<redacted>\""));
    // frpc admin API 密码同样脱敏；webServer 只监听回环地址
    let settings = Settings::load(&fx.pool, &fx.config).await.unwrap();
    assert!(!view.content.contains(&settings.frpc_admin_password));
    assert!(view.content.contains("webServer.password = \"<redacted>\""));
    assert!(view.content.contains("webServer.addr = \"127.0.0.1\""));

    fx.manager.shutdown().await;
}

async fn add_proxy_domain(fx: &Fixture, name: &str) {
    let domain = ValidatedDomain::new(name, "*.example.com", "127.0.0.1:8080", "", true).unwrap();
    domains::insert(&fx.pool, &domain).await.unwrap();
    write_cert(&fx.data_dir, name);
}

#[tokio::test]
async fn proxy_changes_are_hot_reloaded_without_restarting_process() {
    let fx = Fixture::new(true).await;
    let first = fx.manager.apply().await.unwrap();
    assert!(first.ok, "{}", first.message);
    let pid = fx.manager.status().pid.expect("frpc 应已启动");
    let settings = Settings::load(&fx.pool, &fx.config).await.unwrap();
    // 首次 apply 会持久化选出的 admin 端口（仅监听 127.0.0.1）
    assert_ne!(settings.frpc_admin_port, 0);
    let toml = std::fs::read_to_string(fx.config_path()).unwrap();
    assert!(toml.contains("webServer.addr = \"127.0.0.1\""), "{toml}");
    assert!(
        toml.contains(&format!("webServer.port = {}", settings.frpc_admin_port)),
        "{toml}"
    );
    assert!(toml.contains(&format!(
        "webServer.password = \"{}\"",
        settings.frpc_admin_password
    )));

    // 只增加一个域名代理（客户端通用配置与证书都没变）→ 热重载，不重启进程
    add_proxy_domain(&fx, "second.example.com").await;
    let result = fx.manager.apply().await.unwrap();
    assert!(result.ok, "{}", result.message);
    assert!(result.message.contains("热重载"), "{}", result.message);
    assert!(result.message.contains("2 个代理"), "{}", result.message);
    assert_eq!(
        fx.manager.status().pid,
        Some(pid),
        "热重载不应重启 frpc 进程"
    );
    let toml = std::fs::read_to_string(fx.config_path()).unwrap();
    assert!(toml.contains("name = \"web-2\""), "{toml}");
    // 最近应用结果与事件里也不泄露密码 / token
    let events: Vec<String> = sqlx::query_scalar("SELECT message FROM events ORDER BY id")
        .fetch_all(&fx.pool)
        .await
        .unwrap();
    assert!(
        events.iter().any(|message| message.contains("热重载")),
        "{events:?}"
    );
    assert!(
        events
            .iter()
            .all(|message| !message.contains(&settings.frpc_admin_password)
                && !message.contains("good-token"))
    );

    fx.manager.shutdown().await;
}

#[tokio::test]
async fn client_setting_change_restarts_process() {
    let fx = Fixture::new(true).await;
    assert!(fx.manager.apply().await.unwrap().ok);
    let pid = fx.manager.status().pid.unwrap();

    // 修改 frps token（客户端通用配置）→ 必须重启，热重载不生效
    fx.set_token("rotated-token").await;
    let result = fx.manager.apply().await.unwrap();
    assert!(result.ok, "{}", result.message);
    assert!(result.message.contains("重启"), "{}", result.message);
    let status = fx.manager.status();
    assert_ne!(status.pid, Some(pid), "通用配置变化应重启 frpc");
    let toml = std::fs::read_to_string(fx.config_path()).unwrap();
    assert!(toml.contains("auth.token = \"rotated-token\""));

    fx.manager.shutdown().await;
}

#[tokio::test]
async fn certificate_change_restarts_process() {
    let fx = Fixture::new(true).await;
    assert!(fx.manager.apply().await.unwrap().ok);
    let pid = fx.manager.status().pid.unwrap();

    // 证书内容变化（例如续签 / 重新上传）→ 代理配置文本没变，但必须重启才能重新加载证书
    let dir = domains::cert_dir(&fx.data_dir, "app.example.com");
    std::fs::write(dir.join("fullchain.pem"), "new-cert").unwrap();
    std::fs::write(dir.join("privkey.pem"), "new-key").unwrap();
    let result = fx.manager.apply().await.unwrap();
    assert!(result.ok, "{}", result.message);
    assert!(result.message.contains("重启"), "{}", result.message);
    assert_ne!(fx.manager.status().pid, Some(pid), "证书变化应重启 frpc");
    fx.manager.shutdown().await;
}

#[tokio::test]
async fn reload_failure_falls_back_to_restart() {
    let fx = Fixture::new(true).await;
    assert!(fx.manager.apply().await.unwrap().ok);
    let pid = fx.manager.status().pid.unwrap();

    // 新增一个自定义代理，配置内容带 TRIGGER_RELOAD_FAIL（假的 frpc reload 会失败）
    sqlx::query(
        "INSERT INTO custom_proxies (name, enabled, content, created_at, updated_at) \
         VALUES (?, 1, ?, ?, ?)",
    )
    .bind("reload-fail")
    .bind(
        "## TRIGGER_RELOAD_FAIL\n[[proxies]]\nname = \"reload-fail\"\ntype = \"tcp\"\n\
         localIP = \"127.0.0.1\"\nlocalPort = 22\nremotePort = 6000\n",
    )
    .bind("2026-01-01T00:00:00Z")
    .bind("2026-01-01T00:00:00Z")
    .execute(&fx.pool)
    .await
    .unwrap();

    let result = fx.manager.apply().await.unwrap();
    assert!(result.ok, "{}", result.message);
    assert!(result.message.contains("重启"), "{}", result.message);
    assert_ne!(fx.manager.status().pid, Some(pid), "热重载失败应回退为重启");
    let toml = std::fs::read_to_string(fx.config_path()).unwrap();
    assert!(toml.contains("name = \"reload-fail\""), "{toml}");
    let events: Vec<(String, String)> =
        sqlx::query_as("SELECT level, message FROM events ORDER BY id")
            .fetch_all(&fx.pool)
            .await
            .unwrap();
    assert!(
        events
            .iter()
            .any(|(level, message)| level == "warn" && message.contains("热重载失败")),
        "{events:?}"
    );

    fx.manager.shutdown().await;
}
