//! frpc 版本管理测试：用本机临时 HTTP 服务模拟 frp release 资源（校验 / 安装 / 切换 / 删除）。
//! 假 frpc 用 shell 脚本，因此仅 unix。

#![cfg(unix)]

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::routing::get;
use frpcert::api::{self, AppState};
use frpcert::config::Config;
use frpcert::db;
use frpcert::frpc::{FrpcManager, FrpcStatus};
use frpcert::frpc_versions::{self, installed_versions};
use frpcert::settings::Settings;
use serde_json::{Value, json};
use tower::ServiceExt;

fn tar_gz(version: &str, script: &str) -> Vec<u8> {
    use std::io::Write;

    let (os, arch) = frpc_versions::platform_triplet().unwrap();
    let mut builder = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_size(script.len() as u64);
    header.set_mode(0o755);
    header.set_cksum();
    builder
        .append_data(
            &mut header,
            format!("frp_{version}_{os}_{arch}/frpc"),
            script.as_bytes(),
        )
        .unwrap();
    let tar_bytes = builder.into_inner().unwrap();
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&tar_bytes).unwrap();
    encoder.finish().unwrap()
}

struct ReleaseServer {
    base: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for ReleaseServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// 起一个只提供指定版本 checksums + tar.gz 的本机 HTTP 服务。
async fn serve_release(version: &str, reported_version: &str, tamper: bool) -> ReleaseServer {
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = \"-v\" ] || [ \"$1\" = \"--version\" ]; then echo \"{reported_version}\"; exit 0; fi\nexit 0\n"
    );
    serve_release_with_script(version, &script, tamper).await
}

