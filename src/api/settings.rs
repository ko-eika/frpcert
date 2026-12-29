//! 设置接口：读取（token 掩码）与更新（token 留空表示不修改）。

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use serde::Deserialize;

use super::{ApiError, AppState, Authed};
use crate::db;
use crate::frpc_versions;
use crate::settings::{self, Settings, SettingsView};

#[derive(Debug, Default, Deserialize)]
pub struct SettingsPayload {
    #[serde(default)]
    pub frps: Option<FrpsPayload>,
    #[serde(default)]
    pub acme: Option<AcmePayload>,
    #[serde(default)]
    pub renew: Option<RenewPayload>,
    #[serde(default)]
    pub frpc: Option<FrpcPayload>,
    /// 云平台 API 凭证（保存后立即生效，无需重启；留空表示不修改）。
    #[serde(default)]
    pub cloud: Option<CloudPayload>,
    /// Webhook 通知与事件保留（保存后立即生效；Webhook 地址留空表示不修改）。
    #[serde(default)]
    pub notify: Option<NotifyPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub struct NotifyPayload {
    pub webhook_url: Option<String>,
    /// 清除已保存的 Webhook 地址。
    pub clear: Option<bool>,
    /// 事件日志保留天数。
    pub events_retention_days: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
pub struct FrpsPayload {
    pub server_addr: Option<String>,
    pub server_port: Option<u16>,
    pub auth_token: Option<String>,
    pub login_fail_exit: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub struct AcmePayload {
    pub email: Option<String>,
    pub staging: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub struct RenewPayload {
    pub days_before: Option<i64>,
    /// 后台证书检查间隔（秒），保存后立即生效。
    pub check_interval_secs: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
pub struct CloudPayload {
    pub aliyun: Option<AliyunCredentialPayload>,
    pub tencent: Option<TencentCredentialPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub struct AliyunCredentialPayload {
    pub key: Option<String>,
    pub secret: Option<String>,
    /// 清除已保存的阿里云凭证（清除后在面板里停用，不再回落环境变量）。
    pub clear: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub struct TencentCredentialPayload {
    pub secret_id: Option<String>,
    pub secret_key: Option<String>,
    pub clear: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub struct FrpcPayload {
    /// 托管版本 `x.y.z`；未安装也可以先选中（应用/重启时会自动下载安装）。
    pub version: Option<String>,
    /// frpc.toml 的 `user`。
    pub user: Option<String>,
    pub transport: Option<TransportPayload>,
    pub log: Option<LogPayload>,
    /// 版本下载源 / 版本列表源（有序列表，可多源回退）。
    pub download: Option<DownloadPayload>,
}

#[derive(Debug, Default, Deserialize)]
pub struct DownloadPayload {
    /// 下载源（有序）；空数组表示恢复默认（环境变量/内置 GitHub 官方源）。
    pub bases: Option<Vec<String>>,
    /// 版本列表 API（有序）；空数组表示恢复默认。
    pub releases_apis: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize)]
pub struct TransportPayload {
    pub protocol: Option<String>,
    pub pool_count: Option<i64>,
    pub tcp_mux: Option<bool>,
    pub heartbeat_interval: Option<i64>,
    pub heartbeat_timeout: Option<i64>,
    pub tls_enable: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
pub struct LogPayload {
    pub level: Option<String>,
    /// 日志文件路径；空字符串表示输出到 stdout。
    pub to: Option<String>,
    pub max_days: Option<i64>,
    pub disable_print_color: Option<bool>,
}

/// `GET /api/settings`
pub async fn get(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<SettingsView>, ApiError> {
    let settings = Settings::load(&state.db, &state.config).await?;
    Ok(Json(state.settings_view(&settings)))
}

/// `PUT /api/settings`：只更新请求里出现的字段；`auth_token` 为空表示保持不变。
pub async fn update(
    State(state): State<AppState>,
    _authed: Authed,
    payload: Result<Json<SettingsPayload>, JsonRejection>,
) -> Result<Json<SettingsView>, ApiError> {
    let Json(payload) = payload.map_err(|rejection| {
        ApiError::BadRequest(format!("请求体不合法：{}", rejection.body_text()))
    })?;
    let mut current = Settings::load(&state.db, &state.config).await?;
    let mut changed: Vec<&str> = Vec::new();

    if let Some(frps) = &payload.frps {
        if let Some(addr) = &frps.server_addr {
            let addr = settings::validate_server_addr(addr).map_err(ApiError::BadRequest)?;
            if addr != current.frps_server_addr {
                current.frps_server_addr = addr;
                changed.push("frps.server_addr");
            }
        }
        if let Some(port) = frps.server_port {
            let port = settings::validate_port(port).map_err(ApiError::BadRequest)?;
            if port != current.frps_server_port {
                current.frps_server_port = port;
                changed.push("frps.server_port");
            }
        }
        if let Some(token) = &frps.auth_token {
            let token = token.trim();
            if !token.is_empty() && token != current.frps_auth_token {
                current.frps_auth_token = token.to_string();
                changed.push("frps.auth_token");
            }
        }
        if let Some(flag) = frps.login_fail_exit
            && flag != current.frps_login_fail_exit
        {
            current.frps_login_fail_exit = flag;
            changed.push("frps.login_fail_exit");
        }
    }
    if let Some(acme) = &payload.acme {
        if let Some(email) = &acme.email {
            let email = settings::validate_email(email).map_err(ApiError::BadRequest)?;
            if email != current.acme_email {
                current.acme_email = email;
                changed.push("acme.email");
            }
        }
        if let Some(staging) = acme.staging
            && staging != current.acme_staging
        {
            current.acme_staging = staging;
            changed.push("acme.staging");
        }
    }
    if let Some(renew) = &payload.renew {
        if let Some(days) = renew.days_before {
            let days = settings::validate_renew_days(days).map_err(ApiError::BadRequest)?;
            if days != current.renew_days_before {
                current.renew_days_before = days;
                changed.push("renew.days_before");
            }
        }
        if let Some(secs) = renew.check_interval_secs {
            let secs = settings::validate_check_interval(secs).map_err(ApiError::BadRequest)?;
            if secs != current.check_interval_secs {
                current.check_interval_secs = secs;
                changed.push(settings::KEY_CHECK_INTERVAL_SECS);
            }
        }
    }

    if let Some(cloud) = &payload.cloud {
        if let Some(ali) = &cloud.aliyun {
            if ali.clear == Some(true) {
                if current.ali_key.as_deref() != Some("") {
                    current.ali_key = Some(String::new());
                    changed.push("cloud.aliyun");
                }
                if current.ali_secret.as_deref() != Some("") {
                    current.ali_secret = Some(String::new());
                    changed.push("cloud.aliyun");
                }
            } else {
                if let Some(key) = &ali.key {
                    let value = settings::validate_credential(key, "阿里云 AccessKey ID ")
                        .map_err(ApiError::BadRequest)?;
                    if !value.is_empty() && current.ali_key.as_deref() != Some(value.as_str()) {
                        current.ali_key = Some(value);
                        changed.push("cloud.aliyun");
                    }
                }
                if let Some(secret) = &ali.secret {
                    let value = settings::validate_credential(secret, "阿里云 AccessKey Secret ")
                        .map_err(ApiError::BadRequest)?;
                    if !value.is_empty() && current.ali_secret.as_deref() != Some(value.as_str()) {
                        current.ali_secret = Some(value);
                        changed.push("cloud.aliyun");
                    }
                }
            }
        }
        if let Some(tencent) = &cloud.tencent {
            if tencent.clear == Some(true) {
                if current.tencent_secret_id.as_deref() != Some("") {
                    current.tencent_secret_id = Some(String::new());
                    changed.push("cloud.tencent");
                }
                if current.tencent_secret_key.as_deref() != Some("") {
                    current.tencent_secret_key = Some(String::new());
                    changed.push("cloud.tencent");
                }
            } else {
                if let Some(id) = &tencent.secret_id {
                    let value = settings::validate_credential(id, "腾讯云 SecretId ")
                        .map_err(ApiError::BadRequest)?;
                    if !value.is_empty()
                        && current.tencent_secret_id.as_deref() != Some(value.as_str())
                    {
                        current.tencent_secret_id = Some(value);
                        changed.push("cloud.tencent");
                    }
                }
                if let Some(key) = &tencent.secret_key {
                    let value = settings::validate_credential(key, "腾讯云 SecretKey ")
                        .map_err(ApiError::BadRequest)?;
                    if !value.is_empty()
                        && current.tencent_secret_key.as_deref() != Some(value.as_str())
                    {
                        current.tencent_secret_key = Some(value);
                        changed.push("cloud.tencent");
                    }
                }
            }
        }
    }

    if let Some(notify) = &payload.notify {
        if notify.clear == Some(true) {
            if !current.notify_webhook_url.is_empty() {
                current.notify_webhook_url = String::new();
                changed.push(settings::KEY_NOTIFY_WEBHOOK_URL);
            }
        } else if let Some(url) = &notify.webhook_url {
            let value = settings::validate_webhook_url(url).map_err(ApiError::BadRequest)?;
            if !value.is_empty() && value != current.notify_webhook_url {
                current.notify_webhook_url = value;
                changed.push(settings::KEY_NOTIFY_WEBHOOK_URL);
            }
        }
        if let Some(days) = notify.events_retention_days {
            let days =
                settings::validate_events_retention_days(days).map_err(ApiError::BadRequest)?;
            if days != current.events_retention_days {
                current.events_retention_days = days;
                changed.push(settings::KEY_EVENTS_RETENTION_DAYS);
            }
        }
    }

    if let Some(frpc) = &payload.frpc {
        if let Some(version) = &frpc.version {
            let version =
                settings::validate_frpc_version_selection(version).map_err(ApiError::BadRequest)?;
            if version != current.frpc_version {
                // 允许先选未安装的托管版本：随后触发的 apply / 手动重启会自动下载安装。
                let bin = frpc_versions::managed_bin(&state.config.data_dir, &version);
                db::log_event(
                    &state.db,
                    None,
                    "info",
                    &format!(
                        "已选择 frpc 版本 {version}{}",
                        if bin.is_file() {
                            ""
                        } else {
                            "（未安装，应用或重启时自动下载安装）"
                        }
                    ),
                    &format!(
                        "Selected frpc version {version}{}",
                        if bin.is_file() {
                            ""
                        } else {
                            " (not installed; downloaded and installed automatically on apply or restart)"
                        }
                    ),
                )
                .await;
                current.frpc_version = version;
                changed.push(settings::KEY_FRPC_VERSION);
            }
        }
        if let Some(user) = &frpc.user {
            let user = settings::validate_frpc_user(user).map_err(ApiError::BadRequest)?;
            if user != current.frpc_user {
                current.frpc_user = user;
                changed.push(settings::KEY_FRPC_USER);
            }
        }
        if let Some(transport) = &frpc.transport {
            if let Some(protocol) = &transport.protocol {
                let protocol = settings::validate_transport_protocol(protocol)
                    .map_err(ApiError::BadRequest)?;
                if protocol != current.frpc_transport.protocol {
                    current.frpc_transport.protocol = protocol;
                    changed.push(settings::KEY_FRPC_TRANSPORT_PROTOCOL);
                }
            }
            if let Some(pool_count) = transport.pool_count {
                let pool_count = settings::validate_transport_pool_count(pool_count)
                    .map_err(ApiError::BadRequest)?;
                if pool_count != current.frpc_transport.pool_count {
                    current.frpc_transport.pool_count = pool_count;
                    changed.push(settings::KEY_FRPC_TRANSPORT_POOL_COUNT);
                }
            }
            if let Some(tcp_mux) = transport.tcp_mux
                && tcp_mux != current.frpc_transport.tcp_mux
            {
                current.frpc_transport.tcp_mux = tcp_mux;
                changed.push(settings::KEY_FRPC_TRANSPORT_TCP_MUX);
            }
            if let Some(interval) = transport.heartbeat_interval {
                let interval = settings::validate_heartbeat_interval(interval)
                    .map_err(ApiError::BadRequest)?;
                if interval != current.frpc_transport.heartbeat_interval {
                    current.frpc_transport.heartbeat_interval = interval;
                    changed.push(settings::KEY_FRPC_TRANSPORT_HEARTBEAT_INTERVAL);
                }
            }
            if let Some(timeout) = transport.heartbeat_timeout {
                let timeout =
                    settings::validate_heartbeat_timeout(timeout).map_err(ApiError::BadRequest)?;
                if timeout != current.frpc_transport.heartbeat_timeout {
                    current.frpc_transport.heartbeat_timeout = timeout;
                    changed.push(settings::KEY_FRPC_TRANSPORT_HEARTBEAT_TIMEOUT);
                }
            }
            if let Some(tls_enable) = transport.tls_enable
                && tls_enable != current.frpc_transport.tls_enable
            {
                current.frpc_transport.tls_enable = tls_enable;
                changed.push(settings::KEY_FRPC_TRANSPORT_TLS_ENABLE);
            }
        }
        if let Some(log) = &frpc.log {
            if let Some(level) = &log.level {
                let level = settings::validate_log_level(level).map_err(ApiError::BadRequest)?;
                if level != current.frpc_log_level {
                    current.frpc_log_level = level;
                    changed.push(settings::KEY_FRPC_LOG_LEVEL);
                }
            }
            if let Some(to) = &log.to {
                let to = settings::validate_log_to(to).map_err(ApiError::BadRequest)?;
                if to != current.frpc_log_to {
                    current.frpc_log_to = to;
                    changed.push(settings::KEY_FRPC_LOG_TO);
                }
            }
            if let Some(max_days) = log.max_days {
                let max_days =
                    settings::validate_log_max_days(max_days).map_err(ApiError::BadRequest)?;
                if max_days != current.frpc_log_max_days {
                    current.frpc_log_max_days = max_days;
                    changed.push(settings::KEY_FRPC_LOG_MAX_DAYS);
                }
            }
            if let Some(disable) = log.disable_print_color
                && disable != current.frpc_log_disable_print_color
            {
                current.frpc_log_disable_print_color = disable;
                changed.push(settings::KEY_FRPC_LOG_DISABLE_PRINT_COLOR);
            }
        }
        if let Some(download) = &frpc.download {
            if let Some(bases) = &download.bases {
                let mut bases = settings::validate_source_list("下载源", bases)
                    .map_err(ApiError::BadRequest)?;
                if bases.is_empty() {
                    bases = vec![frpc_versions::source_display(
                        frpc_versions::DEFAULT_FRP_DOWNLOAD_BASE,
                    )];
                }
                if bases != current.frpc_download_bases {
                    current.frpc_download_bases = bases;
                    changed.push(settings::KEY_FRPC_DOWNLOAD_BASES);
                }
            }
            if let Some(apis) = &download.releases_apis {
                let mut apis = settings::validate_source_list("版本列表源", apis)
                    .map_err(ApiError::BadRequest)?;
                if apis.is_empty() {
                    apis = vec![frpc_versions::DEFAULT_FRP_RELEASES_API.to_string()];
                }
                if apis != current.frpc_releases_apis {
                    current.frpc_releases_apis = apis;
                    changed.push(settings::KEY_FRPC_RELEASES_APIS);
                }
            }
        }
    }

    if !changed.is_empty() {
        current.save(&state.db).await?;
        // 写事件时对重复的变更项去重（阿里云/腾讯云的 key 与 secret 可能同时变化）
        let mut labels = changed.clone();
        labels.dedup();
        db::log_event(
            &state.db,
            None,
            "info",
            &format!("更新设置：{}", labels.join(", ")),
            &format!("Updated settings: {}", labels.join(", ")),
        )
        .await;
        if changed.iter().any(|key| key.starts_with("cloud.")) {
            state.apply_cloud_settings(&current);
            // 新填入凭证后让已有但缺证书的启用域名尽快走一次签发检查（后台，不阻塞保存请求）
            if state.certs.has_provider() {
                state.certs.spawn_due_check();
            }
        }
        if changed.contains(&settings::KEY_CHECK_INTERVAL_SECS) {
            state.certs.notify_settings_changed();
        }
        // 仅修改下载源 / 版本列表源、检查间隔、云平台凭证不影响 frpc.toml，无需触发应用；其余设置变化后自动重新应用。
        let affects_frpc = changed.iter().any(|key| {
            *key != settings::KEY_FRPC_DOWNLOAD_BASES
                && *key != settings::KEY_FRPC_RELEASES_APIS
                && *key != settings::KEY_CHECK_INTERVAL_SECS
                && *key != settings::KEY_NOTIFY_WEBHOOK_URL
                && *key != settings::KEY_EVENTS_RETENTION_DAYS
                && !key.starts_with("cloud.")
        });
        if affects_frpc {
            state.trigger_apply();
        }
    }
    Ok(Json(state.settings_view(&current)))
}
