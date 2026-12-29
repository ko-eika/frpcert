//! Webhook 通知：轮询 `events` 表里游标之后的新事件，按规则发送到系统设置里配置的 Webhook。
//!
//! - 支持企业微信 / 钉钉 / 飞书群机器人（按 URL 自动识别消息格式）与通用 JSON Webhook。
//! - 触发规则（[`should_notify`]）：所有 `error` 级事件、`证书签发成功`、`证书到期提醒`。
//! - Webhook 地址存 `settings` 的 `notify.webhook_url`，只写不读（与云凭证 / token 同级），
//!   进不了设置视图、日志、事件或错误信息；发送失败的事件只记录平台类型与脱敏后的原因。
//! - 通知发送失败记 `warn` 级事件（不触发通知），避免失败本身造成通知风暴 / 死循环。

use std::fmt;
use std::time::Duration;

use serde_json::{Value, json};
use tracing::{debug, info};

use crate::db::{self, Db};
use crate::events::EventRow;
use crate::settings;

/// 通知轮询间隔。
const POLL_INTERVAL: Duration = Duration::from_secs(10);
/// 单次轮询最多处理的事件数（剩余的下轮继续）。
const BATCH_SIZE: i64 = 50;
/// 发送 Webhook 的超时时间。
const SEND_TIMEOUT: Duration = Duration::from_secs(8);

/// 内部游标：已经处理到的事件 id（不通过设置接口暴露）。
pub const KEY_LAST_EVENT_ID: &str = "notify.last_event_id";

/// Webhook 平台类型（按 URL 自动识别）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookKind {
    WeCom,
    DingTalk,
    Feishu,
    Generic,
}

impl WebhookKind {
    /// 按 URL 的 host + path 识别平台；识别不了的按通用 JSON Webhook 处理。
    pub fn detect(url: &str) -> Self {
        let Ok(parsed) = reqwest::Url::parse(url) else {
            return Self::Generic;
        };
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        let path = parsed.path().to_ascii_lowercase();
        match (host.as_str(), path.as_str()) {
            ("qyapi.weixin.qq.com", p) if p.starts_with("/cgi-bin/webhook/send") => Self::WeCom,
            ("oapi.dingtalk.com", p) if p.starts_with("/robot/send") => Self::DingTalk,
            ("open.feishu.cn" | "open.larksuite.com", p) if p.starts_with("/open-apis/bot/") => {
                Self::Feishu
            }
            _ => Self::Generic,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::WeCom => "企业微信",
            Self::DingTalk => "钉钉",
            Self::Feishu => "飞书",
            Self::Generic => "通用 Webhook",
        }
    }

    /// 事件日志英文文案用的平台名。
    pub fn label_en(self) -> &'static str {
        match self {
            Self::WeCom => "WeCom",
            Self::DingTalk => "DingTalk",
            Self::Feishu => "Feishu",
            Self::Generic => "Generic Webhook",
        }
    }

    /// 构造请求体。`text` 为纯文本消息（含「FrpCert」标识）。
    pub fn payload(self, level: &str, title: &str, message: &str) -> Value {
        let text = format!("【FrpCert】{title}\n{message}");
        match self {
            Self::WeCom | Self::DingTalk => json!({
                "msgtype": "text",
                "text": { "content": text }
            }),
            Self::Feishu => json!({
                "msg_type": "text",
                "content": { "text": text }
            }),
            Self::Generic => json!({
                "source": "frpcert",
                "level": level,
                "title": title,
                "message": message,
                "text": text,
                "timestamp": db::now_iso()
            }),
        }
    }
}

