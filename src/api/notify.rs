//! 通知接口：向系统设置里保存的 Webhook 发送一条测试消息。

use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use super::{ApiError, AppState, Authed};

/// `POST /api/notify/test`：使用已保存的 Webhook 地址发送测试通知（需登录 + CSRF）。
/// 错误信息已脱敏，不含 Webhook 地址或 token。
pub async fn test(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<Value>, ApiError> {
    match state.notifier.send_test().await {
        Ok(kind) => Ok(Json(json!({ "ok": true, "platform": kind.label() }))),
        Err(message) => Err(ApiError::BadRequest(message)),
    }
}
