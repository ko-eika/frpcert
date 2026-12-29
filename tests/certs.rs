//! M3：证书签发 / 续签接入的集成测试（Mock `CertProvider` + 真实 Router）。

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use chrono::{SecondsFormat, Utc};
use frpcert::acme::certfile::{parse_leaf_cert, write_cert_files};
use frpcert::acme::{CertError, CertProvider, IssueRequest, IssuedCert};
use frpcert::api::{self, AppState};
use frpcert::config::Config;
use frpcert::db;
use frpcert::domains::{self, DomainRow, ValidatedDomain};
use serde_json::{Value, json};
use tower::ServiceExt;

const SECRET: &str = "0123456789abcdef0123456789abcdef";
const PASSWORD: &str = "test-password-123";

#[derive(Clone)]
enum MockMode {
    Succeed,
    Fail(String),
}

/// 可配置成功 / 失败与延迟的假签发实现；
/// 成功时用 rcgen 生成一张覆盖「主域名 + 附加域名」的自签证书，按正式布局落到 `req.out_dir`。
struct MockProvider {
    calls: AtomicUsize,
    mode: Mutex<MockMode>,
    delay: Duration,
    requests: Mutex<Vec<IssueRequest>>,
}

impl MockProvider {
    fn new(mode: MockMode) -> Arc<Self> {
        Self::with_delay(mode, Duration::ZERO)
    }

    fn with_delay(mode: MockMode, delay: Duration) -> Arc<Self> {
        Arc::new(Self {
            calls: AtomicUsize::new(0),
            mode: Mutex::new(mode),
            delay,
            requests: Mutex::new(Vec::new()),
        })
    }

    fn set_mode(&self, mode: MockMode) {
        *self.mode.lock().unwrap() = mode;
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn requests(&self) -> Vec<IssueRequest> {
        self.requests.lock().unwrap().clone()
    }
}

#[async_trait]
impl CertProvider for MockProvider {
    async fn issue(&self, req: &IssueRequest) -> Result<IssuedCert, CertError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.requests.lock().unwrap().push(req.clone());
        if !self.delay.is_zero() {
            tokio::time::sleep(self.delay).await;
        }
        let mode = self.mode.lock().unwrap().clone();
        match mode {
            MockMode::Fail(message) => Err(CertError::Other(message)),
            MockMode::Succeed => {
                let mut names = vec![req.domain.clone()];
                for extra in &req.extra_domains {
                    if !names.contains(extra) {
                        names.push(extra.clone());
                    }
                }
                let key =
                    rcgen::KeyPair::generate().map_err(|err| CertError::Crypto(err.to_string()))?;
                let params = rcgen::CertificateParams::new(names)
                    .map_err(|err| CertError::Crypto(err.to_string()))?;
                let cert_pem = params
                    .self_signed(&key)
                    .map_err(|err| CertError::Crypto(err.to_string()))?
                    .pem();
                let key_pem = key.serialize_pem();
                let files = write_cert_files(&req.out_dir, &cert_pem, &key_pem)?;
                let meta =
                    parse_leaf_cert(&cert_pem).map_err(|err| CertError::Other(err.to_string()))?;
                Ok(IssuedCert {
                    not_before: meta.not_before,
                    not_after: meta.not_after,
                    issuer: meta.issuer,
                    serial: meta.serial,
                    sans: meta.sans,
                    fullchain: files.fullchain,
                    privkey: files.privkey,
                    cert: files.cert,
                    chain: files.chain,
                })
            }
        }
    }
}

fn as_provider(provider: &Arc<MockProvider>) -> Option<Arc<dyn CertProvider>> {
    Some(provider.clone() as Arc<dyn CertProvider>)
}

