//! 集成测试：用 `tower::ServiceExt::oneshot` 直接驱动 axum Router（不占端口）。

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use frpcert::api::{self, AppState};
use frpcert::config::Config;
use frpcert::db;
use serde_json::{Value, json};
use tower::ServiceExt;

const SECRET: &str = "0123456789abcdef0123456789abcdef";
const PASSWORD: &str = "test-password-123";

async fn test_app(dir: &Path) -> (Router, AppState) {
    test_app_with(dir, &[]).await
}

async fn test_app_with(dir: &Path, extra: &[(&str, &str)]) -> (Router, AppState) {
    test_app_with_settings(dir, extra, &[]).await
}

/// 与 `test_app_with` 相同，另外在启动前预置若干 `settings` 表键值。
async fn test_app_with_settings(
    dir: &Path,
    extra: &[(&str, &str)],
    settings: &[(&str, &str)],
) -> (Router, AppState) {
    let dir = dir.to_str().unwrap().to_string();
    let mut map: HashMap<&str, &str> = [
        ("DATA_DIR", dir.as_str()),
        ("BASE_PATH", "/"),
        ("ADMIN_USER", "admin"),
        ("ADMIN_PASSWORD", PASSWORD),
        ("SESSION_SECRET", SECRET),
    ]
    .into_iter()
    .collect();
    for (key, value) in extra {
        map.insert(key, value);
    }
    let config = Config::from_lookup(|key| map.get(key).map(|value| value.to_string())).unwrap();
    let pool = db::open(&config.data_dir).await.unwrap();
    // 测试环境：下载源指向不可达地址，避免后台自动安装访问真实 GitHub
    frpcert::settings::set_value(
        &pool,
        frpcert::settings::KEY_FRPC_DOWNLOAD_BASES,
        r#"["http://127.0.0.1:1"]"#,
    )
    .await
    .unwrap();
    for (key, value) in settings {
        frpcert::settings::set_value(&pool, key, value)
            .await
            .unwrap();
    }
    let state = AppState::new(config, pool).unwrap();
    let router = api::router(state.clone());
    (router, state)
}

fn get(uri: &str) -> Request<Body> {
    Request::builder().uri(uri).body(Body::empty()).unwrap()
}

fn get_as(uri: &str, cookie: &str) -> Request<Body> {
    Request::builder()
        .uri(uri)
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap()
}

fn post_json(uri: &str, body: &Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

async fn login(app: &Router) -> (String, String) {
    let response = app
        .clone()
        .oneshot(post_json(
            "/api/auth/login",
            &json!({ "username": "admin", "password": PASSWORD }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let set_cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(set_cookie.contains("HttpOnly"));
    assert!(set_cookie.contains("SameSite=Lax"));
    let cookie = api::session_cookie_pair(&set_cookie).expect("响应里应带会话 Cookie");
    let body = body_json(response).await;
    let csrf = body["csrf_token"].as_str().unwrap().to_string();
    (cookie, csrf)
}

#[tokio::test]
async fn healthz_works_without_auth() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _state) = test_app(dir.path()).await;
    let response = app.oneshot(get("/api/healthz")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["status"], "ok");
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));
}

#[tokio::test]
async fn responses_include_security_headers() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _state) = test_app(dir.path()).await;
    let response = app.oneshot(get("/api/healthz")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers().get("x-content-type-options").unwrap(),
        "nosniff"
    );
    assert_eq!(response.headers().get("x-frame-options").unwrap(), "DENY");
    assert_eq!(
        response.headers().get("referrer-policy").unwrap(),
        "no-referrer"
    );
}

