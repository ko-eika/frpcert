//! 内嵌前端（`web/dist`）：
//!
//! - 命中文件直接返回（`/assets/*` 带长缓存）；
//! - 其余非 `/api` 路径回退到 `index.html`（Vue Router history 模式）；
//! - `/api/*` 的未知路径返回统一的 404 JSON；
//! - 子路径部署（`BASE_PATH`）时把 `index.html` 里的 `<base href>` 改成 `/前缀/`，
//!   前端的资源路径、路由 base 与 API 前缀都据此解析（构建产物使用相对路径）。

use std::borrow::Cow;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

use super::{ApiError, AppState};

#[derive(RustEmbed)]
#[folder = "web/dist"]
struct Assets;

pub async fn serve(State(state): State<AppState>, request: Request) -> Response {
    let path = request.uri().path();
    if path.starts_with("/api/") {
        return ApiError::NotFound.into_response();
    }
    let base_path = state.config.base_path.as_str();
    let trimmed = path.trim_start_matches('/');
    let candidate = if trimmed.is_empty() {
        "index.html"
    } else {
        trimmed
    };
    if let Some(file) = Assets::get(candidate) {
        return if candidate == "index.html" {
            respond_index(file.data, base_path)
        } else {
            respond(candidate, file.data.into_owned())
        };
    }
    match Assets::get("index.html") {
        Some(index) => respond_index(index.data, base_path),
        None => (
            StatusCode::NOT_FOUND,
            "前端尚未构建：请先执行 cd web && npm run build",
        )
            .into_response(),
    }
}

/// 返回 `index.html`；子路径部署时改写 `<base href>`，让相对资源路径与路由 base 生效。
fn respond_index(data: Cow<'static, [u8]>, base_path: &str) -> Response {
    if base_path.is_empty() {
        return respond("index.html", data.into_owned());
    }
    respond("index.html", patch_index(&data, base_path))
}

/// 给 `index.html` 注入 / 替换 `<base href="/前缀/">`（前缀已由 `normalize_base_path` 校验）。
fn patch_index(data: &[u8], base_path: &str) -> Vec<u8> {
    let html = String::from_utf8_lossy(data).into_owned();
    let tag = format!("<base href=\"{base_path}/\">");
    let patched = if let Some(start) = html.find("<base ") {
        // 替换构建产物里已有的 <base ...>（源码 index.html 固定写 <base href="/" />）。
        let end = html[start..]
            .find('>')
            .map(|offset| start + offset + 1)
            .unwrap_or(start);
        format!("{}{}{}", &html[..start], tag, &html[end..])
    } else if let Some(head) = html.find("<head>") {
        let at = head + "<head>".len();
        format!("{}\n    {}{}", &html[..at], tag, &html[at..])
    } else {
        format!("{tag}{html}")
    };
    patched.into_bytes()
}

fn respond(path: &str, data: Vec<u8>) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let mut response = Response::new(Body::from(data));
    if let Ok(value) = HeaderValue::from_str(mime.as_ref()) {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_existing_base_href() {
        let html = b"<!doctype html><html><head><base href=\"/\" /><title>x</title></head><body></body></html>";
        let patched = String::from_utf8(patch_index(html, "/frpcert")).unwrap();
        assert!(patched.contains("<base href=\"/frpcert/\">"));
        assert!(!patched.contains("<base href=\"/\" />"));
        assert!(patched.contains("<title>x</title>"));
        // 只替换 <base> 本身，前后内容保持不变。
        assert!(patched.starts_with("<!doctype html><html><head>"));
        assert!(patched.ends_with("</body></html>"));
    }

    #[test]
    fn inserts_base_when_missing() {
        let html = b"<html><head><title>x</title></head></html>";
        let patched = String::from_utf8(patch_index(html, "/panel")).unwrap();
        assert!(patched.contains("<head>\n    <base href=\"/panel/\">"));
        assert!(patched.contains("<title>x</title>"));
    }

    #[test]
    fn supports_nested_prefix() {
        let html = b"<head><base href=\"/\"></head>";
        let patched = String::from_utf8(patch_index(html, "/a/b")).unwrap();
        assert!(patched.contains("<base href=\"/a/b/\">"));
    }
}
