//! 登录 / 登出 / 当前用户。

use std::time::Instant;

use axum::Json;
use axum::extract::State;
use axum::extract::rejection::JsonRejection;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;

use super::{ApiError, AppState, Authed};
use crate::auth::{
    SESSION_TTL, clear_cookie_header, constant_time_eq, cookie_path, new_session,
    session_cookie_header, sign_session, unix_now, verify_password,
};
use crate::db;

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

/// `POST /api/auth/login`：校验用户名密码，成功后下发会话 Cookie 并返回 CSRF token。
pub async fn login(
    State(state): State<AppState>,
    payload: Result<Json<LoginRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(request) = payload.map_err(|rejection| {
        ApiError::BadRequest(format!("请求体不合法：{}", rejection.body_text()))
    })?;
    let now = Instant::now();
    if let Some(wait) = state.limiter.retry_after(now) {
        let retry_after = wait.as_secs().max(1);
        tracing::warn!(retry_after, "登录失败次数过多，已暂时拒绝登录");
        return Err(ApiError::TooManyRequests { retry_after });
    }

    // 用户名和密码都完整校验，避免靠响应时间区分「用户名错」和「密码错」。
    let user_ok = constant_time_eq(
        request.username.as_bytes(),
        state.config.admin_user.as_bytes(),
    );
    let pass_ok = verify_password(&state.password_hash, &request.password);
    if !(user_ok && pass_ok) {
        state.limiter.record_failure(now);
        let shown: String = request
            .username
            .chars()
            .filter(|ch| !ch.is_control())
            .take(64)
            .collect();
        db::log_event(
            &state.db,
            None,
            "warn",
            &format!("登录失败（用户名：{shown}）"),
            &format!("Login failed (username: {shown})"),
        )
        .await;
        return Err(ApiError::InvalidCredentials);
    }

    state.limiter.reset();
    let claims = new_session(&state.config.admin_user, unix_now());
    let token = sign_session(state.config.session_secret.as_bytes(), &claims);
    db::log_event(&state.db, None, "info", "登录成功", "Logged in").await;

    let cookie = HeaderValue::from_str(&session_cookie_header(
        &token,
        SESSION_TTL,
        cookie_path(&state.config.base_path),
    ))
    .map_err(|err| ApiError::Internal(err.into()))?;
    let mut response = Json(json!({
        "username": claims.u,
        "csrf_token": claims.csrf,
    }))
    .into_response();
    response.headers_mut().insert(header::SET_COOKIE, cookie);
    Ok(response)
}

/// `POST /api/auth/logout`：清除会话 Cookie（需要已登录 + CSRF）。
pub async fn logout(State(state): State<AppState>, authed: Authed) -> Result<Response, ApiError> {
    db::log_event(
        &state.db,
        None,
        "info",
        &format!("退出登录（{}）", authed.username),
        &format!("Logged out ({})", authed.username),
    )
    .await;
    let cookie = HeaderValue::from_str(&clear_cookie_header(cookie_path(&state.config.base_path)))
        .map_err(|err| ApiError::Internal(err.into()))?;
    let mut response = Json(json!({ "ok": true })).into_response();
    response.headers_mut().insert(header::SET_COOKIE, cookie);
    Ok(response)
}

/// `GET /api/auth/me`：当前登录用户与 CSRF token。
pub async fn me(authed: Authed) -> Json<serde_json::Value> {
    Json(json!({
        "username": authed.username,
        "csrf_token": authed.csrf,
    }))
}