/// 发送失败原因（`Display` 输出不含 URL / token，可直接写事件与返回前端）。
#[derive(Debug)]
pub enum SendError {
    /// HTTP 非 2xx。
    Http(u16),
    /// 平台返回业务错误码（如企业微信 errcode）。
    Platform { code: i64, message: String },
    /// 网络层错误（只给分类，不回显 URL）。
    Network(&'static str),
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http(status) => write!(f, "HTTP {status}"),
            Self::Platform { code, message } if message.is_empty() => {
                write!(f, "平台返回错误码 {code}")
            }
            Self::Platform { code, message } => write!(f, "平台返回错误码 {code}（{message}）"),
            Self::Network(reason) => f.write_str(reason),
        }
    }
}

fn sanitize_message(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .take(120)
        .collect();
    cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn network_reason(err: &reqwest::Error) -> SendError {
    if err.is_timeout() {
        SendError::Network("请求超时")
    } else if err.is_connect() {
        SendError::Network("无法连接")
    } else {
        SendError::Network("请求失败")
    }
}

/// 平台响应里的业务错误码（0 / 成功返回 None）。
fn platform_error(kind: WebhookKind, body: &Value) -> Option<SendError> {
    let code_of = |key: &str| body.get(key).and_then(Value::as_i64);
    let message = |keys: &[&str]| {
        keys.iter()
            .find_map(|key| body.get(*key).and_then(Value::as_str))
            .map(sanitize_message)
            .unwrap_or_default()
    };
    let code = match kind {
        WebhookKind::WeCom | WebhookKind::DingTalk => code_of("errcode"),
        WebhookKind::Feishu => code_of("code").or_else(|| code_of("StatusCode")),
        WebhookKind::Generic => None,
    }?;
    if code == 0 {
        return None;
    }
    let message = match kind {
        WebhookKind::WeCom | WebhookKind::DingTalk => message(&["errmsg", "msg"]),
        WebhookKind::Feishu => message(&["msg", "StatusMessage"]),
        WebhookKind::Generic => String::new(),
    };
    Some(SendError::Platform { code, message })
}

/// 发送一条通知到 Webhook 地址。`level` 用于通用 JSON（`info` / `warn` / `error`）。
pub async fn send_webhook(
    client: &reqwest::Client,
    url: &str,
    level: &str,
    title: &str,
    message: &str,
) -> Result<WebhookKind, SendError> {
    let kind = WebhookKind::detect(url);
    let payload = kind.payload(level, title, message);
    let response = client
        .post(url)
        .json(&payload)
        .send()
        .await
        .map_err(|err| network_reason(&err))?;
    let status = response.status();
    if !status.is_success() {
        return Err(SendError::Http(status.as_u16()));
    }
    if kind == WebhookKind::Generic {
        return Ok(kind);
    }
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if let Some(err) = platform_error(kind, &body) {
        return Err(err);
    }
    Ok(kind)
}

/// 该事件是否应该触发 Webhook 通知。
pub fn should_notify(event: &EventRow) -> bool {
    event.level == "error"
        || event.message.starts_with("证书签发成功")
        || event.message.starts_with("证书到期提醒")
}

/// 通知标题与通用 JSON 的 level。
fn title_for(event: &EventRow) -> (&'static str, &'static str) {
    if event.message.starts_with("证书到期提醒") {
        ("证书到期提醒", "warn")
    } else if event.message.starts_with("证书签发成功") {
        ("证书签发成功", "info")
    } else {
        ("系统告警", "error")
    }
}

/// 后台通知器：读系统设置里的 Webhook 地址，把新事件按规则发出去。
#[derive(Clone)]
pub struct Notifier {
    db: Db,
    client: reqwest::Client,
}

impl Notifier {
    pub fn new(db: Db) -> Self {
        // reqwest 用 rustls-no-provider：构建客户端前必须已安装 ring provider（重复调用无害）
        crate::init_crypto();
        let client = reqwest::Client::builder()
            .timeout(SEND_TIMEOUT)
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { db, client }
    }

    /// 后台轮询：启动时立即检查一次，之后每 [`POLL_INTERVAL`] 处理新事件。
    pub fn spawn(self) {
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(POLL_INTERVAL);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                ticker.tick().await;
                self.dispatch_pending().await;
            }
        });
    }

    /// 处理游标之后的新事件，返回本轮处理的事件数。
    ///
    /// 首次运行（没有游标）只把游标移到当前最新事件，避免升级后补发历史事件；
    /// 未配置 Webhook 时同样推进游标，之后配置 Webhook 不会回放旧事件。
    pub async fn dispatch_pending(&self) -> usize {
        let webhook = settings::get_value(&self.db, settings::KEY_NOTIFY_WEBHOOK_URL)
            .await
            .ok()
            .flatten()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let cursor = settings::get_value(&self.db, KEY_LAST_EVENT_ID)
            .await
            .ok()
            .flatten()
            .and_then(|value| value.trim().parse::<i64>().ok());

        let Some(cursor) = cursor else {
            let latest: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(id), 0) FROM events")
                .fetch_one(&self.db)
                .await
                .unwrap_or(0);
            self.set_cursor(latest).await;
            return 0;
        };

        let rows: Vec<EventRow> = match sqlx::query_as(
            "SELECT id, domain_id, level, message, message_en, created_at FROM events \
             WHERE id > ? ORDER BY id ASC LIMIT ?",
        )
        .bind(cursor)
        .bind(BATCH_SIZE)
        .fetch_all(&self.db)
        .await
        {
            Ok(rows) => rows,
            Err(err) => {
                debug!(%err, "通知器读取事件失败");
                return 0;
            }
        };
        let mut last = cursor;
        for event in &rows {
            last = event.id;
            let Some(url) = webhook.as_deref() else {
                continue;
            };
            if !should_notify(event) {
                continue;
            }
            let (title, level) = title_for(event);
            match send_webhook(&self.client, url, level, title, &event.message).await {
                Ok(kind) => {
                    debug!(event_id = event.id, platform = kind.label(), "通知已发送");
                }
                Err(err) => {
                    let label = WebhookKind::detect(url).label();
                    let label_en = WebhookKind::detect(url).label_en();
                    db::log_event(
                        &self.db,
                        None,
                        "warn",
                        &format!("通知发送失败（{label}）：{err}"),
                        &format!("Failed to send notification ({label_en}): {err}"),
                    )
                    .await;
                }
            }
        }
        if last != cursor {
            self.set_cursor(last).await;
        }
        rows.len()
    }

    async fn set_cursor(&self, id: i64) {
        if let Err(err) = settings::set_value(&self.db, KEY_LAST_EVENT_ID, &id.to_string()).await {
            debug!(%err, "写入通知游标失败");
        }
    }

    /// 读取已保存的 Webhook 并向它发送一条测试消息（设置页「发送测试通知」按钮）。
    /// 返回识别到的平台类型；错误信息已脱敏（不含 URL / token）。
    pub async fn send_test(&self) -> Result<WebhookKind, String> {
        let url = settings::get_value(&self.db, settings::KEY_NOTIFY_WEBHOOK_URL)
            .await
            .map_err(|err| format!("读取设置失败：{err}"))?
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| "尚未配置 Webhook 地址".to_string())?;
        let kind = send_webhook(
            &self.client,
            &url,
            "info",
            "测试通知",
            "这是一条来自 FrpCert 的测试通知，收到说明 Webhook 配置正确。",
        )
        .await
        .map_err(|err| format!("发送失败：{err}"))?;
        db::log_event(
            &self.db,
            None,
            "info",
            &format!("已发送 Webhook 测试通知（{}）", kind.label()),
            &format!("Sent webhook test notification ({})", kind.label_en()),
        )
        .await;
        info!(platform = kind.label(), "已发送 Webhook 测试通知");
        Ok(kind)
    }
}