/// 起一个提供指定版本 checksums + tar.gz 的本机 HTTP 服务（自定义 frpc 脚本）。
async fn serve_release_with_script(version: &str, script: &str, tamper: bool) -> ReleaseServer {
    let (os, arch) = frpc_versions::platform_triplet().unwrap();
    let asset = frpc_versions::asset_name(version, &os, &arch);
    let archive = tar_gz(version, script);
    let mut checksum = frpc_versions::sha256_hex(&archive);
    if tamper {
        checksum = "0".repeat(64);
    }
    let checksums = format!("{checksum}  {asset}\n");

    let checksum_path = format!("/v{version}/frp_sha256_checksums.txt");
    let asset_path = format!("/v{version}/{asset}");
    let router = Router::new()
        .route(
            &checksum_path,
            get({
                let checksums = checksums.clone();
                move || {
                    let checksums = checksums.clone();
                    async move { checksums }
                }
            }),
        )
        .route(
            &asset_path,
            get({
                let archive = archive.clone();
                move || {
                    let archive = archive.clone();
                    async move { archive }
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    ReleaseServer {
        base: format!("http://{addr}"),
        task,
    }
}

/// 可真正被 FrpcManager 用来 verify / -c 运行的假 frpc release。
async fn serve_runnable_release(version: &str) -> ReleaseServer {
    let script = format!(
        r#"#!/bin/sh
if [ "$1" = "-v" ] || [ "$1" = "--version" ]; then echo "{version}"; exit 0; fi
if [ "$1" = "verify" ]; then echo "verify ok"; exit 0; fi
if [ "$1" = "reload" ]; then echo "reload success"; exit 0; fi
if [ "$1" = "-c" ]; then trap 'exit 0' TERM INT; while true; do sleep 0.1; done; fi
exit 2
"#
    );
    serve_release_with_script(version, &script, false).await
}

/// 任意路径前缀都提供指定版本 checksums + tar.gz（模拟「镜像前缀 + GitHub releases 地址」的下载路径，
/// 例如 `http://127.0.0.1:PORT/https://github.com/fatedier/frp/releases/download/v0.68.0/...`）。
async fn serve_release_any_path(version: &str) -> ReleaseServer {
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = \"-v\" ] || [ \"$1\" = \"--version\" ]; then echo \"{version}\"; exit 0; fi\nexit 0\n"
    );
    let (os, arch) = frpc_versions::platform_triplet().unwrap();
    let asset = frpc_versions::asset_name(version, &os, &arch);
    let archive = tar_gz(version, &script);
    let checksum = frpc_versions::sha256_hex(&archive);
    let checksums = format!("{checksum}  {asset}\n");
    let checksum_suffix = format!("/v{version}/frp_sha256_checksums.txt");
    let asset_suffix = format!("/v{version}/{asset}");
    let router = Router::new().route(
        "/{*path}",
        get(
            move |axum::extract::Path(path): axum::extract::Path<String>| {
                let checksums = checksums.clone();
                let archive = archive.clone();
                let checksum_suffix = checksum_suffix.clone();
                let asset_suffix = asset_suffix.clone();
                async move {
                    if path.ends_with(&checksum_suffix) {
                        axum::response::Response::builder()
                            .status(StatusCode::OK)
                            .body(Body::from(checksums))
                            .unwrap()
                    } else if path.ends_with(&asset_suffix) {
                        axum::response::Response::builder()
                            .status(StatusCode::OK)
                            .body(Body::from(archive))
                            .unwrap()
                    } else {
                        axum::response::Response::builder()
                            .status(StatusCode::NOT_FOUND)
                            .body(Body::empty())
                            .unwrap()
                    }
                }
            },
        ),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    ReleaseServer {
        base: format!("http://{addr}"),
        task,
    }
}

#[tokio::test]
async fn download_uses_resolved_base_from_releases_source_behind_mirror() {
    // 源写成「镜像前缀 + GitHub releases 地址」：解析出 {前缀}https://github.com/.../releases/download 再下载
    let dir = tempfile::tempdir().unwrap();
    let mirror = serve_release_any_path("0.68.0").await;
    let source = format!("{}/https://github.com/fatedier/frp/releases", mirror.base);
    let path = frpc_versions::download_and_install_from_sources(
        dir.path(),
        "0.68.0",
        std::slice::from_ref(&source),
    )
    .await
    .unwrap();
    assert_eq!(path, dir.path().join("frpc/versions/0.68.0/frpc"));
    assert_eq!(installed_versions(dir.path()), vec!["0.68.0".to_string()]);
}

#[tokio::test]
async fn download_verifies_checksum_and_installs_managed_binary() {
    let dir = tempfile::tempdir().unwrap();
    let server = serve_release("0.68.0", "0.68.0", false).await;
    let path = frpc_versions::download_and_install(dir.path(), "v0.68.0", &server.base)
        .await
        .unwrap();
    assert_eq!(path, dir.path().join("frpc/versions/0.68.0/frpc"));
    let content = std::fs::read_to_string(&path).unwrap();
    assert!(content.contains("echo \"0.68.0\""), "{content}");
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o755, "安装的 frpc 应可执行");
    assert_eq!(installed_versions(dir.path()), vec!["0.68.0".to_string()]);

    // 重复安装同版本应覆盖成功，不留下临时文件
    let again = frpc_versions::download_and_install(dir.path(), "0.68.0", &server.base)
        .await
        .unwrap();
    assert_eq!(again, path);
    let leftovers: Vec<String> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != "frpc")
        .collect();
    assert!(leftovers.is_empty(), "不应残留临时文件：{leftovers:?}");
}

#[tokio::test]
async fn download_rejects_checksum_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let server = serve_release("0.68.0", "0.68.0", true).await;
    let err = frpc_versions::download_and_install(dir.path(), "0.68.0", &server.base)
        .await
        .unwrap_err();
    assert!(err.contains("SHA-256 校验失败"), "err = {err}");
    assert!(installed_versions(dir.path()).is_empty());
}

#[tokio::test]
async fn download_rejects_binary_with_wrong_reported_version() {
    let dir = tempfile::tempdir().unwrap();
    let server = serve_release("0.68.0", "0.61.2", false).await;
    let err = frpc_versions::download_and_install(dir.path(), "0.68.0", &server.base)
        .await
        .unwrap_err();
    assert!(err.contains("不一致"), "err = {err}");
    assert!(installed_versions(dir.path()).is_empty());
    assert!(
        !dir.path().join("frpc/versions/0.68.0/frpc").exists(),
        "版本不符时不能留下可执行文件"
    );
}

#[tokio::test]
async fn download_rejects_bad_version_before_network() {
    let dir = tempfile::tempdir().unwrap();
    let err = frpc_versions::download_and_install(dir.path(), "../../etc", "http://127.0.0.1:1")
        .await
        .unwrap_err();
    assert!(err.contains("版本号格式"), "err = {err}");
    let err = frpc_versions::download_and_install(dir.path(), "0.68.0", "http://127.0.0.1:1/")
        .await
        .unwrap_err();
    assert!(err.contains("下载校验文件失败"), "err = {err}");
}

#[tokio::test]
async fn download_from_sources_falls_back_to_next_source() {
    // 第一个源校验和不匹配 → 自动换第二个源并安装成功
    let bad = serve_release("0.68.0", "0.68.0", true).await;
    let good = serve_release("0.68.0", "0.68.0", false).await;
    let dir = tempfile::tempdir().unwrap();
    let path = frpc_versions::download_and_install_from_sources(
        dir.path(),
        "0.68.0",
        &[
            " http://127.0.0.1:1 ".to_string(),
            bad.base.clone(),
            good.base.clone(),
        ],
    )
    .await
    .unwrap();
    assert_eq!(path, dir.path().join("frpc/versions/0.68.0/frpc"));
    assert_eq!(installed_versions(dir.path()), vec!["0.68.0".to_string()]);

    // 全部源都失败 → 汇总每个源的失败原因，不留下已安装版本
    let dir = tempfile::tempdir().unwrap();
    let err = frpc_versions::download_and_install_from_sources(
        dir.path(),
        "0.68.0",
        &[bad.base.clone(), "http://127.0.0.1:1".to_string()],
    )
    .await
    .unwrap_err();
    assert!(err.contains("所有下载源都失败了"), "err = {err}");
    assert!(err.contains("SHA-256 校验失败"), "err = {err}");
    assert!(err.contains("下载校验文件失败"), "err = {err}");
    assert!(err.contains(&bad.base), "err = {err}");
    assert!(installed_versions(dir.path()).is_empty());

    // 全是空白源 → 与单源一样明确报错
    let err =
        frpc_versions::download_and_install_from_sources(dir.path(), "0.68.0", &[" ".to_string()])
            .await
            .unwrap_err();
    assert!(err.contains("下载源地址为空"), "err = {err}");
}

// ── API 流程 ─────────────────────────────────────────────────────────

const SECRET: &str = "0123456789abcdef0123456789abcdef";
const PASSWORD: &str = "test-password-123";

async fn body_json(response: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

async fn login(app: &Router) -> (String, String) {
    let request = Request::builder()
        .method("POST")
        .uri("/api/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"username": "admin", "password": PASSWORD}).to_string(),
        ))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let set_cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let cookie = api::session_cookie_pair(&set_cookie).unwrap();
    let body = body_json(response).await;
    let csrf = body["csrf_token"].as_str().unwrap().to_string();
    (cookie, csrf)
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

async fn test_app(dir: &std::path::Path, download_base: &str) -> (Router, AppState) {
    let data = dir.to_str().unwrap().to_string();
    let map: HashMap<&str, &str> = [
        ("DATA_DIR", data.as_str()),
        ("BASE_PATH", "/"),
        ("ADMIN_USER", "admin"),
        ("ADMIN_PASSWORD", PASSWORD),
        ("SESSION_SECRET", SECRET),
    ]
    .into_iter()
    .collect();
    let config = Config::from_lookup(|key| map.get(key).map(|value| value.to_string())).unwrap();
    let pool = db::open(&config.data_dir).await.unwrap();
    // 默认版本设成 0.61.2（尚未安装），下载源指向本机 mock 服务，方便测试「下载安装 0.68.0 后切换」
    let mut settings = Settings::load(&pool, &config).await.unwrap();
    settings.frpc_version = "0.61.2".into();
    settings.frpc_download_bases = vec![download_base.to_string()];
    settings.frpc_releases_apis = vec!["http://127.0.0.1:1/releases".into()];
    settings.save(&pool).await.unwrap();
    let state = AppState::new(config, pool).unwrap();
    let router = api::router(state.clone());
    (router, state)
}

#[tokio::test]
async fn api_can_download_install_select_and_delete_version() {
    let dir = tempfile::tempdir().unwrap();
    let server = serve_release("0.68.0", "0.68.0", false).await;
    let (app, state) = test_app(dir.path(), &server.base).await;
    let (cookie, csrf) = login(&app).await;

    // 初始：默认版本 0.61.2 尚未安装，只有它一项（pending）
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/frpc/versions")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["active"], "0.61.2");
    assert_eq!(body["download_base"], server.base);
    let versions = body["versions"].as_array().unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0]["version"], "0.61.2");
    assert_eq!(versions[0]["installed"], false);
    assert_eq!(versions[0]["active"], true);

    // 下载：没有 CSRF → 403
    let download = json!({"version": "0.68.0"});
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/frpc/versions/download",
            &cookie,
            None,
            &download,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);

    // 正常下载安装
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/frpc/versions/download",
            &cookie,
            Some(&csrf),
            &download,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    let installed = body["versions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["version"] == "0.68.0")
        .expect("下载后应列出 0.68.0");
    assert_eq!(installed["installed"], true);
    assert_eq!(installed["active"], false);
    assert!(
        installed["path"]
            .as_str()
            .unwrap()
            .ends_with("frpc/versions/0.68.0/frpc")
    );

    // 下载不存在 / 非法版本 → 400
    for bad in [json!({"version": "9.9.9"}), json!({"version": "../x"})] {
        let response = app
            .clone()
            .oneshot(request_json(
                "POST",
                "/api/frpc/versions/download",
                &cookie,
                Some(&csrf),
                &bad,
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "payload {bad}");
    }

    // 选中 0.68.0
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &json!({"frpc": {"version": "0.68.0"}}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await["frpc"]["version"], "0.68.0");
    let stored: Option<String> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'frpc.version'")
            .fetch_optional(&state.db)
            .await
            .unwrap();
    assert_eq!(stored.as_deref(), Some("0.68.0"));

    // 版本列表的 active 与进程状态选中项同步
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/frpc/versions")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(body_json(response).await["active"], "0.68.0");
    let status = wait_status(&state.frpc, |status| status.selected_version == "0.68.0").await;
    assert!(status.installed);
    assert_eq!(status.version.as_deref(), Some("0.68.0"));

    // 正在使用的版本不能删除
    let response = app
        .clone()
        .oneshot(delete_request("/api/frpc/versions/0.68.0", &cookie, &csrf))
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

    // 切到另一个版本（0.61.2 尚未安装）后可删除 0.68.0
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &json!({"frpc": {"version": "0.61.2"}}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let response = app
        .clone()
        .oneshot(delete_request("/api/frpc/versions/0.68.0", &cookie, &csrf))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["active"], "0.61.2");
    let versions = body["versions"].as_array().unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0]["version"], "0.61.2");
    assert_eq!(versions[0]["installed"], false);
    assert!(!dir.path().join("frpc/versions/0.68.0").exists());

    // 事件日志记录了下载、切版本、删除
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/events?limit=30")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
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
            .any(|m| m.contains("已下载并安装 frpc 0.68.0")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("更新设置：frpc.version")),
        "{messages:?}"
    );
    assert!(
        messages
            .iter()
            .any(|m| m.contains("已删除 frpc 版本 0.68.0")),
        "{messages:?}"
    );

    state.frpc.shutdown().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
}