#[tokio::test]
async fn login_accepts_prefixed_argon2_admin_password() {
    let dir = tempfile::tempdir().unwrap();
    let hash = frpcert::auth::hash_password(PASSWORD).unwrap();
    let encoded = format!("{}{hash}", frpcert::auth::PASSWORD_PREFIX_ARGON2);
    let (app, _state) = test_app_with(dir.path(), &[("ADMIN_PASSWORD", encoded.as_str())]).await;

    let response = app
        .clone()
        .oneshot(post_json(
            "/api/auth/login",
            &json!({ "username": "admin", "password": PASSWORD }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let response = app
        .oneshot(post_json(
            "/api/auth/login",
            &json!({ "username": "admin", "password": encoded }),
        ))
        .await
        .unwrap();
    assert_eq!(
        response.status(),
        StatusCode::UNAUTHORIZED,
        "带前缀的哈希串本身不能当密码登录"
    );
}

#[tokio::test]
async fn login_rejects_bad_credentials_and_records_event() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;

    for payload in [
        json!({ "username": "admin", "password": "wrong" }),
        json!({ "username": "nobody", "password": PASSWORD }),
    ] {
        let response = app
            .clone()
            .oneshot(post_json("/api/auth/login", &payload))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert!(response.headers().get(header::SET_COOKIE).is_none());
        let body = body_json(response).await;
        assert_eq!(body["error"]["code"], "INVALID_CREDENTIALS");
        assert_eq!(body["error"]["message"], "用户名或密码错误");
    }

    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE level = 'warn'")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(count, 2);
}

#[tokio::test]
async fn malformed_login_body_returns_400_json() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _state) = test_app(dir.path()).await;
    let request = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{not json"))
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body_json(response).await;
    assert_eq!(body["error"]["code"], "BAD_REQUEST");
}

#[tokio::test]
async fn me_logout_flow_enforces_csrf() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _state) = test_app(dir.path()).await;

    // 未登录访问 /me
    let response = app.clone().oneshot(get("/api/auth/me")).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let (cookie, csrf) = login(&app).await;

    // 已登录：/me 返回用户名与同一个 CSRF token
    let response = app
        .clone()
        .oneshot(get_as("/api/auth/me", &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["username"], "admin");
    assert_eq!(body["csrf_token"], csrf);

    // 退出登录：没有 CSRF → 403
    let logout = |extra_csrf: Option<&str>| {
        let mut builder = Request::builder()
            .method("POST")
            .uri("/api/auth/logout")
            .header(header::COOKIE, &cookie);
        if let Some(token) = extra_csrf {
            builder = builder.header("X-CSRF-Token", token);
        }
        builder.body(Body::empty()).unwrap()
    };
    let response = app.clone().oneshot(logout(None)).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body = body_json(response).await;
    assert_eq!(body["error"]["code"], "FORBIDDEN");

    let response = app
        .clone()
        .oneshot(logout(Some("wrong-token")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // 带正确 CSRF → 200，并下发清除 Cookie
    let response = app.clone().oneshot(logout(Some(&csrf))).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let set_cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(set_cookie.contains("Max-Age=0"), "set-cookie: {set_cookie}");

    // 伪造的 Cookie 不被接受
    let response = app
        .clone()
        .oneshot(get_as("/api/auth/me", "frpcert_session=forged.signature"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn login_is_rate_limited_after_repeated_failures() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;

    for _ in 0..5 {
        let response = app
            .clone()
            .oneshot(post_json(
                "/api/auth/login",
                &json!({ "username": "admin", "password": "wrong" }),
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    // 锁定期内即使密码正确也拒绝
    let response = app
        .clone()
        .oneshot(post_json(
            "/api/auth/login",
            &json!({ "username": "admin", "password": PASSWORD }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(response.headers().get(header::RETRY_AFTER).is_some());
    let body = body_json(response).await;
    assert_eq!(body["error"]["code"], "TOO_MANY_REQUESTS");

    let failures: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE level = 'warn'")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(failures, 5);
}

async fn insert_domain(
    state: &AppState,
    domain: &str,
    cert_not_after: Option<&str>,
    last_error: Option<&str>,
) {
    let now = db::now_iso();
    sqlx::query(
        "INSERT INTO domains (domain, extra_domains, local_addr, host_header_rewrite, enabled, \
         cert_not_after, last_renew_at, last_error, created_at, updated_at) \
         VALUES (?, '', '127.0.0.1:8080', '', 1, ?, NULL, ?, ?, ?)",
    )
    .bind(domain)
    .bind(cert_not_after)
    .bind(last_error)
    .bind(&now)
    .bind(&now)
    .execute(&state.db)
    .await
    .unwrap();
}

#[tokio::test]
async fn overview_requires_auth_and_reports_stats() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;

    let response = app.clone().oneshot(get("/api/overview")).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let (cookie, _csrf) = login(&app).await;
    let soon = (chrono::Utc::now() + chrono::Duration::days(10))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let past = (chrono::Utc::now() - chrono::Duration::days(1))
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    insert_domain(&state, "a.example.com", Some(&soon), None).await;
    insert_domain(
        &state,
        "b.example.com",
        Some(&past),
        Some("签发失败：timeout"),
    )
    .await;
    insert_domain(&state, "c.example.com", None, None).await;

    let response = app
        .clone()
        .oneshot(get_as("/api/overview", &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["domains"]["total"], 3);
    assert_eq!(body["domains"]["enabled"], 3);
    assert_eq!(body["domains"]["expiring"], 1);
    assert_eq!(body["domains"]["expired"], 1);
    assert_eq!(body["domains"]["error"], 1);
    assert_eq!(body["frpc"]["running"], false);
    assert_eq!(body["recent_events"][0]["message"], "登录成功");
    assert_eq!(body["recent_events"][0]["message_en"], "Logged in");
}

#[tokio::test]
async fn serves_embedded_frontend_with_spa_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _state) = test_app(dir.path()).await;

    let response = app.clone().oneshot(get("/")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(content_type.starts_with("text/html"), "{content_type}");
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let html = String::from_utf8_lossy(&bytes);
    assert!(html.contains("<div id=\"app\">"), "index.html 内容异常");

    // SPA 路由回退到 index.html
    let response = app.clone().oneshot(get("/domains")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(content_type.starts_with("text/html"), "{content_type}");

    // 未知 API 路径是 404 JSON
    let response = app.clone().oneshot(get("/api/nope")).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body = body_json(response).await;
    assert_eq!(body["error"]["code"], "NOT_FOUND");
}

#[tokio::test]
async fn data_persists_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    {
        let (app, state) = test_app(dir.path()).await;
        let _ = login(&app).await;
        sqlx::query("INSERT INTO settings (key, value) VALUES ('test.key', 'test-value')")
            .execute(&state.db)
            .await
            .unwrap();
        state.db.close().await;
    }

    // 重新打开同一个 DATA_DIR（模拟进程重启）
    let pool = db::open(dir.path()).await.unwrap();
    let logins: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM events WHERE message = '登录成功'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(logins, 1);
    let value: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'test.key'")
            .fetch_optional(&pool)
            .await
            .unwrap();
    assert_eq!(value.as_deref(), Some("test-value"));
    pool.close().await;

    // 迁移幂等：再开一次不报错
    let pool = db::open(dir.path()).await.unwrap();
    pool.close().await;
}

fn request_json(
    method: &str,
    uri: &str,
    cookie: &str,
    csrf: Option<&str>,
    body: &Value,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::COOKIE, cookie)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = csrf {
        builder = builder.header("X-CSRF-Token", token);
    }
    builder.body(Body::from(body.to_string())).unwrap()
}

fn delete_request(uri: &str, cookie: &str, csrf: &str) -> Request<Body> {
    Request::builder()
        .method("DELETE")
        .uri(uri)
        .header(header::COOKIE, cookie)
        .header("X-CSRF-Token", csrf)
        .body(Body::empty())
        .unwrap()
}

/// 等事件总条数持续 500ms 不变（后台 apply 失败会异步写事件）。
async fn wait_for_events_to_settle(app: &Router, cookie: &str) {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(8);
    let mut last_count = usize::MAX;
    let mut quiet_since = tokio::time::Instant::now();
    loop {
        let response = app
            .clone()
            .oneshot(get_as("/api/events?limit=100", cookie))
            .await
            .unwrap();
        let count = body_json(response)
            .await
            .as_array()
            .map(Vec::len)
            .unwrap_or(0);
        if count != last_count {
            last_count = count;
            quiet_since = tokio::time::Instant::now();
        } else if quiet_since.elapsed() >= std::time::Duration::from_millis(500) {
            return;
        }
        if tokio::time::Instant::now() >= deadline {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn settings_are_validated_and_token_is_write_only() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;

    // 默认值
    let response = app
        .clone()
        .oneshot(get_as("/api/settings", &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["frps"]["server_addr"], "");
    assert_eq!(body["frps"]["server_port"], 7000);
    assert_eq!(body["frps"]["auth_token_set"], false);
    assert_eq!(body["frps"]["login_fail_exit"], false);
    assert_eq!(body["acme"]["email"], "");
    assert_eq!(body["acme"]["staging"], false);
    assert_eq!(body["renew"]["days_before"], 30);
    // 首次尚未选择 frpc 版本：version 为空，需到「穿透服务」页选择后下载
    assert_eq!(body["frpc"]["version"], "");
    assert_eq!(body["frpc"]["user"], "");
    assert_eq!(body["frpc"]["transport"]["protocol"], "tcp");
    assert_eq!(body["frpc"]["transport"]["pool_count"], 0);
    assert_eq!(body["frpc"]["transport"]["tcp_mux"], true);
    assert_eq!(body["frpc"]["transport"]["heartbeat_interval"], 30);
    assert_eq!(body["frpc"]["transport"]["heartbeat_timeout"], 90);
    assert_eq!(body["frpc"]["transport"]["tls_enable"], true);
    assert_eq!(body["frpc"]["log"]["level"], "info");
    assert_eq!(
        body["frpc"]["download"]["bases"],
        json!(["http://127.0.0.1:1"])
    );
    // 测试夹具保存的自定义下载源相对内置默认值算自定义
    assert_eq!(body["frpc"]["download"]["customized"], true);
    assert_eq!(
        body["frpc"]["download"]["default_base"],
        "https://github.com/fatedier/frp/releases"
    );

    // 缺少 CSRF → 403
    let payload = json!({
        "frps": {"server_addr": "frps.example.com", "server_port": 7001, "auth_token": "s3cret-token", "login_fail_exit": true},
        "acme": {"email": "ops@example.com", "staging": true},
        "renew": {"days_before": 14},
        "frpc": {
            "user": "team-a",
            "transport": {"protocol": "quic", "pool_count": 4, "tcp_mux": false, "heartbeat_interval": 15, "heartbeat_timeout": 45, "tls_enable": false},
            "log": {"level": "debug"}
        }
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            None,
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // 正常保存：响应里绝不出现 token 明文
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(!text.contains("s3cret-token"), "响应里不应包含 token");
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["frps"]["server_addr"], "frps.example.com");
    assert_eq!(body["frps"]["server_port"], 7001);
    assert_eq!(body["frps"]["auth_token_set"], true);
    assert_eq!(body["frps"]["login_fail_exit"], true);
    assert_eq!(body["acme"]["email"], "ops@example.com");
    assert_eq!(body["acme"]["staging"], true);
    assert_eq!(body["renew"]["days_before"], 14);
    assert_eq!(body["frpc"]["user"], "team-a");
    assert_eq!(body["frpc"]["transport"]["protocol"], "quic");
    assert_eq!(body["frpc"]["transport"]["pool_count"], 4);
    assert_eq!(body["frpc"]["transport"]["tcp_mux"], false);
    assert_eq!(body["frpc"]["transport"]["heartbeat_interval"], 15);
    assert_eq!(body["frpc"]["transport"]["heartbeat_timeout"], 45);
    assert_eq!(body["frpc"]["transport"]["tls_enable"], false);
    assert_eq!(body["frpc"]["log"]["level"], "debug");
    assert!(body["frps"].get("auth_token").is_none());

    // 读取同样不泄露 token；留空 token 表示不修改
    let response = app
        .clone()
        .oneshot(get_as("/api/settings", &cookie))
        .await
        .unwrap();
    let body = body_json(response).await;
    assert_eq!(body["frps"]["auth_token_set"], true);
    assert!(body["frps"].get("auth_token").is_none());

    let keep = json!({"frps": {"auth_token": "", "server_addr": "frps2.example.com"}});
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &keep,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["frps"]["server_addr"], "frps2.example.com");
    assert_eq!(body["frps"]["auth_token_set"], true);
    assert_eq!(body["frps"]["login_fail_exit"], true);

    // 校验失败
    for bad in [
        json!({"frps": {"server_port": 0}}),
        json!({"frps": {"server_addr": "https://frps.example.com"}}),
        json!({"acme": {"email": "not-an-email"}}),
        json!({"renew": {"days_before": 0}}),
        json!({"frpc": {"version": "../etc"}}),
        json!({"frpc": {"version": "0.61.2-rc1"}}),
        json!({"frpc": {"version": "env"}}),
        json!({"frpc": {"user": "has space"}}),
        json!({"frpc": {"transport": {"protocol": "ftp"}}}),
        json!({"frpc": {"transport": {"pool_count": -1}}}),
        json!({"frpc": {"transport": {"heartbeat_interval": 0}}}),
        json!({"frpc": {"transport": {"heartbeat_timeout": 0}}}),
        json!({"frpc": {"log": {"level": "verbose"}}}),
    ] {
        let response = app
            .clone()
            .oneshot(request_json(
                "PUT",
                "/api/settings",
                &cookie,
                Some(&csrf),
                &bad,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "payload {bad}");
        let body = body_json(response).await;
        assert_eq!(body["error"]["code"], "BAD_REQUEST");
    }

    // 允许先选中尚未安装的托管版本：随后触发的 apply 会自动下载安装（此处下载源不可达 → 明确报错）
    let select_missing = json!({"frpc": {"version": "0.61.2"}});
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &select_missing,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["frpc"]["version"], "0.61.2");
    let stored: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'frpc.version'")
            .fetch_optional(&state.db)
            .await
            .unwrap();
    assert_eq!(stored.as_deref(), Some("0.61.2"));
    let response = app
        .clone()
        .oneshot(get_as("/api/frpc/versions", &cookie))
        .await
        .unwrap();
    let body = body_json(response).await;
    assert_eq!(body["active"], "0.61.2");
    let active = body["versions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["active"] == true)
        .unwrap();
    assert_eq!(active["version"], "0.61.2");
    assert_eq!(active["installed"], false);
    let mut last_apply = None;
    for _ in 0..150 {
        if let Some(apply) = state.frpc.status().last_apply
            && apply.message.contains("自动安装 frpc 0.61.2")
        {
            last_apply = Some(apply);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }
    let apply = last_apply.expect("后台 apply 应留下自动安装失败记录");
    assert!(!apply.ok);
    assert!(
        apply.message.contains("自动安装 frpc 0.61.2 失败"),
        "{}",
        apply.message
    );
    assert!(!state.frpc.status().installed);
    // 切回默认版本后再检查事件记录
    let back = json!({"frpc": {"version": "0.68.0"}});
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &back,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    // 更新有事件记录，且不含 token
    let response = app
        .clone()
        .oneshot(get_as("/api/events?limit=20", &cookie))
        .await
        .unwrap();
    let events = body_json(response).await;
    let updates: Vec<&Value> = events
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| {
            event["message"]
                .as_str()
                .unwrap_or("")
                .starts_with("更新设置")
        })
        .collect();
    assert!(!updates.is_empty());
    assert!(
        updates
            .iter()
            .all(|event| !event["message"].as_str().unwrap().contains("s3cret-token"))
    );
    assert!(
        events.as_array().unwrap().iter().any(|event| {
            event["message"]
                .as_str()
                .unwrap_or("")
                .contains("已选择 frpc 版本 0.61.2（未安装，应用或重启时自动下载安装）")
        }),
        "应记录选择未安装版本的提示"
    );
    let selected = events
        .as_array()
        .unwrap()
        .iter()
        .find(|event| {
            event["message"]
                .as_str()
                .unwrap_or("")
                .starts_with("已选择 frpc 版本 0.61.2")
        })
        .expect("应有一条选择 frpc 版本的事件");
    assert_eq!(
        selected["message_en"],
        "Selected frpc version 0.61.2 (not installed; downloaded and installed automatically on apply or restart)"
    );
}

#[tokio::test]
async fn settings_env_view_is_read_only_and_never_leaks_secrets() {
    let dir = tempfile::tempdir().unwrap();
    // 即使环境里还留着旧的 ALI_KEY / ALI_SECRET / ACME_STAGING 等变量，也不再被读取（配置只认系统设置）
    let (app, state) = test_app_with(
        dir.path(),
        &[
            ("ALI_KEY", "test-env-key-ignored"),
            ("ALI_SECRET", "test-env-secret-ignored"),
            ("ACME_STAGING", "true"),
            ("ACME_EMAIL", "env@example.com"),
            ("RENEW_DAYS", "7"),
            ("CHECK_INTERVAL", "30m"),
        ],
    )
    .await;
    let (cookie, _csrf) = login(&app).await;
    let response = app
        .clone()
        .oneshot(get_as("/api/settings", &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(
        !text.contains(SECRET),
        "响应里不应包含 SESSION_SECRET：{text}"
    );
    assert!(!text.contains(PASSWORD), "响应里不应包含管理员密码：{text}");
    assert!(!text.contains("test-env-key-ignored"), "{text}");
    assert!(!text.contains("test-env-secret-ignored"), "{text}");
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["env"]["listen_addr"], "0.0.0.0:8100");
    assert_eq!(body["env"]["admin_user"], "admin");
    assert_eq!(body["env"]["data_dir"], dir.path().to_str().unwrap());
    assert_eq!(body["env"]["base_path"], "");
    assert_eq!(body["env"]["ali_key_set"], false);
    assert_eq!(body["env"]["ali_secret_set"], false);
    assert_eq!(body["env"]["ali_source"], "none");
    assert_eq!(body["env"]["cert_provider_ready"], false);
    assert_eq!(body["env"]["check_interval_secs"], 12 * 3600);
    assert_eq!(body["renew"]["days_before"], 30);
    assert_eq!(body["acme"]["staging"], false);
    assert_eq!(body["acme"]["email"], "");
    // 密钥只给「是否已设置」，不出现任何值字段
    assert!(body["env"].get("ali_key").is_none());
    assert!(body["env"].get("ali_secret").is_none());
    assert!(body["env"].get("session_secret").is_none());
    state.frpc.shutdown().await;

    // 在系统设置保存云凭证：签发可用，响应里依然没有密钥明文
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;
    let payload = json!({
        "cloud": { "aliyun": { "key": "test-ali-key-value", "secret": "test-ali-secret-value" } }
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .clone()
        .oneshot(get_as("/api/settings", &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    for secret in ["test-ali-key-value", "test-ali-secret-value"] {
        assert!(!text.contains(secret), "响应里不应包含 {secret}：{text}");
    }
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["env"]["ali_key_set"], true);
    assert_eq!(body["env"]["ali_secret_set"], true);
    assert_eq!(body["env"]["ali_source"], "settings");
    assert_eq!(body["env"]["cert_provider_ready"], true);
    state.frpc.shutdown().await;
}

#[tokio::test]
async fn settings_cloud_credentials_and_check_interval_update_without_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;

    let response = app
        .clone()
        .oneshot(get_as("/api/settings", &cookie))
        .await
        .unwrap();
    let body = body_json(response).await;
    assert_eq!(body["renew"]["check_interval_secs"], 12 * 3600);
    assert_eq!(body["env"]["ali_source"], "none");
    assert_eq!(body["env"]["tencent_source"], "none");
    assert_eq!(body["env"]["cert_provider_ready"], false);

    // 非法输入被拒绝
    for bad in [
        json!({"renew": {"check_interval_secs": 30}}),
        json!({"renew": {"check_interval_secs": 8 * 86400}}),
        json!({"cloud": {"aliyun": {"key": "bad key"}}}),
        json!({"cloud": {"tencent": {"secret_key": "bad\nkey"}}}),
    ] {
        let response = app
            .clone()
            .oneshot(request_json(
                "PUT",
                "/api/settings",
                &cookie,
                Some(&csrf),
                &bad,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "payload {bad}");
    }

    // 在系统设置里保存云凭证与检查间隔：立即生效，无需重启
    let payload = json!({
        "renew": { "check_interval_secs": 3600 },
        "cloud": {
            "aliyun": { "key": "test-ali-ak-value", "secret": "test-ali-sk-value" },
            "tencent": { "secret_id": "AKIDtestvalue", "secret_key": "test-tx-sk-value" }
        }
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    for secret in [
        "test-ali-ak-value",
        "test-ali-sk-value",
        "AKIDtestvalue",
        "test-tx-sk-value",
    ] {
        assert!(
            !text.contains(secret),
            "响应里不应回显凭证 {secret}：{text}"
        );
    }
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["env"]["ali_key_set"], true);
    assert_eq!(body["env"]["ali_secret_set"], true);
    assert_eq!(body["env"]["ali_source"], "settings");
    assert_eq!(body["env"]["tencent_secret_id_set"], true);
    assert_eq!(body["env"]["tencent_secret_key_set"], true);
    assert_eq!(body["env"]["tencent_source"], "settings");
    assert_eq!(body["env"]["cert_provider_ready"], true);
    assert_eq!(body["env"]["dns_providers"], json!(["aliyun", "tencent"]));
    assert_eq!(body["renew"]["check_interval_secs"], 3600);
    assert_eq!(body["env"]["check_interval_secs"], 3600);
    assert!(state.certs.has_provider());

    // 保存其他设置不会覆盖已存的云凭证（DB 持久化生效）
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &json!({"acme": {"email": "ops@example.com"}}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .clone()
        .oneshot(get_as("/api/settings", &cookie))
        .await
        .unwrap();
    let body = body_json(response).await;
    assert_eq!(body["env"]["ali_key_set"], true);
    assert_eq!(body["env"]["tencent_ready"], true);
    assert_eq!(body["renew"]["check_interval_secs"], 3600);

    // 事件日志不含密钥值
    let response = app
        .clone()
        .oneshot(get_as("/api/events?limit=30", &cookie))
        .await
        .unwrap();
    let events = body_json(response).await;
    let event_text = events.to_string();
    assert!(!event_text.contains("test-ali-sk-value"));
    assert!(!event_text.contains("test-tx-sk-value"));
    assert!(events.as_array().unwrap().iter().any(|event| {
        event["message"]
            .as_str()
            .unwrap_or("")
            .contains("cloud.aliyun")
    }));

    // 清除阿里云凭证：腾讯云仍可用
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &json!({"cloud": {"aliyun": {"clear": true}}}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["env"]["ali_key_set"], false);
    assert_eq!(body["env"]["ali_secret_set"], false);
    assert_eq!(body["env"]["ali_source"], "settings");
    assert_eq!(body["env"]["dns_providers"], json!(["tencent"]));
    assert_eq!(body["env"]["cert_provider_ready"], true);
    assert!(state.certs.has_provider());

    // 清除腾讯云凭证：签发不可用
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &json!({"cloud": {"tencent": {"clear": true}}}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["env"]["cert_provider_ready"], false);
    assert_eq!(body["env"]["dns_providers"], json!([]));
    assert!(!state.certs.has_provider());
    state.frpc.shutdown().await;
}

/// 本地 Webhook 接收端：记录 POST 过来的 JSON 请求体，返回 200 `{"ok":true}`。
async fn spawn_webhook_mock() -> (String, Arc<Mutex<Vec<Value>>>) {
    let seen: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    async fn handler(
        axum::extract::State(seen): axum::extract::State<Arc<Mutex<Vec<Value>>>>,
        axum::Json(body): axum::Json<Value>,
    ) -> axum::Json<Value> {
        seen.lock().unwrap().push(body);
        axum::Json(json!({ "ok": true }))
    }
    let router = Router::new()
        .route("/hook", axum::routing::post(handler))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{addr}/hook"), seen)
}

#[tokio::test]
async fn settings_notify_webhook_is_write_only_and_test_endpoint_sends() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;
    let (hook_url, seen) = spawn_webhook_mock().await;
    let token = "test-webhook-token-xyz";

    let body = body_json(
        app.clone()
            .oneshot(get_as("/api/settings", &cookie))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["notify"]["webhook_set"], false);
    assert_eq!(body["notify"]["retention_days"], 90);

    // 未配置时发送测试返回 400；缺 CSRF 返回 403
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/notify/test",
            &cookie,
            Some(&csrf),
            &json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(
        body_json(response).await["error"]["message"]
            .as_str()
            .unwrap()
            .contains("尚未配置")
    );
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/notify/test",
            &cookie,
            None,
            &json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // 非法输入被拒绝
    for bad in [
        json!({"notify": {"webhook_url": "ftp://hooks.example.com/x"}}),
        json!({"notify": {"webhook_url": "not a url"}}),
        json!({"notify": {"events_retention_days": 0}}),
        json!({"notify": {"events_retention_days": 3651}}),
    ] {
        let response = app
            .clone()
            .oneshot(request_json(
                "PUT",
                "/api/settings",
                &cookie,
                Some(&csrf),
                &bad,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "payload {bad}");
    }

    // 保存 Webhook 地址（带 token 查询参数）与事件保留天数：地址只写不读
    let url = format!("{hook_url}?access_token={token}");
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &json!({"notify": {"webhook_url": url, "events_retention_days": 30}}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(!text.contains(token), "响应不应回显 Webhook token：{text}");
    assert!(
        !text.contains(&hook_url),
        "响应不应回显 Webhook 地址：{text}"
    );
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["notify"]["webhook_set"], true);
    assert_eq!(body["notify"]["retention_days"], 30);

    // GET 设置与事件日志同样不泄露地址 / token
    let response = app
        .clone()
        .oneshot(get_as("/api/settings", &cookie))
        .await
        .unwrap();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(!text.contains(token) && !text.contains(&hook_url), "{text}");
    let response = app
        .clone()
        .oneshot(get_as("/api/events?limit=50", &cookie))
        .await
        .unwrap();
    let events_text = body_json(response).await.to_string();
    assert!(
        !events_text.contains(token) && !events_text.contains(&hook_url),
        "{events_text}"
    );

    // 发送测试通知：发到本地 mock（通用 Webhook JSON）
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/notify/test",
            &cookie,
            Some(&csrf),
            &json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["ok"], true);
    assert_eq!(body["platform"], "通用 Webhook");
    let received = seen.lock().unwrap().clone();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0]["source"], "frpcert");
    assert_eq!(received[0]["title"], "测试通知");
    assert!(received[0]["message"].as_str().unwrap().contains("FrpCert"));

    // 清除后 webhook_set=false
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &json!({"notify": {"clear": true}}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await["notify"]["webhook_set"], false);

    wait_for_events_to_settle(&app, &cookie).await;
    state.frpc.shutdown().await;
}

#[tokio::test]
async fn notifier_dispatches_new_matching_events_and_never_leaks_webhook() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;
    let (hook_url, seen) = spawn_webhook_mock().await;
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &json!({"notify": {"webhook_url": format!("{hook_url}?access_token=dispatch-secret")}}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    // 首次运行只初始化游标，不补发历史事件
    assert_eq!(state.notifier.dispatch_pending().await, 0);
    assert!(seen.lock().unwrap().is_empty());

    // 不命中规则的事件不发
    db::log_event(
        &state.db,
        None,
        "info",
        "更新设置：acme.email",
        "Updated settings: acme.email",
    )
    .await;
    assert_eq!(state.notifier.dispatch_pending().await, 1);
    assert!(seen.lock().unwrap().is_empty());

    // 命中规则：error / 证书签发成功 / 证书到期提醒
    db::log_event(
        &state.db,
        None,
        "error",
        "证书同步失败：阿里云 CDN（a.example.com）：模拟错误",
        "Certificate sync failed: Alibaba Cloud CDN (a.example.com): mock error",
    )
    .await;
    db::log_event(
        &state.db,
        None,
        "info",
        "证书签发成功：a.example.com（颁发者 Test，有效期至 2027-03-27）",
        "Certificate issued: a.example.com (issuer Test, valid until 2027-03-27)",
    )
    .await;
    db::log_event(
        &state.db,
        None,
        "warn",
        "证书到期提醒：b.example.com 即将到期（剩余 3 天，到期时间 2026-12-30）",
        "Certificate expiry reminder: b.example.com expires soon (3 day(s) left, expires 2026-12-30)",
    )
    .await;
    db::log_event(
        &state.db,
        None,
        "warn",
        "登录失败（用户名：admin）",
        "Login failed (username: admin)",
    )
    .await;
    assert_eq!(state.notifier.dispatch_pending().await, 4);
    let received = seen.lock().unwrap().clone();
    assert_eq!(received.len(), 3, "{received:?}");
    assert_eq!(received[0]["level"], "error");
    assert_eq!(received[0]["title"], "系统告警");
    assert!(
        received[0]["message"]
            .as_str()
            .unwrap()
            .contains("模拟错误")
    );
    assert_eq!(received[1]["title"], "证书签发成功");
    assert_eq!(received[1]["level"], "info");
    assert_eq!(received[2]["title"], "证书到期提醒");
    assert_eq!(received[2]["level"], "warn");

    // 再调用不会重复发送
    assert_eq!(state.notifier.dispatch_pending().await, 0);
    assert_eq!(seen.lock().unwrap().len(), 3);

    // 发送失败：写 warn 事件且不泄露 URL / token，不形成通知风暴
    frpcert::settings::set_value(
        &state.db,
        frpcert::settings::KEY_NOTIFY_WEBHOOK_URL,
        "http://127.0.0.1:1/unreachable?access_token=dead-token",
    )
    .await
    .unwrap();
    db::log_event(
        &state.db,
        None,
        "error",
        "frpc 应用失败：模拟",
        "frpc apply failed: mock",
    )
    .await;
    state.notifier.dispatch_pending().await;
    state.notifier.dispatch_pending().await;
    let messages: Vec<String> =
        sqlx::query_scalar("SELECT message FROM events ORDER BY id DESC LIMIT 10")
            .fetch_all(&state.db)
            .await
            .unwrap();
    let fail_msg = messages
        .iter()
        .find(|m| m.contains("通知发送失败"))
        .expect("应记录通知发送失败事件");
    assert!(fail_msg.contains("通用 Webhook"), "{fail_msg}");
    assert!(
        !fail_msg.contains("127.0.0.1") && !fail_msg.contains("dead-token"),
        "{fail_msg}"
    );
    assert_eq!(seen.lock().unwrap().len(), 3, "失败事件不应再次触发通知");
    state.frpc.shutdown().await;
}

#[tokio::test]
async fn domains_crud_validation_and_events() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _state) = test_app(dir.path()).await;

    let response = app.clone().oneshot(get("/api/domains")).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let (cookie, csrf) = login(&app).await;

    // 非法输入
    for bad in [
        json!({"domain": "https://app.example.com", "local_addr": "127.0.0.1:8080"}),
        json!({"domain": "app", "local_addr": "127.0.0.1:8080"}),
        json!({"domain": "app.example.com", "local_addr": "not-an-addr"}),
        json!({"domain": "*.example.com", "local_addr": "127.0.0.1:8080"}),
        json!({"domain": "app.example.com", "local_addr": "127.0.0.1:8080", "extra_domains": "bad domain"}),
    ] {
        let response = app
            .clone()
            .oneshot(request_json(
                "POST",
                "/api/domains",
                &cookie,
                Some(&csrf),
                &bad,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "payload {bad}");
        let body = body_json(response).await;
        assert_eq!(body["error"]["code"], "BAD_REQUEST");
    }

    // 新增：域名 / 附加域名 / Host 改写都会被规范化
    let payload = json!({
        "domain": " App.Example.com ",
        "extra_domains": "*.Example.com, app.example.com, b.example.com",
        "local_addr": "127.0.0.1:8080",
        "host_header_rewrite": "App.Internal"
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = body_json(response).await;
    let id = created["id"].as_i64().unwrap();
    assert_eq!(created["domain"], "app.example.com");
    assert_eq!(created["extra_domains"], "*.example.com,b.example.com");
    assert_eq!(created["local_addr"], "127.0.0.1:8080");
    assert_eq!(created["host_header_rewrite"], "app.internal");
    assert_eq!(created["enabled"], true);
    assert_eq!(created["cert"]["status"], "missing");
    assert_eq!(created["cert"]["days_left"], Value::Null);

    // 重复域名（大小写不敏感）→ 409
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &json!({"domain": "APP.example.com", "local_addr": "127.0.0.1:9090"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = body_json(response).await;
    assert_eq!(body["error"]["code"], "CONFLICT");

    // 列表
    let response = app
        .clone()
        .oneshot(get_as("/api/domains", &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let list = body_json(response).await;
    assert_eq!(list.as_array().unwrap().len(), 1);

    // 编辑：停用 + 改后端地址
    let edit = json!({
        "domain": "app.example.com",
        "extra_domains": "*.example.com,b.example.com",
        "local_addr": "127.0.0.1:9090",
        "host_header_rewrite": "app.internal",
        "enabled": false
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{id}"),
            &cookie,
            Some(&csrf),
            &edit,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let updated = body_json(response).await;
    assert_eq!(updated["enabled"], false);
    assert_eq!(updated["local_addr"], "127.0.0.1:9090");
    assert_eq!(updated["cert"]["status"], "missing");

    // 再建一个域名，然后尝试把第一个改成冲突域名 → 409
    let second = json!({"domain": "other.example.com", "local_addr": "127.0.0.1:7000"});
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &second,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let second_id = body_json(response).await["id"].as_i64().unwrap();
    let conflict_edit = json!({
        "domain": "other.example.com",
        "extra_domains": "",
        "local_addr": "127.0.0.1:9090",
        "host_header_rewrite": "",
        "enabled": true
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{id}"),
            &cookie,
            Some(&csrf),
            &conflict_edit,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);

    // 修改不存在的域名 → 404
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/domains/9999",
            &cookie,
            Some(&csrf),
            &edit,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // 证书详情：没有证书文件 → 404
    let response = app
        .clone()
        .oneshot(get_as(&format!("/api/domains/{id}/cert"), &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // 没有 CSRF 的删除 → 403
    let request = Request::builder()
        .method("DELETE")
        .uri(format!("/api/domains/{id}"))
        .header(header::COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // 删除第一个（默认保留证书文件）
    let cert_dir = dir.path().join("certs").join("app.example.com");
    std::fs::create_dir_all(&cert_dir).unwrap();
    std::fs::write(cert_dir.join("cert.pem"), "placeholder").unwrap();
    let response = app
        .clone()
        .oneshot(delete_request(
            &format!("/api/domains/{id}?delete_certs=0"),
            &cookie,
            &csrf,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["deleted_files"], false);
    assert!(cert_dir.exists(), "delete_certs=0 应保留证书文件");

    // 删除第二个（同时删证书目录）
    let cert_dir2 = dir.path().join("certs").join("other.example.com");
    std::fs::create_dir_all(&cert_dir2).unwrap();
    std::fs::write(cert_dir2.join("cert.pem"), "placeholder").unwrap();
    let response = app
        .clone()
        .oneshot(delete_request(
            &format!("/api/domains/{second_id}?delete_certs=1"),
            &cookie,
            &csrf,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["deleted_files"], true);
    assert!(!cert_dir2.exists());

    // 列表为空
    let response = app
        .clone()
        .oneshot(get_as("/api/domains", &cookie))
        .await
        .unwrap();
    assert_eq!(body_json(response).await.as_array().unwrap().len(), 0);

    // 事件：新增 / 修改 / 删除都有记录，且可按 level 过滤
    let response = app
        .clone()
        .oneshot(get_as("/api/events?limit=50", &cookie))
        .await
        .unwrap();
    let events = body_json(response).await;
    let messages: Vec<String> = events
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["message"].as_str().unwrap_or("").to_string())
        .collect();
    assert!(
        messages
            .iter()
            .any(|m| m.starts_with("新增域名 app.example.com"))
    );
    assert!(
        messages
            .iter()
            .any(|m| m.starts_with("修改域名 app.example.com"))
    );
    assert!(
        messages
            .iter()
            .any(|m| m.starts_with("删除域名 app.example.com"))
    );
    assert!(messages.iter().any(|m| m.contains("同时删除证书文件")));

    let response = app
        .clone()
        .oneshot(get_as("/api/events?level=warn", &cookie))
        .await
        .unwrap();
    let events = body_json(response).await;
    assert!(
        events
            .as_array()
            .unwrap()
            .iter()
            .all(|event| event["level"] == "warn")
    );
}

#[tokio::test]
async fn events_pagination_uses_before_id_cursor() {
    let dir = tempfile::tempdir().unwrap();
    // 预置托管 frpc 占位文件：后台 apply 会停在「未配置 frps」，不额外写事件，保证事件基准稳定
    let managed = dir.path().join("frpc/versions/0.68.0/frpc");
    std::fs::create_dir_all(managed.parent().unwrap()).unwrap();
    std::fs::write(&managed, "#!/bin/sh\nexit 0\n").unwrap();
    let (app, _state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;

    // 登录 1 条 + 新增 5 个域名 5 条事件
    for i in 0..5 {
        let payload =
            json!({"domain": format!("d{i}.example.com"), "local_addr": "127.0.0.1:8080"});
        let response = app
            .clone()
            .oneshot(request_json(
                "POST",
                "/api/domains",
                &cookie,
                Some(&csrf),
                &payload,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CREATED);
    }

    // 一次性取全部，作为分页结果的基准
    let response = app
        .clone()
        .oneshot(get_as("/api/events?limit=100", &cookie))
        .await
        .unwrap();
    let all = body_json(response).await;
    let all_ids: Vec<i64> = all
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["id"].as_i64().unwrap())
        .collect();
    assert_eq!(all_ids.len(), 6);

    // 用 limit=2 从新到旧翻页，拼接结果应与一次取全部完全一致
    let mut paged_ids: Vec<i64> = Vec::new();
    let mut before_id: Option<i64> = None;
    loop {
        let uri = match before_id {
            Some(cursor) => format!("/api/events?limit=2&before_id={cursor}"),
            None => "/api/events?limit=2".to_string(),
        };
        let response = app.clone().oneshot(get_as(&uri, &cookie)).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let page = body_json(response).await;
        let page_ids: Vec<i64> = page
            .as_array()
            .unwrap()
            .iter()
            .map(|event| event["id"].as_i64().unwrap())
            .collect();
        if page_ids.is_empty() {
            break;
        }
        assert!(page_ids.len() <= 2);
        // 每页内部严格递减，且都小于上一页游标
        assert!(page_ids.windows(2).all(|pair| pair[0] > pair[1]));
        if let Some(cursor) = before_id {
            assert!(page_ids.iter().all(|id| *id < cursor));
        }
        before_id = page_ids.last().copied();
        paged_ids.extend(page_ids);
    }
    assert_eq!(paged_ids, all_ids);

    // 游标 + 过滤条件（域名 / 级别）一起生效
    let response = app
        .clone()
        .oneshot(get_as("/api/events?limit=100&domain_id=1", &cookie))
        .await
        .unwrap();
    let domain_events = body_json(response).await;
    let domain_event_ids: Vec<i64> = domain_events
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["id"].as_i64().unwrap())
        .collect();
    assert_eq!(domain_event_ids.len(), 1);
    let response = app
        .clone()
        .oneshot(get_as(
            &format!("/api/events?domain_id=1&before_id={}", domain_event_ids[0]),
            &cookie,
        ))
        .await
        .unwrap();
    assert_eq!(body_json(response).await.as_array().unwrap().len(), 0);

    let response = app
        .clone()
        .oneshot(get_as("/api/events?limit=100&level=warn", &cookie))
        .await
        .unwrap();
    assert_eq!(body_json(response).await.as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn cert_endpoint_returns_metadata_from_cert_file() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;

    let payload = json!({"domain": "cert.example.com", "local_addr": "127.0.0.1:8080"});
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    let created = body_json(response).await;
    let id = created["id"].as_i64().unwrap();

    // 没有证书文件 → 404
    let response = app
        .clone()
        .oneshot(get_as(&format!("/api/domains/{id}/cert"), &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // 放入一张自签证书（rcgen 默认有效期到 4096 年）
    let cert_dir = dir.path().join("certs").join("cert.example.com");
    std::fs::create_dir_all(&cert_dir).unwrap();
    let key = rcgen::KeyPair::generate().unwrap();
    let params = rcgen::CertificateParams::new(vec!["cert.example.com".to_string()]).unwrap();
    std::fs::write(
        cert_dir.join("cert.pem"),
        params.self_signed(&key).unwrap().pem(),
    )
    .unwrap();

    let response = app
        .clone()
        .oneshot(get_as(&format!("/api/domains/{id}/cert"), &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let cert = body_json(response).await;
    assert_eq!(cert["status"], "valid");
    assert_eq!(cert["san"], json!(["cert.example.com"]));
    assert!(cert["issuer"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(cert["serial"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(cert["days_left"].as_i64().unwrap() > 30);
    assert!(cert.get("privkey").is_none());
    assert!(cert.get("private_key").is_none());

    // 列表里的证书状态同步更新
    let response = app
        .clone()
        .oneshot(get_as("/api/domains", &cookie))
        .await
        .unwrap();
    let list = body_json(response).await;
    assert_eq!(list[0]["cert"]["status"], "valid");
    assert_eq!(list[0]["cert"]["san"], json!(["cert.example.com"]));
}

#[tokio::test]
async fn uploaded_cert_domains_create_replace_and_switch_source() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;

    let make_cert = |names: &[&str], not_after: (i32, u8, u8)| -> (String, String) {
        let key = rcgen::KeyPair::generate().unwrap();
        let mut params =
            rcgen::CertificateParams::new(names.iter().map(|s| s.to_string()).collect::<Vec<_>>())
                .unwrap();
        params.not_before = rcgen::date_time_ymd(2026, 1, 1);
        params.not_after = rcgen::date_time_ymd(not_after.0, not_after.1, not_after.2);
        let cert = params.self_signed(&key).unwrap().pem();
        (cert, key.serialize_pem())
    };

    // 自定义上传需要登录 + CSRF
    let response = app
        .clone()
        .oneshot(post_json(
            "/api/domains",
            &json!({"domain": "upload.example.com", "local_addr": "127.0.0.1:8080"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/domains")
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({
                        "domain": "upload.example.com", "local_addr": "127.0.0.1:8080",
                        "cert_source": "upload", "cert_pem": "x", "key_pem": "y"
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let (cert, key) = make_cert(
        &["upload.example.com", "www.upload.example.com"],
        (2030, 1, 1),
    );

    // 非法输入：缺证书 / 缺私钥 / 私钥不匹配 / SAN 不覆盖 / 不支持的证书方式 / 自动签发却带证书
    for (label, payload, needle) in [
        (
            "upload 缺少 pem",
            json!({"domain": "upload.example.com", "local_addr": "127.0.0.1:8080", "cert_source": "upload"}),
            "证书内容不能为空",
        ),
        (
            "缺少私钥",
            json!({"domain": "upload.example.com", "local_addr": "127.0.0.1:8080", "cert_source": "upload", "cert_pem": cert}),
            "私钥内容不能为空",
        ),
        (
            "SAN 不覆盖",
            json!({"domain": "other.example.com", "local_addr": "127.0.0.1:8080", "cert_source": "upload", "cert_pem": cert, "key_pem": key}),
            "未覆盖",
        ),
        (
            "未知证书方式",
            json!({"domain": "upload.example.com", "local_addr": "127.0.0.1:8080", "cert_source": "selfsigned"}),
            "证书方式只能是",
        ),
        (
            "自动签发却带证书",
            json!({"domain": "upload.example.com", "local_addr": "127.0.0.1:8080", "cert_source": "acme", "cert_pem": cert, "key_pem": key}),
            "不要提交证书内容",
        ),
    ] {
        let response = app
            .clone()
            .oneshot(request_json(
                "POST",
                "/api/domains",
                &cookie,
                Some(&csrf),
                &payload,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{label}");
        let body = body_json(response).await;
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap_or("")
                .contains(needle),
            "{label}: {body}"
        );
    }
    let (_, other_key) = make_cert(&["upload.example.com"], (2030, 1, 1));
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &json!({
                "domain": "upload.example.com", "local_addr": "127.0.0.1:8080",
                "cert_source": "upload", "cert_pem": cert, "key_pem": other_key
            }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(
        body_json(response).await["error"]["message"]
            .as_str()
            .unwrap()
            .contains("不匹配")
    );
    // 校验失败不应留下域名记录
    let response = app
        .clone()
        .oneshot(get_as("/api/domains", &cookie))
        .await
        .unwrap();
    assert_eq!(body_json(response).await.as_array().unwrap().len(), 0);

    // 用自定义上传新增域名：立即有效、证书文件落盘、来源为 upload
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &json!({
                "domain": " Upload.Example.com ",
                "extra_domains": "www.upload.example.com",
                "local_addr": "127.0.0.1:8080",
                "cert_source": "upload",
                "cert_pem": cert,
                "key_pem": key
            }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = body_json(response).await;
    let id = created["id"].as_i64().unwrap();
    assert_eq!(created["domain"], "upload.example.com");
    assert_eq!(created["cert"]["cert_source"], "upload");
    assert_eq!(created["cert"]["status"], "valid");
    assert!(created["cert"]["days_left"].as_i64().unwrap() > 0);
    assert_eq!(
        created["cert"]["san"],
        json!(["upload.example.com", "www.upload.example.com"])
    );
    assert!(created.get("key_pem").is_none());
    let cert_dir = dir.path().join("certs").join("upload.example.com");
    assert!(cert_dir.join("fullchain.pem").is_file());
    assert!(cert_dir.join("cert.pem").is_file());
    assert!(cert_dir.join("chain.pem").is_file());
    assert!(cert_dir.join("privkey.pem").is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(cert_dir.join("privkey.pem"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    // 自定义证书不支持「立即续签」
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            &format!("/api/domains/{id}/renew"),
            &cookie,
            Some(&csrf),
            &json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(
        body_json(response).await["error"]["message"]
            .as_str()
            .unwrap()
            .contains("不支持自动续签")
    );

    // 编辑时不能直接带证书内容；也不能把 acme 域名直接改成 upload
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{id}"),
            &cookie,
            Some(&csrf),
            &json!({"domain": "upload.example.com", "local_addr": "127.0.0.1:8080", "cert_pem": cert}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &json!({"domain": "acme.example.com", "local_addr": "127.0.0.1:8080"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let acme = body_json(response).await;
    let acme_id = acme["id"].as_i64().unwrap();
    assert_eq!(acme["cert"]["cert_source"], "acme");
    assert_eq!(acme["cert"]["status"], "missing");
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{acme_id}"),
            &cookie,
            Some(&csrf),
            &json!({"domain": "acme.example.com", "local_addr": "127.0.0.1:8080", "cert_source": "upload"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert!(
        body_json(response).await["error"]["message"]
            .as_str()
            .unwrap()
            .contains("上传证书")
    );

    // 替换证书：改 SAN 后重新上传（先改附加域名 → 提示重新上传；再上传覆盖）
    let (cert2, key2) = make_cert(
        &[
            "upload.example.com",
            "www.upload.example.com",
            "api.upload.example.com",
        ],
        (2031, 1, 1),
    );
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{id}"),
            &cookie,
            Some(&csrf),
            &json!({
                "domain": "upload.example.com",
                "extra_domains": "www.upload.example.com,api.upload.example.com",
                "local_addr": "127.0.0.1:8080"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let edited = body_json(response).await;
    assert_eq!(edited["cert"]["cert_source"], "upload");
    assert_eq!(edited["cert"]["status"], "error");
    assert!(
        edited["cert"]["last_error"]
            .as_str()
            .unwrap()
            .contains("重新上传")
    );

    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{id}/cert"),
            &cookie,
            Some(&csrf),
            &json!({"cert_pem": cert2, "key_pem": key2}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let replaced = body_json(response).await;
    assert_eq!(replaced["cert"]["cert_source"], "upload");
    assert_eq!(replaced["cert"]["status"], "valid");
    assert_eq!(replaced["cert"]["last_error"], Value::Null);
    assert_eq!(
        replaced["cert"]["san"],
        json!([
            "upload.example.com",
            "www.upload.example.com",
            "api.upload.example.com"
        ])
    );

    // 上传接口同样校验：不匹配的私钥 400 且不破坏已有证书
    let (_, wrong_key) = make_cert(&["upload.example.com"], (2031, 1, 1));
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{id}/cert"),
            &cookie,
            Some(&csrf),
            &json!({"cert_pem": cert2, "key_pem": wrong_key}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let response = app
        .clone()
        .oneshot(get_as(&format!("/api/domains/{id}/cert"), &cookie))
        .await
        .unwrap();
    assert_eq!(body_json(response).await["status"], "valid");

    // 给 acme 域名上传自定义证书 → 来源切到 upload；再通过 PUT 切回自动签发
    let (acme_cert, acme_key) = make_cert(&["acme.example.com"], (2030, 1, 1));
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{acme_id}/cert"),
            &cookie,
            Some(&csrf),
            &json!({"cert_pem": acme_cert, "key_pem": acme_key}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let uploaded = body_json(response).await;
    assert_eq!(uploaded["cert"]["cert_source"], "upload");
    assert_eq!(uploaded["cert"]["status"], "valid");
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{acme_id}"),
            &cookie,
            Some(&csrf),
            &json!({"domain": "acme.example.com", "local_addr": "127.0.0.1:8080", "cert_source": "acme"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let switched = body_json(response).await;
    assert_eq!(switched["cert"]["cert_source"], "acme");
    // 没有配置签发凭证时只是留在 acme 来源，已有证书文件仍然有效
    assert_eq!(switched["cert"]["status"], "valid");

    // 事件不含私钥内容
    let response = app
        .clone()
        .oneshot(get_as("/api/events?limit=100", &cookie))
        .await
        .unwrap();
    let events = body_json(response).await;
    let text = events.to_string();
    assert!(!text.contains("PRIVATE KEY"));
    assert!(text.contains("自定义上传证书"));
}

#[cfg(unix)]
#[tokio::test]
async fn frpc_endpoints_report_status_and_apply() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("frpc/versions/0.68.0/frpc");
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(
        &bin,
        "#!/bin/sh\nif [ \"$1\" = \"-v\" ]; then echo 0.68.0; exit 0; fi\n\
         if [ \"$1\" = \"verify\" ]; then exit 0; fi\n\
         trap 'exit 0' TERM INT\nwhile true; do sleep 0.1; done\n",
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();

    let (app, state) = test_app_with_settings(dir.path(), &[], &[("frpc.version", "0.68.0")]).await;
    let (cookie, csrf) = login(&app).await;

    // 初始：已安装但未运行
    let response = app
        .clone()
        .oneshot(get_as("/api/frpc/status", &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["installed"], true);
    assert_eq!(body["running"], false);
    assert_eq!(body["version"], "0.68.0");

    // 未配置 frps 时 apply 返回 400 和明确错误
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/frpc/apply",
            &cookie,
            Some(&csrf),
            &json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body_json(response).await;
    assert_eq!(body["error"]["code"], "BAD_REQUEST");
    assert!(body["error"]["message"].as_str().unwrap().contains("frps"));

    // 配置 frps + 添加带证书的域名
    let settings_payload = json!({
        "frps": {"server_addr": "frps.example.com", "server_port": 7000, "auth_token": "tok"}
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &settings_payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let cert_dir = dir.path().join("certs").join("app.example.com");
    std::fs::create_dir_all(&cert_dir).unwrap();
    std::fs::write(cert_dir.join("fullchain.pem"), "crt").unwrap();
    std::fs::write(cert_dir.join("privkey.pem"), "key").unwrap();
    let domain_payload = json!({"domain": "app.example.com", "local_addr": "127.0.0.1:8080"});
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &domain_payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);

    // 没有 CSRF 的 apply → 403
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/frpc/apply")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/frpc/apply",
            &cookie,
            Some(&csrf),
            &json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["running"], true);
    assert_eq!(body["last_apply"]["ok"], true);
    assert!(
        body["last_apply"]["message"]
            .as_str()
            .unwrap()
            .contains("1 个代理")
    );
    assert!(dir.path().join("frpc.toml").is_file());

    // overview 里的 frpc 状态来自守护进程
    let response = app
        .clone()
        .oneshot(get_as("/api/overview", &cookie))
        .await
        .unwrap();
    let body = body_json(response).await;
    assert_eq!(body["frpc"]["running"], true);
    assert_eq!(body["frpc"]["version"], "0.68.0");

    // 手动重启
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/frpc/restart",
            &cookie,
            Some(&csrf),
            &json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await["running"], true);

    state.frpc.shutdown().await;
}

#[tokio::test]
async fn frpc_versions_are_listed_selected_and_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;

    // 未登录不可访问
    let response = app
        .clone()
        .oneshot(get("/api/frpc/versions"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // 尚未选择任何版本：active 为空，versions 列表为空
    let response = app
        .clone()
        .oneshot(get_as("/api/frpc/versions", &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["active"], "");
    assert_eq!(body["download_supported"], true);
    assert!(
        body["known_versions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "0.68.0")
    );
    let versions = body["versions"].as_array().unwrap();
    assert!(versions.is_empty(), "{body}");

    // 手工放一个托管版本：0.61.2
    let managed = dir.path().join("frpc/versions/0.61.2/frpc");
    std::fs::create_dir_all(managed.parent().unwrap()).unwrap();
    std::fs::write(
        &managed,
        "#!/bin/sh\nif [ \"$1\" = \"-v\" ]; then echo 0.61.2; fi\n",
    )
    .unwrap();

    let response = app
        .clone()
        .oneshot(get_as("/api/frpc/versions", &cookie))
        .await
        .unwrap();
    let body = body_json(response).await;
    let entry = body["versions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["version"] == "0.61.2")
        .expect("应列出托管版本 0.61.2");
    assert_eq!(entry["installed"], true);
    assert_eq!(entry["active"], false);

    // 切换到 0.61.2（需要 CSRF）
    let select = json!({"frpc": {"version": "0.61.2"}});
    let response = app
        .clone()
        .oneshot(request_json("PUT", "/api/settings", &cookie, None, &select))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &select,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["frpc"]["version"], "0.61.2");
    let stored: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'frpc.version'")
            .fetch_optional(&state.db)
            .await
            .unwrap();
    assert_eq!(stored.as_deref(), Some("0.61.2"));

    // 版本列表反映选中项
    let response = app
        .clone()
        .oneshot(get_as("/api/frpc/versions", &cookie))
        .await
        .unwrap();
    let body = body_json(response).await;
    assert_eq!(body["active"], "0.61.2");
    let active = body["versions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["active"] == true)
        .unwrap();
    assert_eq!(active["version"], "0.61.2");

    // 正在使用的版本不能删除
    let response = app
        .clone()
        .oneshot(delete_request("/api/frpc/versions/0.61.2", &cookie, &csrf))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body_json(response).await;
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("正在使用中"),
        "{body}"
    );

    // 切回默认版本 0.68.0 后可删除 0.61.2
    let back = json!({"frpc": {"version": "0.68.0"}});
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &back,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await["frpc"]["version"], "0.68.0");

    let response = app
        .clone()
        .oneshot(delete_request("/api/frpc/versions/0.61.2", &cookie, &csrf))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["active"], "0.68.0");
    assert_eq!(body["versions"].as_array().unwrap().len(), 1);
    assert_eq!(body["versions"][0]["installed"], false);
    assert!(!managed.exists(), "删除后托管目录应被移除");

    // 非法版本号 → 400；不存在的版本 → 400
    for uri in ["/api/frpc/versions/..%2Fetc", "/api/frpc/versions/0.50.0"] {
        let response = app
            .clone()
            .oneshot(delete_request(uri, &cookie, &csrf))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{uri}");
    }

    state.frpc.shutdown().await;
}

async fn frpc_config_events(state: &AppState) -> Vec<String> {
    sqlx::query_scalar("SELECT message FROM events WHERE message LIKE '从 frpc.toml%' ORDER BY id")
        .fetch_all(&state.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn frpc_config_parses_back_into_settings() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;

    // 直接写库初始化设置，避免设置接口触发的后台 apply 干扰断言
    for (key, value) in [
        ("frps.server_addr", "frps.example.com"),
        ("frps.server_port", "7000"),
        ("frps.auth_token", "original-token-123"),
    ] {
        frpcert::settings::set_value(&state.db, key, value)
            .await
            .unwrap();
    }

    let content = r#"serverAddr = "frps2.example.com"
serverPort = 7001
loginFailExit = true
user = "team-a"

auth.method = "token"
auth.token = "<redacted>"

transport.protocol = "quic"
transport.poolCount = 4
transport.tcpMux = false
transport.heartbeatInterval = 15
transport.heartbeatTimeout = 45
transport.tls.enable = false

log.level = "debug"

[[proxies]]
name = "hand-edited"
type = "https"
customDomains = ["evil.example.com"]
[proxies.plugin]
type = "https2http"
localAddr = "127.0.0.1:9999"
crtPath = "/etc/frp/cert/evil.pem"
keyPath = "/etc/frp/cert/evil.key"
"#;

    // 未登录 → 401
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/frpc/config")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(
                    json!({"content": content, "apply": false}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    // 无 CSRF → 403
    let payload = json!({"content": content, "apply": false});
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/frpc/config",
            &cookie,
            None,
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // 解析到界面（不应用）：占位 token 不覆盖已有 token，响应不回显任何 token
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/frpc/config",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(
        !text.contains("original-token-123"),
        "响应不应包含 token：{text}"
    );
    assert!(
        !text.contains("<redacted>"),
        "响应不应回显占位 token：{text}"
    );
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["applied"], false);
    assert_eq!(body["parsed"]["token_updated"], false);
    assert_eq!(body["parsed"]["proxy_count"], 0);
    assert_eq!(body["parsed"]["custom_proxies"]["added"], 1);
    assert_eq!(body["parsed"]["custom_proxies"]["total"], 1);
    assert_eq!(
        body["parsed"]["custom_proxies"]["disabled_present"],
        json!([])
    );
    assert_eq!(
        body["parsed"]["changed"],
        json!([
            "frps.server_addr",
            "frps.server_port",
            "frps.login_fail_exit",
            "frpc.user",
            "frpc.transport.protocol",
            "frpc.transport.pool_count",
            "frpc.transport.tcp_mux",
            "frpc.transport.heartbeat_interval",
            "frpc.transport.heartbeat_timeout",
            "frpc.transport.tls_enable",
            "frpc.log.level",
        ])
    );
    // 非受管代理作为自定义代理保存，不再提示「代理改动不会保留」
    assert_eq!(body["parsed"]["warnings"], json!([]));
    assert_eq!(body["proxies"].as_array().unwrap().len(), 1);
    assert_eq!(body["proxies"][0]["name"], "hand-edited");
    assert_eq!(body["settings"]["frps"]["server_addr"], "frps2.example.com");
    assert_eq!(body["settings"]["frps"]["server_port"], 7001);
    assert_eq!(body["settings"]["frps"]["login_fail_exit"], true);
    assert_eq!(body["settings"]["frps"]["auth_token_set"], true);
    assert_eq!(body["settings"]["frpc"]["user"], "team-a");
    assert_eq!(body["settings"]["frpc"]["transport"]["protocol"], "quic");
    assert_eq!(body["settings"]["frpc"]["transport"]["pool_count"], 4);
    assert_eq!(body["settings"]["frpc"]["transport"]["tcp_mux"], false);
    assert_eq!(
        body["settings"]["frpc"]["transport"]["heartbeat_interval"],
        15
    );
    assert_eq!(
        body["settings"]["frpc"]["transport"]["heartbeat_timeout"],
        45
    );
    assert_eq!(body["settings"]["frpc"]["transport"]["tls_enable"], false);
    assert_eq!(body["settings"]["frpc"]["log"]["level"], "debug");
    assert!(body["settings"].get("auth_token").is_none());
    assert!(
        state.frpc.status().last_apply.is_none(),
        "apply=false 不应触发应用"
    );

    // 已保存进数据库，token 保持原值
    let token: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'frps.auth_token'")
            .fetch_optional(&state.db)
            .await
            .unwrap();
    assert_eq!(token.as_deref(), Some("original-token-123"));
    let protocol: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'frpc.transport.protocol'")
            .fetch_optional(&state.db)
            .await
            .unwrap();
    assert_eq!(protocol.as_deref(), Some("quic"));

    let messages = frpc_config_events(&state).await;
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert!(
        messages[0].starts_with("从 frpc.toml 解析并更新设置（未应用，等待「保存并应用」）："),
        "{messages:?}"
    );
    assert!(messages[0].contains("frps.server_addr"), "{messages:?}");
    assert!(
        messages[0].contains("同步自定义代理 +1 ~0 -0"),
        "{messages:?}"
    );
    assert!(!messages[0].contains("original-token-123"), "{messages:?}");

    // 填入明文 token → 只更新 token
    let rotated = content.replace("<redacted>", "rotated-token-456");
    let payload = json!({"content": rotated, "apply": false});
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/frpc/config",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(
        !text.contains("rotated-token-456"),
        "响应不应包含 token：{text}"
    );
    let body: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(body["parsed"]["token_updated"], true);
    assert_eq!(body["parsed"]["changed"], json!(["frps.auth_token"]));
    assert_eq!(body["settings"]["frps"]["auth_token_set"], true);
    let token: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'frps.auth_token'")
            .fetch_optional(&state.db)
            .await
            .unwrap();
    assert_eq!(token.as_deref(), Some("rotated-token-456"));

    // 同一份配置再解析一次：无变更
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/frpc/config",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["parsed"]["token_updated"], false);
    assert_eq!(body["parsed"]["changed"], json!([]));
    assert_eq!(frpc_config_events(&state).await.len(), 2);

    // 解析并应用（去掉手改的 proxies，与域名管理一致）
    let applied_content = r#"serverAddr = "frps2.example.com"
serverPort = 7001
loginFailExit = true
user = "team-a"
auth.token = "rotated-token-456"
transport.protocol = "quic"
transport.poolCount = 4
transport.tcpMux = false
transport.heartbeatInterval = 15
transport.heartbeatTimeout = 45
transport.tls.enable = false
log.level = "warn"
"#;
    let payload = json!({"content": applied_content, "apply": true});
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/frpc/config",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["applied"], true);
    assert_eq!(body["parsed"]["changed"], json!(["frpc.log.level"]));
    assert_eq!(body["parsed"]["warnings"], json!([]));
    // 启用中的自定义代理没出现在配置里 → 删除
    assert_eq!(body["parsed"]["custom_proxies"]["removed"], 1);
    assert_eq!(body["parsed"]["custom_proxies"]["total"], 0);
    assert_eq!(body["proxies"], json!([]));
    assert_eq!(body["settings"]["frpc"]["log"]["level"], "warn");
    let messages = frpc_config_events(&state).await;
    assert_eq!(messages.len(), 3, "{messages:?}");
    assert!(
        messages[2].starts_with("从 frpc.toml 解析并更新设置：frpc.log.level"),
        "{messages:?}"
    );

    // apply=true 触发后台应用（尚未选择 frpc 版本 → 留下明确的提示记录，不自动下载）
    let mut last_apply = None;
    for _ in 0..150 {
        if let Some(apply) = state.frpc.status().last_apply {
            last_apply = Some(apply);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    }
    let apply = last_apply.expect("apply=true 应触发后台应用");
    assert!(!apply.ok);
    assert!(
        apply.message.contains("尚未选择 frpc 版本"),
        "{}",
        apply.message
    );

    // 非法内容 → 400，且不修改已保存的设置
    for (bad, expected) in [
        ("serverAddr = ", "TOML 语法错误"),
        (
            "serverAddr = \"frps2.example.com\"\nunknown = 1\n",
            "暂不支持的配置项「unknown」",
        ),
        ("serverPort = 7000\n", "缺少 serverAddr"),
        (
            "serverAddr = \"frps2.example.com\"\nserverPort = 0\n",
            "端口",
        ),
    ] {
        let payload = json!({"content": bad, "apply": false});
        let response = app
            .clone()
            .oneshot(request_json(
                "PUT",
                "/api/frpc/config",
                &cookie,
                Some(&csrf),
                &payload,
            ))
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::BAD_REQUEST,
            "content={bad:?}"
        );
        let body = body_json(response).await;
        assert_eq!(body["error"]["code"], "BAD_REQUEST");
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap()
                .contains(expected),
            "{body}"
        );
    }

    // 非法请求体 → 400
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("PUT")
                .uri("/api/frpc/config")
                .header(header::COOKIE, &cookie)
                .header("X-CSRF-Token", &csrf)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{\"content\": 123}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body_json(response).await;
    assert_eq!(body["error"]["code"], "BAD_REQUEST");

    let level: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'frpc.log.level'")
            .fetch_optional(&state.db)
            .await
            .unwrap();
    assert_eq!(level.as_deref(), Some("warn"));

    state.frpc.shutdown().await;
}

#[tokio::test]
async fn settings_log_file_options_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;

    // 默认值：log.to 为空（stdout），maxDays = 3，disablePrintColor = false
    let response = app
        .clone()
        .oneshot(get_as("/api/settings", &cookie))
        .await
        .unwrap();
    let body = body_json(response).await;
    assert_eq!(body["frpc"]["log"]["to"], "");
    assert_eq!(body["frpc"]["log"]["max_days"], 3);
    assert_eq!(body["frpc"]["log"]["disable_print_color"], false);

    let payload = json!({
        "frps": { "server_addr": "frps.example.com", "server_port": 7000 },
        "frpc": {
            "log": {
                "level": "debug",
                "to": " log/frpc.log ",
                "max_days": 7,
                "disable_print_color": true
            }
        }
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["frpc"]["log"]["level"], "debug");
    assert_eq!(body["frpc"]["log"]["to"], "log/frpc.log");
    assert_eq!(body["frpc"]["log"]["max_days"], 7);
    assert_eq!(body["frpc"]["log"]["disable_print_color"], true);
    wait_for_events_to_settle(&app, &cookie).await;

    // 预览配置里能看到这三个日志字段与 log.level
    let response = app
        .clone()
        .oneshot(get_as("/api/frpc/config", &cookie))
        .await
        .unwrap();
    let body = body_json(response).await;
    let content = body["content"].as_str().unwrap();
    assert!(content.contains("log.level = \"debug\""), "{content}");
    assert!(content.contains("log.to = \"log/frpc.log\""), "{content}");
    assert!(content.contains("log.maxDays = 7"), "{content}");
    assert!(
        content.contains("log.disablePrintColor = true"),
        "{content}"
    );

    // 非法值 → 400 且不改变已保存设置
    for (bad_log, expected) in [
        (json!({ "max_days": 0 }), "日志保留天数"),
        (json!({ "max_days": 366 }), "日志保留天数"),
        (json!({ "to": "bad\npath" }), "日志文件路径"),
        (json!({ "to": "x".repeat(513) }), "日志文件路径"),
    ] {
        let payload = json!({ "frpc": { "log": bad_log } });
        let response = app
            .clone()
            .oneshot(request_json(
                "PUT",
                "/api/settings",
                &cookie,
                Some(&csrf),
                &payload,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{payload}");
        let body = body_json(response).await;
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap()
                .contains(expected),
            "{body}"
        );
    }
    // 清空 log.to → 回到 stdout
    let payload =
        json!({ "frpc": { "log": { "to": "", "max_days": 3, "disable_print_color": false } } });
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["frpc"]["log"]["to"], "");
    assert_eq!(body["frpc"]["log"]["max_days"], 3);
    assert_eq!(body["frpc"]["log"]["disable_print_color"], false);

    state.frpc.shutdown().await;
}

#[tokio::test]
async fn custom_proxies_crud_conflicts_and_config_sync() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;

    // 准备一个受管域名（写入证书文件，让受管代理能渲染）+ 受管所需设置
    for (key, value) in [
        ("frps.server_addr", "frps.example.com"),
        ("frps.server_port", "7000"),
    ] {
        frpcert::settings::set_value(&state.db, key, value)
            .await
            .unwrap();
    }
    let domain_payload = json!({
        "domain": "app.example.com",
        "extra_domains": "www.app.example.com",
        "local_addr": "127.0.0.1:8080",
        "host_header_rewrite": "",
        "enabled": true
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &domain_payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let cert_dir = state.config.data_dir.join("certs").join("app.example.com");
    std::fs::create_dir_all(&cert_dir).unwrap();
    std::fs::write(cert_dir.join("fullchain.pem"), "crt").unwrap();
    std::fs::write(cert_dir.join("privkey.pem"), "key").unwrap();
    wait_for_events_to_settle(&app, &cookie).await;

    // 未登录 401；已登录无 CSRF 403
    let response = app.clone().oneshot(get("/api/frpc/proxies")).await.unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let tcp_content = r#"## 我的世界
[[proxies]]
name = "evo.mc"
type = "tcp"
localIP = "127.0.0.1"
localPort = 25565
remotePort = 25565
"#;
    let create_payload = json!({"content": tcp_content, "apply": false});
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/frpc/proxies",
            &cookie,
            None,
            &create_payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // 空列表
    let response = app
        .clone()
        .oneshot(get_as("/api/frpc/proxies", &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await, json!([]));

    // 新增 TCP 自定义代理
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/frpc/proxies",
            &cookie,
            Some(&csrf),
            &create_payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let list = body_json(response).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    let mc = &list[0];
    assert_eq!(mc["name"], "evo.mc");
    assert_eq!(mc["proxy_type"], "tcp");
    assert_eq!(mc["enabled"], true);
    assert_eq!(mc["summary"], ":25565 → 127.0.0.1:25565");
    assert_eq!(mc["content"], tcp_content.trim());
    let mc_id = mc["id"].as_i64().unwrap();

    // 重名 → 409；保留名 / 非法块 / 域名与域名管理冲突 → 400
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/frpc/proxies",
            &cookie,
            Some(&csrf),
            &create_payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    for (bad, expected) in [
        (
            "[[proxies]]\nname = \"web-9\"\ntype = \"tcp\"\nlocalPort = 22\nremotePort = 2222\n",
            "保留名",
        ),
        (
            "[[proxies]]\nname = \"clash\"\ntype = \"https\"\ncustomDomains = [\"app.example.com\"]\nlocalAddr = \"127.0.0.1:8080\"\n",
            "域名管理",
        ),
        (
            "[[proxies]]\nname = \"clash\"\ntype = \"tcp\"\nlocalPort = 1\nremotePort = 25565\n",
            "remotePort 冲突",
        ),
        ("serverAddr = \"frps.example.com\"\n", "全局配置"),
    ] {
        let payload = json!({"content": bad, "apply": false});
        let response = app
            .clone()
            .oneshot(request_json(
                "POST",
                "/api/frpc/proxies",
                &cookie,
                Some(&csrf),
                &payload,
            ))
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::BAD_REQUEST,
            "content={bad:?}"
        );
        let body = body_json(response).await;
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap()
                .contains(expected),
            "{body}"
        );
    }

    // 域名管理新增与自定义代理冲突的域名 → 409（先加一个带域名的自定义代理）
    let https_custom = r#"[[proxies]]
name = "custom-https"
type = "https"
customDomains = ["custom.example.com"]
localAddr = "127.0.0.1:9090"
"#;
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/frpc/proxies",
            &cookie,
            Some(&csrf),
            &json!({"content": https_custom, "apply": false}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let list = body_json(response).await;
    assert_eq!(list.as_array().unwrap().len(), 2);
    let custom_https_id = list[1]["id"].as_i64().unwrap();
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &json!({
                "domain": "custom.example.com",
                "extra_domains": "",
                "local_addr": "127.0.0.1:8081",
                "host_header_rewrite": "",
                "enabled": true
            }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = body_json(response).await;
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("自定义代理「custom-https」"),
        "{body}"
    );

    // 预览配置：受管 web-1 + 两个自定义代理
    let response = app
        .clone()
        .oneshot(get_as("/api/frpc/config", &cookie))
        .await
        .unwrap();
    let body = body_json(response).await;
    let content = body["content"].as_str().unwrap();
    assert!(content.contains("name = \"web-1\""), "{content}");
    assert!(
        content.contains("## 我的世界\n[[proxies]]\nname = \"evo.mc\""),
        "{content}"
    );
    assert!(content.contains("name = \"custom-https\""), "{content}");

    // 停用 → 预览里消失，启用状态保留
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/frpc/proxies/{mc_id}"),
            &cookie,
            Some(&csrf),
            &json!({"enabled": false, "apply": false}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let list = body_json(response).await;
    assert_eq!(list[0]["enabled"], false);
    let response = app
        .clone()
        .oneshot(get_as("/api/frpc/config", &cookie))
        .await
        .unwrap();
    let body = body_json(response).await;
    let content = body["content"].as_str().unwrap();
    assert!(!content.contains("evo.mc"), "{content}");
    assert!(content.contains("custom-https"), "{content}");

    // 编辑内容：改名 + 端口可改；与其他代理冲突则 400
    let edited = tcp_content.replace("evo.mc", "minecraft");
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/frpc/proxies/{mc_id}"),
            &cookie,
            Some(&csrf),
            &json!({"content": edited, "enabled": true, "apply": false}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let list = body_json(response).await;
    assert_eq!(list[0]["name"], "minecraft");
    assert_eq!(list[0]["enabled"], true);
    // 改成与 custom-https 冲突? 换个冲突：把 custom-https 改成与受管域名同名域名
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/frpc/proxies/{custom_https_id}"),
            &cookie,
            Some(&csrf),
            &json!({"content": "[[proxies]]\nname = \"custom-https\"\ntype = \"https\"\ncustomDomains = [\"app.example.com\"]\nlocalAddr = \"127.0.0.1:9090\"\n", "apply": false}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    // 仅启用一个冲突域名? 再用新代理撞 remotePort → 400
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/frpc/proxies",
            &cookie,
            Some(&csrf),
            &json!({"content": "[[proxies]]\nname = \"dup-port\"\ntype = \"tcp\"\nlocalPort = 1\nremotePort = 25565\n", "apply": false}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    // 通过 frpc.toml 反向同步：新增 + 更新，停用的（custom-https）未出现在文本中会被保留？
    // custom-https 当前是启用的且不在文本里 → 删除；再准备一个停用的代理验证保留。
    let paused_content =
        "[[proxies]]\nname = \"paused\"\ntype = \"udp\"\nlocalPort = 5353\nremotePort = 5353\n";
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/frpc/proxies",
            &cookie,
            Some(&csrf),
            &json!({"content": paused_content, "enabled": false, "apply": false}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let list = body_json(response).await;
    let paused_id = list
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["name"] == "paused")
        .unwrap()["id"]
        .as_i64()
        .unwrap();

    let config_content = r#"serverAddr = "frps.example.com"
serverPort = 7000

[[proxies]]
name = "web-1"
type = "https"
customDomains = ["app.example.com", "www.app.example.com"]
[proxies.plugin]
type = "https2http"
localAddr = "127.0.0.1:8080"
crtPath = "/certs/fullchain.pem"
keyPath = "/certs/privkey.pem"
requestHeaders.set.x-from-where = "frp"

[[proxies]]
name = "minecraft"
type = "tcp"
localIP = "127.0.0.1"
localPort = 25565
remotePort = 25566

[[proxies]]
name = "terraria"
type = "tcp"
localIP = "127.0.0.1"
localPort = 7777
remotePort = 7777
"#;
    let payload = json!({"content": config_content, "apply": false});
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/frpc/config",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    // 受管代理 cert 路径与域名管理生成的不一致 → 提示；但仅警告不阻止保存
    assert!(
        body["parsed"]["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| { warning.as_str().unwrap().contains("受管 [[proxies]]") }),
        "{body}"
    );
    assert_eq!(body["parsed"]["custom_proxies"]["added"], 1);
    assert_eq!(body["parsed"]["custom_proxies"]["updated"], 1);
    assert_eq!(
        body["parsed"]["custom_proxies"]["removed"], 1,
        "custom-https 不在文本中且启用中 → 删除"
    );
    assert_eq!(body["parsed"]["custom_proxies"]["total"], 3);
    let names: Vec<&str> = body["proxies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["minecraft", "paused", "terraria"]);
    assert_eq!(body["proxies"][0]["proxy_type"], "tcp");

    // 反向解析冲突（自定义代理域名与域名管理重复）→ 400 且不改库
    let conflict_content = r#"serverAddr = "frps.example.com"
serverPort = 7000

[[proxies]]
name = "bad"
type = "https"
customDomains = ["app.example.com"]
localAddr = "127.0.0.1:8080"
"#;
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/frpc/config",
            &cookie,
            Some(&csrf),
            &json!({"content": conflict_content, "apply": false}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body_json(response).await;
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("app.example.com"),
        "{body}"
    );
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM custom_proxies")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(count, 3, "冲突时不应写入");

    // 删除：未知 id 404；正常删除返回剩余列表并写事件
    let response = app
        .clone()
        .oneshot(delete_request(
            "/api/frpc/proxies/999999?apply=false",
            &cookie,
            &csrf,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = app
        .clone()
        .oneshot(delete_request(
            &format!("/api/frpc/proxies/{mc_id}?apply=false"),
            &cookie,
            &csrf,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let list = body_json(response).await;
    let names: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["paused", "terraria"]);

    let messages: Vec<String> = sqlx::query_scalar(
        "SELECT message FROM events WHERE message LIKE '%自定义代理%' ORDER BY id",
    )
    .fetch_all(&state.db)
    .await
    .unwrap();
    assert!(
        messages
            .iter()
            .any(|m| m == "新增自定义代理「evo.mc」（tcp）"),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m == "修改自定义代理「minecraft」：重命名为「minecraft」、更新配置、启用"),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m == "删除自定义代理「minecraft」（tcp）"),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m == "从 frpc.toml 同步自定义代理（未应用，等待「保存并应用」）：+1 ~1 -1"),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .all(|m| !m.contains("localPort") && !m.contains("crtPath")),
        "事件不应包含代理内容：{messages:?}"
    );

    let _ = paused_id;
    state.frpc.shutdown().await;
}

#[tokio::test]
async fn base_path_serves_panel_under_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app_with(dir.path(), &[("BASE_PATH", "/frpcert")]).await;

    // 根路径只保留健康检查（容器 healthcheck / 直连探活）。
    let response = app.clone().oneshot(get("/api/healthz")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    // 前缀下的 API 正常。
    let response = app
        .clone()
        .oneshot(get("/frpcert/api/healthz"))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    // 根路径上的其它接口与页面不再暴露。
    for uri in ["/api/overview", "/", "/frpc"] {
        let response = app.clone().oneshot(get(uri)).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{uri}");
    }

    // 登录走前缀，会话 Cookie 只作用于前缀（不会发给同域名的其他应用）。
    let response = app
        .clone()
        .oneshot(post_json(
            "/frpcert/api/auth/login",
            &json!({ "username": "admin", "password": PASSWORD }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let set_cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(set_cookie.contains("Path=/frpcert;"), "{set_cookie}");
    let cookie = api::session_cookie_pair(&set_cookie).expect("响应里应带会话 Cookie");

    let response = app
        .clone()
        .oneshot(get_as("/frpcert/api/auth/me", &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    // index.html 注入 <base href="/frpcert/">，且资源是相对路径（可随前缀解析）。
    let response = app.clone().oneshot(get("/frpcert/")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let html = String::from_utf8_lossy(&bytes);
    assert!(html.contains("<base href=\"/frpcert/\">"), "{html}");
    assert!(!html.contains("src=\"/assets/"), "资源应为相对路径：{html}");
    assert!(
        !html.contains("href=\"/assets/"),
        "资源应为相对路径：{html}"
    );

    // SPA 回退：前缀下的前端路由同样返回 index.html（带注入的 base）。
    let response = app.clone().oneshot(get("/frpcert/domains")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("<base href=\"/frpcert/\">"));

    // 前缀下未知的 API 路径仍是统一的 404 JSON。
    let response = app.clone().oneshot(get("/frpcert/api/nope")).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let body = body_json(response).await;
    assert_eq!(body["error"]["code"], "NOT_FOUND");

    // 设置视图里能看到当前前缀。
    let response = app
        .clone()
        .oneshot(get_as("/frpcert/api/settings", &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["env"]["base_path"], "/frpcert");

    state.frpc.shutdown().await;
}

#[tokio::test]
async fn root_deployment_keeps_base_href_root() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;

    let response = app.clone().oneshot(get("/")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let html = String::from_utf8_lossy(&bytes);
    // 根路径部署不改写 <base>，也不注入前缀。
    assert!(html.contains("<base href=\"/\""), "{html}");
    assert!(!html.contains("/frpcert/"));

    state.frpc.shutdown().await;
}

#[tokio::test]
async fn domain_proxy_name_is_customizable_and_validated() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;

    // 新增时使用自定义代理名称
    let payload = json!({
        "domain": "blog.example.com",
        "local_addr": "127.0.0.1:8080",
        "proxy_name": " blog ",
        "enabled": true
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let created = body_json(response).await;
    assert_eq!(created["proxy_name"], "blog");
    let id = created["id"].as_i64().unwrap();

    // 另一个域名用同名 → 409
    let dup = json!({
        "domain": "dup.example.com",
        "local_addr": "127.0.0.1:8080",
        "proxy_name": "blog"
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &dup,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = body_json(response).await;
    assert!(body["error"]["message"].as_str().unwrap().contains("blog"));

    // 保留名 web-<数字> / 非法字符 → 400
    for bad_name in ["web-2", "bad name"] {
        let bad = json!({
            "domain": "bad.example.com",
            "local_addr": "127.0.0.1:8080",
            "proxy_name": bad_name
        });
        let response = app
            .clone()
            .oneshot(request_json(
                "POST",
                "/api/domains",
                &cookie,
                Some(&csrf),
                &bad,
            ))
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::BAD_REQUEST,
            "proxy_name={bad_name}"
        );
    }

    // 编辑：留空 → 回到默认 web-<id>
    let payload = json!({
        "domain": "blog.example.com",
        "local_addr": "127.0.0.1:8080",
        "proxy_name": "",
        "enabled": true
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{id}"),
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let updated = body_json(response).await;
    assert_eq!(updated["proxy_name"], format!("web-{id}"));

    // 编辑：提交自身默认名 web-<id> 等价于保持默认
    let payload = json!({
        "domain": "blog.example.com",
        "local_addr": "127.0.0.1:8080",
        "proxy_name": format!("web-{id}"),
        "enabled": true
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{id}"),
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let updated = body_json(response).await;
    assert_eq!(updated["proxy_name"], format!("web-{id}"));

    wait_for_events_to_settle(&app, &cookie).await;
    state.frpc.shutdown().await;
}

#[tokio::test]
async fn domain_proxy_toggle_syncs_domain_and_managed_proxy_view() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;

    // 新增域名 + 放置证书文件，让其对应的自动代理处于写入配置状态
    let payload = json!({
        "domain": "toggle.example.com",
        "local_addr": "127.0.0.1:8080",
        "proxy_name": "webapp",
        "enabled": true
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let id = body_json(response).await["id"].as_i64().unwrap();
    let cert_dir = dir.path().join("certs").join("toggle.example.com");
    std::fs::create_dir_all(&cert_dir).unwrap();
    std::fs::write(cert_dir.join("fullchain.pem"), "placeholder").unwrap();
    std::fs::write(cert_dir.join("privkey.pem"), "placeholder").unwrap();

    let managed_of = |config: &Value| -> Value {
        config["managed_proxies"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["domain_id"] == id)
            .cloned()
            .unwrap()
    };

    let response = app
        .clone()
        .oneshot(get_as("/api/frpc/config", &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let config = body_json(response).await;
    let managed = managed_of(&config);
    assert_eq!(managed["name"], "webapp");
    assert_eq!(managed["enabled"], true);
    assert_eq!(managed["in_config"], true);
    assert_eq!(managed["status"], "active");

    // 停用后：域名记录与自动代理视图同步为停用 / 未写入配置
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{id}/enabled"),
            &cookie,
            Some(&csrf),
            &json!({ "enabled": false }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let updated = body_json(response).await;
    assert_eq!(updated["enabled"], false);
    assert_eq!(updated["proxy_name"], "webapp");

    let response = app
        .clone()
        .oneshot(get_as("/api/domains", &cookie))
        .await
        .unwrap();
    let rows = body_json(response).await;
    assert_eq!(rows[0]["enabled"], false);

    let response = app
        .clone()
        .oneshot(get_as("/api/frpc/config", &cookie))
        .await
        .unwrap();
    let config = body_json(response).await;
    let managed = managed_of(&config);
    assert_eq!(managed["enabled"], false);
    assert_eq!(managed["in_config"], false);
    assert_eq!(managed["status"], "disabled");
    assert!(
        !config["content"]
            .as_str()
            .unwrap()
            .contains("name = \"webapp\"")
    );

    // 再次启用 → 恢复写入配置
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{id}/enabled"),
            &cookie,
            Some(&csrf),
            &json!({ "enabled": true }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await["enabled"], true);
    let response = app
        .clone()
        .oneshot(get_as("/api/frpc/config", &cookie))
        .await
        .unwrap();
    assert_eq!(managed_of(&body_json(response).await)["status"], "active");

    // 不存在 → 404；无 CSRF → 403
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/domains/9999/enabled",
            &cookie,
            Some(&csrf),
            &json!({ "enabled": false }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{id}/enabled"),
            &cookie,
            None,
            &json!({ "enabled": false }),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // 事件记录了启停
    let response = app
        .clone()
        .oneshot(get_as("/api/events?limit=50", &cookie))
        .await
        .unwrap();
    let events = body_json(response).await;
    let messages: Vec<String> = events
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|event| event["message"].as_str().map(str::to_string))
        .collect();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("停用域名 toggle.example.com")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("启用域名 toggle.example.com")),
        "{messages:?}"
    );

    wait_for_events_to_settle(&app, &cookie).await;
    state.frpc.shutdown().await;
}

#[tokio::test]
async fn domains_dns_provider_and_deploy_targets_crud() {
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path()).await;
    let (cookie, csrf) = login(&app).await;

    // 新增域名：支持 dns_provider=tencent
    let payload = json!({
        "domain": "sync.example.com",
        "extra_domains": "",
        "proxy_name": "",
        "dns_provider": "tencent",
        "local_addr": "127.0.0.1:8080",
        "host_header_rewrite": "",
        "enabled": true
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let body = body_json(response).await;
    assert_eq!(body["dns_provider"], "tencent");
    let id = body["id"].as_i64().unwrap();
    assert_eq!(body["cert"]["cert_source"], "acme");

    // 非法 DNS 服务商
    let bad = json!({
        "domain": "bad.provider.example.com",
        "local_addr": "127.0.0.1:8080",
        "enabled": true,
        "dns_provider": "cloudflare"
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            &cookie,
            Some(&csrf),
            &bad,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = body_json(response).await;
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("DNS 服务商"),
        "{body}"
    );

    // 修改域名：省略 dns_provider 时回落为 aliyun（保持老客户端兼容），这里显式保留 tencent
    let update = json!({
        "domain": "sync.example.com",
        "extra_domains": "",
        "proxy_name": "",
        "dns_provider": "tencent",
        "local_addr": "127.0.0.1:8081",
        "host_header_rewrite": "",
        "enabled": true
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{id}"),
            &cookie,
            Some(&csrf),
            &update,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["dns_provider"], "tencent");
    assert_eq!(body["local_addr"], "127.0.0.1:8081");

    // 目标接口需要登录 + CSRF
    let response = app
        .clone()
        .oneshot(get(&format!("/api/domains/{id}/targets")))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let create_target = json!({
        "kind": "aliyun_cdn",
        "name": "主站",
        "enabled": true,
        "config": { "domain": "sync.example.com" },
        "sync": false
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            &format!("/api/domains/{id}/targets"),
            &cookie,
            None,
            &create_target,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // 新增目标
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            &format!("/api/domains/{id}/targets"),
            &cookie,
            Some(&csrf),
            &create_target,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let target = body_json(response).await;
    assert_eq!(target["kind"], "aliyun_cdn");
    assert_eq!(target["kind_label"], "阿里云 CDN");
    assert_eq!(target["summary"], "sync.example.com");
    assert_eq!(target["last_status"], "pending");
    let target_id = target["id"].as_i64().unwrap();

    // 重复目标 409
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            &format!("/api/domains/{id}/targets"),
            &cookie,
            Some(&csrf),
            &create_target,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CONFLICT);

    // 非法配置 400（未知字段 / 非法端口）
    for bad in [
        json!({ "kind": "tencent_clb", "config": { "region": "ap-guangzhou", "load_balancer_id": "lb-1", "listener_id": "lbl-1", "extra": 1 } }),
        json!({ "kind": "aliyun_slb", "config": { "region_id": "cn-hangzhou", "load_balancer_id": "lb-1", "listener_port": 0 } }),
        json!({ "kind": "aws_cloudfront", "config": {} }),
    ] {
        let response = app
            .clone()
            .oneshot(request_json(
                "POST",
                &format!("/api/domains/{id}/targets"),
                &cookie,
                Some(&csrf),
                &bad,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{bad}");
    }

    // 新增腾讯云 CLB 目标（启用，但先不自动同步）
    let create_clb = json!({
        "kind": "tencent_clb",
        "name": "",
        "enabled": true,
        "config": { "region": "ap-guangzhou", "load_balancer_id": "lb-123", "listener_id": "lbl-456" },
        "sync": false
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            &format!("/api/domains/{id}/targets"),
            &cookie,
            Some(&csrf),
            &create_clb,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let clb = body_json(response).await;
    assert_eq!(clb["summary"], "ap-guangzhou / lb-123 / lbl-456");
    let clb_id = clb["id"].as_i64().unwrap();

    // 列表与更新（停用第一个目标）
    let response = app
        .clone()
        .oneshot(get_as(&format!("/api/domains/{id}/targets"), &cookie))
        .await
        .unwrap();
    let targets = body_json(response).await;
    assert_eq!(targets.as_array().unwrap().len(), 2);

    let update_target = json!({
        "kind": "aliyun_cdn",
        "name": "主站 CDN",
        "enabled": false,
        "config": { "domain": "sync.example.com" },
        "sync": false
    });
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{id}/targets/{target_id}"),
            &cookie,
            Some(&csrf),
            &update_target,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let updated = body_json(response).await;
    assert_eq!(updated["name"], "主站 CDN");
    assert_eq!(updated["enabled"], false);
    assert_eq!(updated["last_status"], "pending");

    // 手动同步：没有证书文件 → 启用的目标记录 error，不给停用目标写结果
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            &format!("/api/domains/{id}/deploy"),
            &cookie,
            Some(&csrf),
            &json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let sync = body_json(response).await;
    let results = sync["results"].as_array().unwrap();
    assert_eq!(results.len(), 1, "只应同步启用的目标：{sync}");
    assert_eq!(results[0]["target_id"], clb_id);
    assert_eq!(results[0]["ok"], false);
    assert!(
        results[0]["message"]
            .as_str()
            .unwrap()
            .contains("证书文件不存在")
    );
    let targets = sync["targets"].as_array().unwrap();
    let clb_view = targets.iter().find(|t| t["id"] == clb_id).unwrap();
    assert_eq!(clb_view["last_status"], "error");
    assert!(
        clb_view["last_error"]
            .as_str()
            .unwrap()
            .contains("证书文件不存在")
    );
    let cdn_view = targets.iter().find(|t| t["id"] == target_id).unwrap();
    assert_eq!(cdn_view["last_status"], "pending");

    // 不存在的目标 / 域名 → 404
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            &format!("/api/domains/{id}/targets/99999"),
            &cookie,
            Some(&csrf),
            &update_target,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = app
        .clone()
        .oneshot(get_as("/api/domains/99999/targets", &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // 删除目标需要 CSRF
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/domains/{id}/targets/{clb_id}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = app
        .clone()
        .oneshot(delete_request(
            &format!("/api/domains/{id}/targets/{clb_id}"),
            &cookie,
            &csrf,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .clone()
        .oneshot(get_as(&format!("/api/domains/{id}/targets"), &cookie))
        .await
        .unwrap();
    assert_eq!(body_json(response).await.as_array().unwrap().len(), 1);

    // 删除域名后其同步目标一并删除
    let response = app
        .clone()
        .oneshot(delete_request(
            &format!("/api/domains/{id}?delete_certs=0"),
            &cookie,
            &csrf,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM deploy_targets")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(remaining, 0);

    // 事件记录（目标名称 / 摘要，不含任何密钥）
    let response = app
        .clone()
        .oneshot(get_as("/api/events?limit=50", &cookie))
        .await
        .unwrap();
    let events = body_json(response).await;
    let messages: Vec<String> = events
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|event| event["message"].as_str().map(str::to_string))
        .collect();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("新增证书同步目标：阿里云 CDN（sync.example.com）")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("修改证书同步目标：阿里云 CDN（sync.example.com） · 主站 CDN")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("删除证书同步目标：腾讯云 CLB")),
        "{messages:?}"
    );

    wait_for_events_to_settle(&app, &cookie).await;
    state.frpc.shutdown().await;
}