/// 后台事件保留任务：启动时立即清理一次过期事件，之后每 6 小时按系统设置里的保留天数清理。
pub fn spawn_retention_task(db: Db, config: std::sync::Arc<crate::config::Config>) {
    tokio::spawn(async move {
        loop {
            let days = match settings::Settings::load(&db, &config).await {
                Ok(settings) => settings.events_retention_days,
                Err(err) => {
                    tracing::warn!(%err, "读取设置失败，事件保留天数回落默认值");
                    settings::DEFAULT_EVENTS_RETENTION_DAYS
                }
            };
            match crate::events::purge_expired(&db, days, chrono::Utc::now()).await {
                Ok(deleted) if deleted > 0 => {
                    db::log_event(
                        &db,
                        None,
                        "info",
                        &format!("已清理 {deleted} 条超过 {days} 天的事件日志"),
                        &format!("Purged {deleted} event log entries older than {days} days"),
                    )
                    .await;
                    info!(deleted, days, "清理过期事件日志完成");
                }
                Ok(_) => {}
                Err(err) => tracing::warn!(%err, "清理过期事件日志失败"),
            }
            tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_webhook_platform_by_url() {
        assert_eq!(
            WebhookKind::detect("https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=abc"),
            WebhookKind::WeCom
        );
        assert_eq!(
            WebhookKind::detect("https://oapi.dingtalk.com/robot/send?access_token=abc"),
            WebhookKind::DingTalk
        );
        assert_eq!(
            WebhookKind::detect("https://open.feishu.cn/open-apis/bot/v2/hook/abc"),
            WebhookKind::Feishu
        );
        assert_eq!(
            WebhookKind::detect("https://open.larksuite.com/open-apis/bot/v2/hook/abc"),
            WebhookKind::Feishu
        );
        assert_eq!(
            WebhookKind::detect("https://hooks.example.com/frpcert"),
            WebhookKind::Generic
        );
        assert_eq!(WebhookKind::detect("not a url"), WebhookKind::Generic);
    }

    #[test]
    fn payload_shapes_match_each_platform() {
        let wecom = WebhookKind::WeCom.payload("error", "系统告警", "证书签发失败：a.example.com");
        assert_eq!(wecom["msgtype"], "text");
        assert_eq!(
            wecom["text"]["content"],
            "【FrpCert】系统告警\n证书签发失败：a.example.com"
        );

        let ding = WebhookKind::DingTalk.payload("error", "系统告警", "hello");
        assert_eq!(ding["msgtype"], "text");
        assert_eq!(ding["text"]["content"], "【FrpCert】系统告警\nhello");

        let feishu = WebhookKind::Feishu.payload("info", "证书签发成功", "ok");
        assert_eq!(feishu["msg_type"], "text");
        assert_eq!(feishu["content"]["text"], "【FrpCert】证书签发成功\nok");

        let generic = WebhookKind::Generic.payload("warn", "证书到期提醒", "剩余 5 天");
        assert_eq!(generic["source"], "frpcert");
        assert_eq!(generic["level"], "warn");
        assert_eq!(generic["title"], "证书到期提醒");
        assert_eq!(generic["message"], "剩余 5 天");
        assert_eq!(generic["text"], "【FrpCert】证书到期提醒\n剩余 5 天");
        assert!(generic["timestamp"].as_str().is_some());
    }

    #[test]
    fn platform_errors_are_detected_and_sanitized() {
        let body = json!({"errcode": 93000, "errmsg": "invalid webhook url\nplease check"});
        match platform_error(WebhookKind::WeCom, &body) {
            Some(SendError::Platform { code, message }) => {
                assert_eq!(code, 93000);
                assert_eq!(message, "invalid webhook url please check");
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(platform_error(WebhookKind::WeCom, &json!({"errcode": 0})).is_none());
        assert!(platform_error(WebhookKind::Feishu, &json!({"code": 0})).is_none());
        match platform_error(WebhookKind::Feishu, &json!({"code": 19001, "msg": "bad"})) {
            Some(SendError::Platform { code, message }) => {
                assert_eq!(code, 19001);
                assert_eq!(message, "bad");
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(platform_error(WebhookKind::Generic, &json!({"code": 1})).is_none());
    }
}