// ── GitHub 可用版本列表 ──────────────────────────────────────────────

const RELEASES_JSON: &str = r#"[
  {"tag_name": "v0.61.2", "draft": false, "prerelease": false},
  {"tag_name": "v0.68.0", "draft": false, "prerelease": false},
  {"tag_name": "v0.69.0-rc1", "draft": false, "prerelease": true},
  {"tag_name": "v0.70.0", "draft": true, "prerelease": false},
  {"tag_name": "nightly", "draft": false, "prerelease": false}
]"#;

async fn serve_releases(status: u16, body: &'static str) -> ReleaseServer {
    let router = Router::new().route(
        "/releases",
        get(move || async move {
            (
                axum::http::StatusCode::from_u16(status).unwrap(),
                [(header::CONTENT_TYPE, "application/json")],
                body,
            )
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    ReleaseServer {
        base: format!("http://{addr}/releases"),
        task,
    }
}

#[tokio::test]
async fn available_versions_uses_github_api_and_falls_back() {
    let server = serve_releases(200, RELEASES_JSON).await;
    let view = frpc_versions::available_versions_view(&server.base).await;
    assert!(view.live, "message = {:?}", view.message);
    assert_eq!(
        view.versions,
        vec!["0.68.0".to_string(), "0.61.2".to_string()]
    );
    assert!(view.message.is_none());
    assert_eq!(view.source, server.base);

    // 非 2xx → 回退内置常用版本，并带原因
    let failing = serve_releases(403, "{}").await;
    let view = frpc_versions::available_versions_view(&failing.base).await;
    assert!(!view.live);
    assert_eq!(view.versions.len(), frpc_versions::KNOWN_VERSIONS.len());
    let msg = view.message.unwrap();
    assert!(msg.contains("回退到内置常用版本"), "{msg}");
    assert!(msg.contains("403"), "{msg}");

    // 连不上 → 同样回退
    let view = frpc_versions::available_versions_view("http://127.0.0.1:1/releases").await;
    assert!(!view.live);
    let msg = view.message.unwrap();
    assert!(msg.contains("无法从版本列表源获取版本列表"), "{msg}");
    assert!(msg.contains("127.0.0.1:1"), "{msg}");
}

#[tokio::test]
async fn available_versions_tries_multiple_sources_in_order() {
    let failing = serve_releases(503, "{}").await;
    let good = serve_releases(200, RELEASES_JSON).await;
    // 第一个源失败 → 自动尝试第二个源（逗号/顺序与配置一致）
    let view =
        frpc_versions::available_versions_view_sources(&[failing.base.clone(), good.base.clone()])
            .await;
    assert!(view.live, "message = {:?}", view.message);
    assert_eq!(view.source, good.base);
    assert_eq!(
        view.versions,
        vec!["0.68.0".to_string(), "0.61.2".to_string()]
    );
    assert!(view.message.is_none());

    // 所有源都失败 → 回退内置常用版本，消息里列出每个源的失败原因
    let view = frpc_versions::available_versions_view_sources(&[
        failing.base.clone(),
        "http://127.0.0.1:1/releases".to_string(),
    ])
    .await;
    assert!(!view.live);
    assert_eq!(view.source, failing.base);
    let msg = view.message.unwrap();
    assert!(msg.contains("503"), "{msg}");
    assert!(msg.contains("127.0.0.1:1"), "{msg}");
    assert!(msg.contains("回退到内置常用版本"), "{msg}");

    // 空列表 → 不回退请求网络，直接给出原因
    let view = frpc_versions::available_versions_view_sources(&[]).await;
    assert!(!view.live);
    assert_eq!(view.versions.len(), frpc_versions::KNOWN_VERSIONS.len());
    assert!(view.message.unwrap().contains("未配置版本列表源"));
}

#[tokio::test]
async fn api_exposes_available_versions_and_config_preview() {
    let dir = tempfile::tempdir().unwrap();
    let server = serve_releases(200, RELEASES_JSON).await;
    let data = dir.path().to_str().unwrap().to_string();
    let map: HashMap<&str, &str> = [
        ("DATA_DIR", data.as_str()),
        ("BASE_PATH", "/"),
        ("ADMIN_USER", "admin"),
        ("ADMIN_PASSWORD", PASSWORD),
        ("SESSION_SECRET", SECRET),
    ]
    .into_iter()
    .collect();
    let config = Config::from_lookup(|key| map.get(key).map(|value| value.to_string())).unwrap();
    let pool = db::open(&config.data_dir).await.unwrap();
    let mut settings = Settings::load(&pool, &config).await.unwrap();
    settings.frpc_releases_apis = vec![server.base.clone()];
    settings.save(&pool).await.unwrap();
    let state = AppState::new(config, pool).unwrap();
    let app = api::router(state.clone());
    let (cookie, _csrf) = login(&app).await;

    // 未登录 401
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/frpc/versions/available")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/frpc/versions/available")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["live"], true);
    assert_eq!(body["versions"], json!(["0.68.0", "0.61.2"]));
    assert_eq!(body["source"], server.base);

    // frpc 配置：还没有 frpc.toml 时为预览（token 脱敏）
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/frpc/config")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = body_json(response).await;
    assert_eq!(body["exists"], false);
    assert_eq!(body["source"], "preview");
    assert!(
        body["content"]
            .as_str()
            .unwrap()
            .contains("serverAddr = \"\"")
    );

    state.frpc.shutdown().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
}

#[tokio::test]
async fn api_uses_configured_download_sources_and_resets_to_default() {
    let dir = tempfile::tempdir().unwrap();
    let bad_release = serve_release("0.68.0", "0.68.0", true).await;
    let good_release = serve_release("0.68.0", "0.68.0", false).await;
    let failing_api = serve_releases(503, "{}").await;
    let good_api = serve_releases(200, RELEASES_JSON).await;
    let (app, state) = test_app(dir.path(), "http://127.0.0.1:1").await;
    let (cookie, csrf) = login(&app).await;

    let get = |uri: &str| {
        Request::builder()
            .uri(uri)
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap()
    };

    // 测试夹具保存的自定义源（127.0.0.1:1）相对内置默认值算自定义，默认值展示内置 GitHub 地址
    let body = body_json(app.clone().oneshot(get("/api/settings")).await.unwrap()).await;
    let download = &body["frpc"]["download"];
    assert_eq!(download["bases"], json!(["http://127.0.0.1:1"]));
    assert_eq!(
        download["releases_apis"],
        json!(["http://127.0.0.1:1/releases"])
    );
    assert_eq!(
        download["default_base"],
        "https://github.com/fatedier/frp/releases"
    );
    assert_eq!(
        download["default_releases_api"],
        "https://api.github.com/repos/fatedier/frp/releases"
    );
    assert_eq!(download["customized"], true);

    // 非法源 → 400，且不落库
    for (payload, expected) in [
        (
            json!({"frpc": {"download": {"bases": ["ftp://bad.example/frp"]}}}),
            "下载源",
        ),
        (
            json!({"frpc": {"download": {"bases": ["not a url"]}}}),
            "下载源",
        ),
        (
            json!({"frpc": {"download": {"releases_apis": ["file:///etc/passwd"]}}}),
            "版本列表源",
        ),
    ] {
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
    let body = body_json(app.clone().oneshot(get("/api/settings")).await.unwrap()).await;
    assert_eq!(
        body["frpc"]["download"]["bases"],
        json!(["http://127.0.0.1:1"])
    );

    // 保存多源（按顺序）：不可达 + 校验和不符 + 正常源；版本列表源同理
    let bases = json!([
        "http://127.0.0.1:1",
        bad_release.base.clone(),
        good_release.base.clone(),
    ]);
    let apis = json!([failing_api.base.clone(), good_api.base.clone()]);
    let payload =
        json!({"frpc": {"download": {"bases": bases.clone(), "releases_apis": apis.clone()}}});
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
    assert_eq!(body["frpc"]["download"]["bases"], bases);
    assert_eq!(body["frpc"]["download"]["releases_apis"], apis);
    assert_eq!(body["frpc"]["download"]["customized"], true);

    // 仅改下载源不应触发 frpc 应用
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        state.frpc.status().last_apply.is_none(),
        "仅修改下载源不应触发 apply"
    );

    // 版本列表接口：首个源失败 → 自动用第二个源
    let body = body_json(
        app.clone()
            .oneshot(get("/api/frpc/versions/available"))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["live"], true);
    assert_eq!(body["source"], good_api.base);
    assert_eq!(body["versions"], json!(["0.68.0", "0.61.2"]));

    // 版本视图展示完整有序下载源
    let body = body_json(
        app.clone()
            .oneshot(get("/api/frpc/versions"))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["download_base"], "http://127.0.0.1:1");
    assert_eq!(body["download_bases"], bases);

    // 下载接口：前两个源失败（不可达 / SHA-256 不符），自动回退到第三个源安装成功
    let response = app
        .clone()
        .oneshot(request_json(
            "POST",
            "/api/frpc/versions/download",
            &cookie,
            Some(&csrf),
            &json!({"version": "0.68.0"}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(dir.path().join("frpc/versions/0.68.0/frpc").is_file());

    // 空数组 → 恢复默认（环境变量/内置源）
    let payload = json!({"frpc": {"download": {"bases": [], "releases_apis": []}}});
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
    assert_eq!(
        body["frpc"]["download"]["bases"],
        json!(["https://github.com/fatedier/frp/releases"])
    );
    assert_eq!(
        body["frpc"]["download"]["releases_apis"],
        json!(["https://api.github.com/repos/fatedier/frp/releases"])
    );
    assert_eq!(body["frpc"]["download"]["customized"], false);

    // 事件只记设置键名，不记源地址
    let events = body_json(
        app.clone()
            .oneshot(
                Request::builder()
                    .uri("/api/events?limit=50")
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap(),
    )
    .await;
    let messages: Vec<String> = events
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|event| event["message"].as_str().map(str::to_string))
        .collect();
    assert!(
        messages.iter().any(|m| m.contains("frpc.download_bases")),
        "{messages:?}"
    );
    for message in &messages {
        assert!(!message.contains("bad.example"), "{message}");
        assert!(!message.contains(&bad_release.base), "{message}");
        assert!(!message.contains(&good_release.base), "{message}");
    }

    state.frpc.shutdown().await;
}

#[tokio::test]
async fn settings_accept_releases_source_and_derive_versions_api() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().to_str().unwrap().to_string();
    let map: HashMap<&str, &str> = [
        ("DATA_DIR", data.as_str()),
        ("BASE_PATH", "/"),
        ("ADMIN_USER", "admin"),
        ("ADMIN_PASSWORD", PASSWORD),
        ("SESSION_SECRET", SECRET),
    ]
    .into_iter()
    .collect();
    let config = Config::from_lookup(|key| map.get(key).map(|value| value.to_string())).unwrap();
    let pool = db::open(&config.data_dir).await.unwrap();
    let state = AppState::new(config.clone(), pool.clone()).unwrap();
    let app = api::router(state.clone());
    let (cookie, csrf) = login(&app).await;

    let get = |uri: &str| {
        Request::builder()
            .uri(uri)
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap()
    };

    // 默认源展示为 releases 地址（而不是 /releases/download 前缀）
    let body = body_json(app.clone().oneshot(get("/api/settings")).await.unwrap()).await;
    let download = &body["frpc"]["download"];
    assert_eq!(
        download["bases"],
        json!(["https://github.com/fatedier/frp/releases"])
    );
    assert_eq!(
        download["default_base"],
        "https://github.com/fatedier/frp/releases"
    );
    assert_eq!(download["customized"], false);

    // 旧的 /releases/download 写法与默认等价 → 不算 customized
    let payload = json!({"frpc": {"download": {"bases": ["https://github.com/fatedier/frp/releases/download"]}}});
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
    assert_eq!(body["frpc"]["download"]["customized"], false);

    // 镜像前缀 + releases 地址 → 自定义源；/frpc/versions 展示原样配置
    let mirrored = "https://gh-proxy.com/https://github.com/fatedier/frp/releases";
    let payload = json!({"frpc": {"download": {"bases": [mirrored]}}});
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
    assert_eq!(body["frpc"]["download"]["customized"], true);
    let body = body_json(
        app.clone()
            .oneshot(get("/api/frpc/versions"))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(body["download_bases"], json!([mirrored]));
    assert_eq!(body["download_base"], mirrored);

    // 版本列表 API 的生效顺序：从下载源推导；自建前缀回落 releases_apis；显式自定义优先
    let mut settings = Settings::load(&pool, &config).await.unwrap();
    settings.frpc_download_bases = vec!["https://github.com/fatedier/frp/releases".into()];
    settings.frpc_releases_apis = vec![frpc_versions::DEFAULT_FRP_RELEASES_API.to_string()];
    assert_eq!(
        api::frpc::effective_releases_apis(&config, &settings),
        vec!["https://api.github.com/repos/fatedier/frp/releases".to_string()]
    );

    settings.frpc_download_bases = vec!["http://127.0.0.1:8077".into()];
    assert_eq!(
        api::frpc::effective_releases_apis(&config, &settings),
        vec![frpc_versions::DEFAULT_FRP_RELEASES_API.to_string()]
    );

    settings.frpc_download_bases = vec!["https://github.com/fatedier/frp/releases".into()];
    settings.frpc_releases_apis = vec!["https://api.example.com/releases".into()];
    assert_eq!(
        api::frpc::effective_releases_apis(&config, &settings),
        vec!["https://api.example.com/releases".to_string()]
    );

    // 空数组 → 恢复默认（releases 地址）
    let payload = json!({"frpc": {"download": {"bases": []}}});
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
    assert_eq!(
        body["frpc"]["download"]["bases"],
        json!(["https://github.com/fatedier/frp/releases"])
    );
    assert_eq!(body["frpc"]["download"]["customized"], false);

    state.frpc.shutdown().await;
}

// ── 选中未安装版本 → 应用 / 重启时自动安装 ─────────────────────────────

async fn wait_status<F>(manager: &FrpcManager, mut check: F) -> FrpcStatus
where
    F: FnMut(&FrpcStatus) -> bool,
{
    for _ in 0..200 {
        let status = manager.status();
        if check(&status) {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("等待 frpc 状态超时：{:?}", manager.status());
}

#[tokio::test]
async fn apply_auto_installs_selected_missing_version() {
    let server = serve_runnable_release("0.61.2").await;
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let data = data_dir.to_str().unwrap().to_string();
    let map: HashMap<&str, &str> = [
        ("DATA_DIR", data.as_str()),
        ("ADMIN_PASSWORD", PASSWORD),
        ("SESSION_SECRET", SECRET),
    ]
    .into_iter()
    .collect();
    let config = Config::from_lookup(|key| map.get(key).map(|value| value.to_string())).unwrap();
    let pool = db::open(&config.data_dir).await.unwrap();
    let mut settings = Settings::load(&pool, &config).await.unwrap();
    settings.frps_server_addr = "frps.example.com".into();
    settings.frps_auth_token = "tok-auto-install".into();
    settings.frpc_version = "0.61.2".into();
    settings.frpc_download_bases = vec![server.base.clone()];
    settings.frpc_releases_apis = vec!["http://127.0.0.1:1/releases".into()];
    settings.save(&pool).await.unwrap();

    let manager =
        FrpcManager::start_with_observe(&config, pool.clone(), Duration::from_millis(300));
    // 启动后 actor 读取设置：选中 0.61.2 但尚未安装，状态如实提示且不会回退到 env
    let before = wait_status(&manager, |status| status.selected_version == "0.61.2").await;
    assert!(!before.installed);
    assert!(before.message.contains("尚未安装"), "{}", before.message);
    assert!(
        before.bin.ends_with("frpc/versions/0.61.2/frpc"),
        "{}",
        before.bin
    );

    let result = manager.apply().await.unwrap();
    assert!(result.ok, "{}", result.message);
    assert!(
        result.message.contains("已应用并重启 frpc"),
        "{}",
        result.message
    );
    let status = manager.status();
    assert!(status.installed, "{}", status.message);
    assert!(status.running);
    assert_eq!(status.selected_version, "0.61.2");
    assert_eq!(status.version.as_deref(), Some("0.61.2"));
    assert!(
        status.bin.ends_with("frpc/versions/0.61.2/frpc"),
        "{}",
        status.bin
    );
    let installed = data_dir.join("frpc/versions/0.61.2/frpc");
    assert!(installed.is_file());
    assert_eq!(
        std::fs::metadata(&installed).unwrap().permissions().mode() & 0o777,
        0o755
    );
    // 事件里有自动安装记录，且不含明文 token
    let messages: Vec<String> = sqlx::query_scalar("SELECT message FROM events ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("frpc 0.61.2 未安装，已自动下载并安装")),
        "{messages:?}"
    );
    assert!(messages.iter().all(|m| !m.contains("tok-auto-install")));
    manager.shutdown().await;
}

#[tokio::test]
async fn restart_auto_installs_selected_missing_version() {
    let server = serve_runnable_release("0.58.1").await;
    let dir = tempfile::tempdir().unwrap();
    let data_dir = dir.path().join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    // 预置一份 frpc.toml，restart 不需要 verify 也能直接启动
    std::fs::write(
        data_dir.join("frpc.toml"),
        "serverAddr = \"frps.example.com\"\nserverPort = 7000\n",
    )
    .unwrap();
    let data = data_dir.to_str().unwrap().to_string();
    let map: HashMap<&str, &str> = [
        ("DATA_DIR", data.as_str()),
        ("ADMIN_PASSWORD", PASSWORD),
        ("SESSION_SECRET", SECRET),
    ]
    .into_iter()
    .collect();
    let config = Config::from_lookup(|key| map.get(key).map(|value| value.to_string())).unwrap();
    let pool = db::open(&config.data_dir).await.unwrap();
    let mut settings = Settings::load(&pool, &config).await.unwrap();
    settings.frps_server_addr = "frps.example.com".into();
    settings.frpc_version = "0.58.1".into();
    settings.frpc_download_bases = vec![server.base.clone()];
    settings.frpc_releases_apis = vec!["http://127.0.0.1:1/releases".into()];
    settings.save(&pool).await.unwrap();
    let manager =
        FrpcManager::start_with_observe(&config, pool.clone(), Duration::from_millis(300));
    assert!(!manager.status().installed);

    manager.restart().await.unwrap();
    let status = manager.status();
    assert!(status.installed && status.running, "{}", status.message);
    assert_eq!(status.selected_version, "0.58.1");
    assert_eq!(status.version.as_deref(), Some("0.58.1"));
    assert!(data_dir.join("frpc/versions/0.58.1/frpc").is_file());
    let messages: Vec<String> = sqlx::query_scalar("SELECT message FROM events ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert!(
        messages
            .iter()
            .any(|m| m.contains("frpc 0.58.1 未安装，已自动下载并安装")),
        "{messages:?}"
    );
    manager.shutdown().await;
}

#[tokio::test]
async fn selecting_uninstalled_version_via_api_auto_installs_on_background_apply() {
    let server = serve_runnable_release("0.68.0").await;
    let dir = tempfile::tempdir().unwrap();
    let (app, state) = test_app(dir.path(), &server.base).await;
    let (cookie, csrf) = login(&app).await;

    // 未安装时直接选 0.68.0：允许保存，后台 apply 会自动下载安装
    let response = app
        .clone()
        .oneshot(request_json(
            "PUT",
            "/api/settings",
            &cookie,
            Some(&csrf),
            &json!({"frpc": {"version": "0.68.0"}}),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_json(response).await["frpc"]["version"], "0.68.0");

    let status = wait_status(&state.frpc, |status| {
        status.installed
            && status.selected_version == "0.68.0"
            && status
                .last_apply
                .as_ref()
                .is_some_and(|apply| apply.message.contains("尚未配置 frps 服务器地址"))
    })
    .await;
    assert_eq!(status.version.as_deref(), Some("0.68.0"));
    assert!(
        status.bin.ends_with("frpc/versions/0.68.0/frpc"),
        "{}",
        status.bin
    );
    assert!(dir.path().join("frpc/versions/0.68.0/frpc").is_file());
    // 测试里没配置 frps 地址，所以自动安装完成后 apply 仍停在「尚未配置」
    let apply = status.last_apply.expect("应有最近应用记录");
    assert!(!apply.ok);
    assert!(
        apply.message.contains("尚未配置 frps 服务器地址"),
        "{}",
        apply.message
    );

    // 版本列表显示已安装并处于选中状态
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/frpc/versions")
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = body_json(response).await;
    let entry = body["versions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["version"] == "0.68.0")
        .expect("应列出自动安装的 0.68.0");
    assert_eq!(entry["installed"], true);
    assert_eq!(entry["active"], true);

    state.frpc.shutdown().await;
}