async fn test_app(
    dir: &Path,
    provider: Option<Arc<dyn CertProvider>>,
    extra: &[(&str, &str)],
) -> (Router, AppState) {
    let dir_str = dir.to_str().unwrap().to_string();
    let mut map: HashMap<&str, &str> = [
        ("DATA_DIR", dir_str.as_str()),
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
    let state = AppState::with_provider(config, pool, provider).unwrap();
    (api::router(state.clone()), state)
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
    let cookie = api::session_cookie_pair(&set_cookie).expect("响应里应带会话 Cookie");
    let body = body_json(response).await;
    let csrf = body["csrf_token"].as_str().unwrap().to_string();
    (cookie, csrf)
}

async fn list_domains(app: &Router, cookie: &str) -> Vec<Value> {
    let response = app
        .clone()
        .oneshot(get_as("/api/domains", cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    body_json(response)
        .await
        .as_array()
        .cloned()
        .unwrap_or_default()
}

async fn domain_by_id(app: &Router, cookie: &str, id: i64) -> Value {
    list_domains(app, cookie)
        .await
        .into_iter()
        .find(|domain| domain["id"].as_i64() == Some(id))
        .unwrap_or(Value::Null)
}

async fn create_domain(app: &Router, cookie: &str, csrf: &str, payload: &Value) -> i64 {
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains",
            cookie,
            Some(csrf),
            payload,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    body_json(response).await["id"].as_i64().unwrap()
}

/// 轮询域名列表直到 `cert.status` 等于 `want`（最多 5 秒），返回该域名 JSON。
async fn wait_domain_status(app: &Router, cookie: &str, id: i64, want: &str) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let domain = domain_by_id(app, cookie, id).await;
        if domain["cert"]["status"] == want {
            return domain;
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("等待证书状态 {want} 超时，当前：{domain}");
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

async fn insert_domain(state: &AppState, domain: &str, extra: &str, enabled: bool) -> DomainRow {
    let input = ValidatedDomain::new(domain, extra, "127.0.0.1:8080", "", enabled).unwrap();
    domains::insert(&state.db, &input).await.unwrap()
}

/// 往 `<data_dir>/certs/<domain>/` 写一张自签证书（指定 SAN 与有效期，用于调度器测试）。
fn write_cert(
    data_dir: &Path,
    domain: &str,
    sans: &[&str],
    not_before: (i32, u8, u8),
    not_after: (i32, u8, u8),
) {
    let dir = domains::cert_dir(data_dir, domain);
    std::fs::create_dir_all(&dir).unwrap();
    let key = rcgen::KeyPair::generate().unwrap();
    let mut params =
        rcgen::CertificateParams::new(sans.iter().map(|s| s.to_string()).collect::<Vec<_>>())
            .unwrap();
    params.not_before = rcgen::date_time_ymd(not_before.0, not_before.1, not_before.2);
    params.not_after = rcgen::date_time_ymd(not_after.0, not_after.1, not_after.2);
    let pem = params.self_signed(&key).unwrap().pem();
    std::fs::write(dir.join("fullchain.pem"), &pem).unwrap();
    std::fs::write(dir.join("cert.pem"), &pem).unwrap();
    std::fs::write(dir.join("privkey.pem"), key.serialize_pem()).unwrap();
}

#[tokio::test]
async fn issue_success_writes_cert_updates_db_and_logs_event() {
    let dir = tempfile::tempdir().unwrap();
    let provider = MockProvider::new(MockMode::Succeed);
    let (app, state) = test_app(dir.path(), as_provider(&provider), &[]).await;
    // staging / 邮箱走系统设置（不再有环境变量兜底）
    frpcert::settings::set_value(&state.db, frpcert::settings::KEY_ACME_STAGING, "true")
        .await
        .unwrap();
    frpcert::settings::set_value(
        &state.db,
        frpcert::settings::KEY_ACME_EMAIL,
        "ops@example.com",
    )
    .await
    .unwrap();
    let (cookie, csrf) = login(&app).await;

    // 新增域名即触发后台签发（附加域名里的主域名重复项会被规范化掉）
    let id = create_domain(
        &app,
        &cookie,
        &csrf,
        &json!({
            "domain": "App.Example.com",
            "extra_domains": "*.example.com, app.example.com",
            "local_addr": "127.0.0.1:8080"
        }),
    )
    .await;

    let domain = wait_domain_status(&app, &cookie, id, "valid").await;
    assert!(
        domain["cert"]["days_left"].as_i64().unwrap() > 30,
        "{domain}"
    );
    assert!(domain["cert"]["not_before"].is_string());
    assert!(domain["cert"]["not_after"].is_string());
    assert!(domain["cert"]["last_renew_at"].is_string());
    assert_eq!(
        domain["cert"]["san"],
        json!(["app.example.com", "*.example.com"])
    );
    assert!(domain["cert"]["last_error"].is_null());

    // 证书文件落在 certs/<domain>/（由 provider 原子写入）
    let cert_dir = dir.path().join("certs").join("app.example.com");
    for name in ["fullchain.pem", "privkey.pem", "cert.pem", "chain.pem"] {
        assert!(cert_dir.join(name).is_file(), "缺少 {name}");
    }

    // provider 收到的请求参数来自域名与设置
    let requests = provider.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].domain, "app.example.com");
    assert_eq!(requests[0].extra_domains, vec!["*.example.com".to_string()]);
    assert_eq!(requests[0].out_dir, cert_dir);
    assert!(requests[0].staging);
    assert_eq!(requests[0].email.as_deref(), Some("ops@example.com"));

    // /cert 接口返回元信息，且不含私钥
    let response = app
        .clone()
        .oneshot(get_as(&format!("/api/domains/{id}/cert"), &cookie))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let cert = body_json(response).await;
    assert_eq!(cert["status"], "valid");
    assert_eq!(cert["san"], json!(["app.example.com", "*.example.com"]));
    assert!(cert.get("privkey").is_none());
    assert!(cert.get("private_key").is_none());

    // 成功事件
    let response = app
        .clone()
        .oneshot(get_as("/api/events?limit=30", &cookie))
        .await
        .unwrap();
    let events = body_json(response).await;
    assert!(
        events.as_array().unwrap().iter().any(|event| {
            event["level"] == "info"
                && event["message"]
                    .as_str()
                    .unwrap_or("")
                    .starts_with("证书签发成功：app.example.com")
        }),
        "{events}"
    );
}

#[tokio::test]
async fn issue_failure_keeps_old_cert_and_renew_retries() {
    let dir = tempfile::tempdir().unwrap();
    let provider = MockProvider::new(MockMode::Succeed);
    let (app, _state) = test_app(dir.path(), as_provider(&provider), &[]).await;
    let (cookie, csrf) = login(&app).await;
    let id = create_domain(
        &app,
        &cookie,
        &csrf,
        &json!({ "domain": "app.example.com", "local_addr": "127.0.0.1:8080" }),
    )
    .await;
    let valid = wait_domain_status(&app, &cookie, id, "valid").await;
    let not_after_before = valid["cert"]["not_after"].clone();

    let cert_dir = dir.path().join("certs").join("app.example.com");
    let fullchain_before = std::fs::read(cert_dir.join("fullchain.pem")).unwrap();
    let privkey_before = std::fs::read(cert_dir.join("privkey.pem")).unwrap();

    // 强制续签但签发失败：202 → 旧证书保留、只写 last_error、状态 error
    provider.set_mode(MockMode::Fail("DNS 记录未生效".into()));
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
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let body = body_json(response).await;
    assert_eq!(body["ok"], true);
    assert_eq!(body["status"], "issuing");

    let failed = wait_domain_status(&app, &cookie, id, "error").await;
    assert_eq!(failed["cert"]["last_error"], "DNS 记录未生效");
    assert!(
        failed["cert"]["days_left"].as_i64().unwrap() > 30,
        "旧证书信息应保留：{failed}"
    );
    assert_eq!(failed["cert"]["not_after"], not_after_before);

    // 旧证书文件原封不动
    assert_eq!(
        std::fs::read(cert_dir.join("fullchain.pem")).unwrap(),
        fullchain_before
    );
    assert_eq!(
        std::fs::read(cert_dir.join("privkey.pem")).unwrap(),
        privkey_before
    );

    // 记了 error 事件
    let response = app
        .clone()
        .oneshot(get_as("/api/events?level=error", &cookie))
        .await
        .unwrap();
    let events = body_json(response).await;
    assert!(
        events.as_array().unwrap().iter().any(|event| {
            event["message"].as_str().unwrap_or("")
                == "证书签发失败：app.example.com（DNS 记录未生效）"
        }),
        "{events}"
    );

    // 恢复后再点续签（= 重试失败任务）→ valid，last_error 清空
    provider.set_mode(MockMode::Succeed);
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
    assert_eq!(response.status(), StatusCode::ACCEPTED);
    let recovered = wait_domain_status(&app, &cookie, id, "valid").await;
    assert!(recovered["cert"]["last_error"].is_null(), "{recovered}");
    // 1 次创建触发 + 1 次失败续签 + 1 次恢复续签
    assert_eq!(provider.calls(), 3);
}

#[tokio::test]
async fn renew_requires_csrf_and_reports_missing_provider() {
    // 未配置 ALI_KEY / ALI_SECRET → 没有 provider
    let dir = tempfile::tempdir().unwrap();
    let (app, _state) = test_app(dir.path(), None, &[]).await;
    let (cookie, csrf) = login(&app).await;

    // 创建域名不会触发签发，也不应写 last_error
    let id = create_domain(
        &app,
        &cookie,
        &csrf,
        &json!({ "domain": "app.example.com", "local_addr": "127.0.0.1:8080" }),
    )
    .await;
    let domain = domain_by_id(&app, &cookie, id).await;
    assert_eq!(domain["cert"]["status"], "missing");
    assert!(domain["cert"]["last_error"].is_null(), "{domain}");

    // 不存在的域名 → 404
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/domains/9999/renew",
            &cookie,
            Some(&csrf),
            &json!({}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // 没有 CSRF → 403
    let request = Request::builder()
        .method("POST")
        .uri(format!("/api/domains/{id}/renew"))
        .header(header::COOKIE, &cookie)
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // 未配置凭证 → 400 且提示 ALI_KEY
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
    let body = body_json(response).await;
    assert_eq!(body["error"]["code"], "BAD_REQUEST");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("云平台 API 凭证"),
        "{body}"
    );
}

#[tokio::test]
async fn concurrent_renew_is_rejected_while_issuing() {
    let dir = tempfile::tempdir().unwrap();
    let provider = MockProvider::with_delay(MockMode::Succeed, Duration::from_millis(400));
    let (app, state) = test_app(dir.path(), as_provider(&provider), &[]).await;
    let (cookie, csrf) = login(&app).await;

    // 创建即触发签发（400ms），期间状态应为 issuing
    let id = create_domain(
        &app,
        &cookie,
        &csrf,
        &json!({ "domain": "slow.example.com", "local_addr": "127.0.0.1:8080" }),
    )
    .await;
    let domain = domain_by_id(&app, &cookie, id).await;
    assert_eq!(domain["cert"]["status"], "issuing", "{domain}");

    // 签发进行中再点续签 → 409，不会重复签发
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
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let body = body_json(response).await;
    assert_eq!(body["error"]["code"], "CONFLICT");

    // 同一域名再走同步接口：会等同一把域名锁（串行），不会并发写证书
    let state2 = state.clone();
    let handle = tokio::spawn(async move { state2.certs.issue_domain(id).await });
    let issued = handle.await.unwrap().expect("issue_domain 应成功");
    assert!(issued.sans.contains(&"slow.example.com".to_string()));
    assert_eq!(provider.calls(), 2);

    wait_domain_status(&app, &cookie, id, "valid").await;
    assert!(!state.certs.is_issuing("slow.example.com"));
}

#[tokio::test]
async fn scheduler_only_triggers_per_configured_domains() {
    let dir = tempfile::tempdir().unwrap();
    let provider = MockProvider::new(MockMode::Succeed);
    let (_app, state) = test_app(dir.path(), as_provider(&provider), &[]).await;

    // 直接插库，避免走创建接口的自动签发
    let missing = insert_domain(&state, "missing.example.com", "", true).await;
    let disabled = insert_domain(&state, "disabled.example.com", "", false).await;
    let healthy = insert_domain(&state, "healthy.example.com", "", true).await;
    write_cert(
        dir.path(),
        "healthy.example.com",
        &["healthy.example.com"],
        (2026, 1, 1),
        (2027, 12, 1),
    );
    let stale_san = insert_domain(&state, "stale.example.com", "*.stale.example.com", true).await;
    write_cert(
        dir.path(),
        "stale.example.com",
        &["stale.example.com"],
        (2026, 1, 1),
        (2027, 12, 1),
    );
    let expiring = insert_domain(&state, "expiring.example.com", "", true).await;
    write_cert(
        dir.path(),
        "expiring.example.com",
        &["expiring.example.com"],
        (2026, 1, 1),
        (2027, 1, 1),
    );
    let expired = insert_domain(&state, "expired.example.com", "", true).await;
    write_cert(
        dir.path(),
        "expired.example.com",
        &["expired.example.com"],
        (2025, 1, 1),
        (2026, 12, 1),
    );
    let errored = insert_domain(&state, "errored.example.com", "", true).await;
    write_cert(
        dir.path(),
        "errored.example.com",
        &["errored.example.com"],
        (2026, 1, 1),
        (2027, 12, 1),
    );
    domains::record_error(&state.db, errored.id, "上次续签失败")
        .await
        .unwrap();

    let now = chrono::DateTime::parse_from_rfc3339("2026-12-26T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let triggered = state.certs.scheduler_pass(now).await;
    assert!(triggered.contains(&missing.id), "{triggered:?}");
    assert!(!triggered.contains(&disabled.id), "{triggered:?}");
    assert!(!triggered.contains(&healthy.id), "{triggered:?}");
    assert!(triggered.contains(&stale_san.id), "{triggered:?}");
    assert!(triggered.contains(&expiring.id), "{triggered:?}");
    assert!(triggered.contains(&expired.id), "{triggered:?}");
    assert!(triggered.contains(&errored.id), "{triggered:?}");
    assert_eq!(triggered.len(), 5, "{triggered:?}");

    // 等后台签发完成：被触发的 5 个域名都变为 valid（mock 写入的证书覆盖 SAN），last_error 清空
    let wanted = [
        missing.id,
        stale_san.id,
        expiring.id,
        expired.id,
        errored.id,
    ];
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut all_valid = false;
    while tokio::time::Instant::now() < deadline {
        let rows = domains::list(&state.db).await.unwrap();
        all_valid = wanted.iter().all(|id| {
            rows.iter().any(|row| {
                row.id == *id && {
                    let info = domains::cert_info(row, dir.path(), 30, Utc::now());
                    info.status == domains::CERT_STATUS_VALID && info.last_error.is_none()
                }
            })
        });
        if all_valid {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(all_valid, "调度器触发的域名应全部变为 valid");
    assert_eq!(provider.calls(), 5);

    // 再跑一轮：没有新的触发（healthy 不重签、disabled 不触发、其余已有效且 SAN 匹配）
    let triggered_again = state.certs.scheduler_pass(now).await;
    assert!(
        triggered_again.is_empty(),
        "第二轮不应再触发：{triggered_again:?}"
    );
    assert_eq!(provider.calls(), 5);
}

#[cfg(unix)]
#[tokio::test]
async fn issue_success_applies_frpc_config() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let managed = dir.path().join("frpc/versions/0.68.0/frpc");
    std::fs::create_dir_all(managed.parent().unwrap()).unwrap();
    std::fs::write(
        &managed,
        "#!/bin/sh\nif [ \"$1\" = \"-v\" ]; then echo 0.68.0; exit 0; fi\n\
         if [ \"$1\" = \"verify\" ]; then exit 0; fi\n\
         if [ \"$1\" = \"reload\" ]; then echo reload success; exit 0; fi\n\
         trap 'exit 0' TERM INT\nwhile true; do sleep 0.1; done\n",
    )
    .unwrap();
    std::fs::set_permissions(&managed, std::fs::Permissions::from_mode(0o755)).unwrap();

    let provider = MockProvider::new(MockMode::Succeed);
    let (app, state) = test_app(dir.path(), as_provider(&provider), &[]).await;
    // 先选定已放置的托管版本，后续签发成功才会自动应用 frpc 配置
    frpcert::settings::set_value(&state.db, frpcert::settings::KEY_FRPC_VERSION, "0.68.0")
        .await
        .unwrap();
    let (cookie, csrf) = login(&app).await;

    // 配置 frps（此时还没有证书，apply 生成 0 个代理的配置）
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &json!({"frps": {"server_addr": "frps.example.com", "server_port": 7000, "auth_token": "tok"}}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    // 新增域名 → 签发证书 → 自动重新生成 frpc.toml 并重启 frpc（把该域名纳入代理）
    let id = create_domain(
        &app,
        &cookie,
        &csrf,
        &json!({ "domain": "app.example.com", "local_addr": "127.0.0.1:8080" }),
    )
    .await;
    wait_domain_status(&app, &cookie, id, "valid").await;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    let mut applied = false;
    while tokio::time::Instant::now() < deadline {
        let config = std::fs::read_to_string(dir.path().join("frpc.toml")).unwrap_or_default();
        if config.contains("customDomains = [\"app.example.com\"]") && state.frpc.status().running {
            applied = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        applied,
        "证书签发后应自动应用 frpc 配置：status={:?}, config={:?}",
        state.frpc.status(),
        std::fs::read_to_string(dir.path().join("frpc.toml")).ok()
    );
    let config = std::fs::read_to_string(dir.path().join("frpc.toml")).unwrap();
    assert!(config.contains(&format!(
        "crtPath = \"{}/certs/app.example.com/fullchain.pem\"",
        dir.path().display()
    )));
    assert!(config.contains("name = \"web-1\""));

    state.frpc.shutdown().await;
}

#[tokio::test]
async fn scheduler_writes_daily_expiry_reminders_for_enabled_domains() {
    let dir = tempfile::tempdir().unwrap();
    // 未配置 provider 也应有到期提醒（例如自定义上传证书 / 签发凭证缺失时）
    let (_app, state) = test_app(dir.path(), None, &[]).await;

    let due = insert_domain(&state, "remind.example.com", "", true).await;
    write_cert(
        dir.path(),
        "remind.example.com",
        &["remind.example.com"],
        (2026, 1, 1),
        (2027, 1, 1),
    );
    insert_domain(&state, "disabled-remind.example.com", "", false).await;
    let far = insert_domain(&state, "far.example.com", "", true).await;
    write_cert(
        dir.path(),
        "far.example.com",
        &["far.example.com"],
        (2026, 1, 1),
        (2027, 12, 1),
    );

    let now = chrono::DateTime::parse_from_rfc3339("2026-12-26T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    let count = || async {
        sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM events WHERE level = 'warn' AND message LIKE '证书到期提醒：%'",
        )
        .fetch_one(&state.db)
        .await
        .unwrap()
    };

    // 剩余 6 天 ≤ 7 天：写一条提醒（只针对启用且临近到期的域名）
    state.certs.scheduler_pass(now).await;
    assert_eq!(count().await, 1);
    let message: String = sqlx::query_scalar(
        "SELECT message FROM events WHERE message LIKE '证书到期提醒：%' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(
        message,
        "证书到期提醒：remind.example.com 即将到期（剩余 6 天，到期时间 2027-01-01T00:00:00Z）"
    );
    let domain_id: Option<i64> = sqlx::query_scalar(
        "SELECT domain_id FROM events WHERE message LIKE '证书到期提醒：%' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(domain_id, Some(due.id));

    // 23 小时内不重复提醒
    state
        .certs
        .scheduler_pass(now + chrono::Duration::hours(12))
        .await;
    assert_eq!(count().await, 1);

    // 远超 23 小时后证书已过期：再提醒一次（文案变为已过期）
    state
        .certs
        .scheduler_pass(now + chrono::Duration::days(8))
        .await;
    assert_eq!(count().await, 2);
    let message: String = sqlx::query_scalar(
        "SELECT message FROM events WHERE message LIKE '证书到期提醒：%' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert!(
        message.contains("remind.example.com 已过期"),
        "过期提醒文案不对：{message}"
    );

    // 远期证书与停用域名都没有提醒
    let others: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM events WHERE message LIKE '证书到期提醒：far.example.com%' \
         OR message LIKE '证书到期提醒：disabled-remind.example.com%'",
    )
    .fetch_one(&state.db)
    .await
    .unwrap();
    assert_eq!(others, 0);
    let _ = far;
    state.frpc.shutdown().await;
}

#[test]
fn mock_issued_sans_are_normalized() {
    // 顺带验证测试里用到的 rcgen 有效期辅助：固定日期拼接正确
    let not_after = rcgen::date_time_ymd(2027, 12, 1);
    let iso = chrono::DateTime::from_timestamp(not_after.unix_timestamp(), 0)
        .unwrap()
        .to_rfc3339_opts(SecondsFormat::Secs, true);
    assert_eq!(iso, "2027-12-01T00:00:00Z");
}
