//! nginx 托管版本管理的 API 行为测试：版本列表、下载源校验、切换与回滚、内建 stream 判断。
//! 用假 nginx 脚本替身，不依赖真实 nginx 或外网。

#![cfg(unix)]

use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use frpcert::api::{self, AppState};
use frpcert::config::Config;
use frpcert::db::{self, Db};
use frpcert::domains::{self, ValidatedDomain};
use frpcert::nginx::NGINX_CONFIG_FILE;
use frpcert::settings;
use serde_json::{Value, json};
use tower::ServiceExt;

const SECRET: &str = "0123456789abcdef0123456789abcdef";
const PASSWORD: &str = "test-password-123";

/// 写入假 nginx 脚本：`-v` 报给定版本；`-V` 输出给定的 configure 参数（决定是否内建 stream）；
/// `-t` 校验（`fail_test` 为 true 时直接失败）；`-c` 常驻；其余退出 2。
fn fake_nginx_script(
    dir: &Path,
    name: &str,
    version: &str,
    configure: &str,
    fail_test: bool,
) -> PathBuf {
    let path = dir.join(name);
    let fail_block = if fail_test {
        "  echo \"nginx: [emerg] configuration test failed\" >&2; exit 1;"
    } else {
        "  echo \"nginx: configuration file $3 test is successful\" >&2; exit 0;"
    };
    let script = format!(
        r#"#!/bin/sh
if [ "$1" = "-v" ]; then echo "nginx version: nginx/{version}" >&2; exit 0; fi
if [ "$1" = "-V" ]; then echo "nginx version: nginx/{version}" >&2; echo "configure arguments: {configure}" >&2; exit 0; fi
if [ "$1" = "-t" ]; then
{fail_block}
fi
if [ "$1" = "-c" ]; then
  trap 'exit 0' TERM INT
  trap 'echo hup >> "$2.reloads"' HUP
  while true; do sleep 0.1; done
fi
exit 2
"#
    );
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn install_managed(data_dir: &Path, version: &str, configure: &str, fail_test: bool) -> PathBuf {
    let dir = data_dir.join("nginx").join("versions").join(version);
    std::fs::create_dir_all(&dir).unwrap();
    fake_nginx_script(&dir, "nginx", version, configure, fail_test)
}

fn config_for(data_dir: &Path) -> Config {
    let data = data_dir.to_str().unwrap().to_string();
    let map: HashMap<&str, &str> = [
        ("DATA_DIR", data.as_str()),
        ("BASE_PATH", "/"),
        ("ADMIN_USER", "admin"),
        ("ADMIN_PASSWORD", PASSWORD),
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
    app: Router,
    data_dir: PathBuf,
    pool: Db,
    cookie: String,
    csrf: String,
}

impl Fixture {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let bin = fake_nginx_script(
            &data_dir,
            "fake-nginx.sh",
            "1.28.3",
            "--with-http_ssl_module --with-stream=dynamic",
            false,
        );
        // 旧式动态模块目录（供系统 nginx 走 load_module）
        let modules = data_dir.join("nginx").join("modules");
        std::fs::create_dir_all(&modules).unwrap();
        std::fs::write(modules.join("ngx_stream_module.so"), "fake module").unwrap();
        let config = config_for(&data_dir);
        let pool = db::open(&config.data_dir).await.unwrap();
        let state = AppState::with_provider_and_nginx_bin(config, pool.clone(), None, bin).unwrap();
        let app = api::router(state);
        let response = app
            .clone()
            .oneshot(request_json(
                "POST",
                "/api/auth/login",
                None,
                None,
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
        Self {
            _dir: dir,
            app,
            data_dir,
            pool,
            cookie,
            csrf,
        }
    }

    async fn send(
        &self,
        method: &str,
        uri: &str,
        token: bool,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let request = request_json(
            method,
            uri,
            Some(&self.cookie),
            token.then_some(self.csrf.as_str()),
            body.as_ref().unwrap_or(&json!({})),
        );
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = body_json(response).await;
        (status, body)
    }

    async fn get(&self, uri: &str) -> (StatusCode, Value) {
        let response = self
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .header(header::COOKIE, &self.cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = body_json(response).await;
        (status, body)
    }

    async fn add_domain(&self, domain: &str) {
        let validated = ValidatedDomain::new(domain, "", "127.0.0.1:80", "", true).unwrap();
        domains::insert(&self.pool, &validated).await.unwrap();
        write_cert(&self.data_dir, domain);
    }

    async fn add_stream(&self) {
        let (status, body) = self
            .send(
                "POST",
                "/api/nginx/streams",
                true,
                Some(json!({
                    "name": "rdp",
                    "listen_addr": "0.0.0.0",
                    "listen_port": 18443,
                    "upstream": "192.168.1.5:3389",
                    "enabled": true,
                })),
            )
            .await;
        // 未开启 nginx 时也能保存（只是不会启动进程）；开启后再 apply 校验配置
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    fn config_text(&self) -> String {
        std::fs::read_to_string(self.data_dir.join("nginx").join(NGINX_CONFIG_FILE)).unwrap()
    }

    async fn enable_nginx(&self) {
        let (status, body) = self
            .send(
                "PUT",
                "/api/nginx/enabled",
                true,
                Some(json!({ "enabled": true })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["running"], true, "{body}");
    }
}

fn request_json(
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    csrf: Option<&str>,
    body: &Value,
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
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

#[tokio::test]
async fn versions_view_lists_managed_versions_and_validates_download_bases() {
    let fx = Fixture::new().await;
    install_managed(&fx.data_dir, "1.30.9", "--with-stream", false);

    let (status, view) = fx.get("/api/nginx/versions").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(view["active"], "");
    assert!(view["download_supported"].as_bool().is_some());
    let versions = view["versions"].as_array().unwrap();
    let entry = versions
        .iter()
        .find(|entry| entry["version"] == "1.30.9")
        .expect("应列出已安装的托管版本 1.30.9");
    assert_eq!(entry["installed"], true);
    assert_eq!(entry["active"], false);
    let bases = view["download_bases"].as_array().unwrap();
    assert_eq!(bases.len(), 1);
    assert_eq!(
        bases[0],
        frpcert::nginx_versions::DEFAULT_NGINX_DOWNLOAD_BASE
    );

    // 非法下载源：ftp 协议 / 带查询参数 / 空地址都拒绝
    for bad in [
        json!(["ftp://example.com/nginx"]),
        json!(["https://example.com/nginx?x=1"]),
        json!([""]),
        json!(["https://user:pass@example.com/nginx"]),
    ] {
        let (status, _) = fx
            .send(
                "PUT",
                "/api/nginx/download-bases",
                true,
                Some(json!({ "bases": bad })),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "应拒绝 {bad}");
    }

    // 保存多条下载源：去重并去掉末尾斜杠
    let (status, view) = fx
        .send(
            "PUT",
            "/api/nginx/download-bases",
            true,
            Some(json!({
                "bases": [
                    "https://nginx.org/packages/mainline/ubuntu/pool/nginx/n/nginx/",
                    "https://nginx.org/packages/ubuntu/pool/nginx/n/nginx",
                    "https://nginx.org/packages/ubuntu/pool/nginx/n/nginx/",
                ]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    let bases = view["download_bases"].as_array().unwrap();
    assert_eq!(bases.len(), 2);
    assert_eq!(
        bases[0],
        "https://nginx.org/packages/mainline/ubuntu/pool/nginx/n/nginx"
    );
    assert_eq!(
        bases[1],
        frpcert::nginx_versions::DEFAULT_NGINX_DOWNLOAD_BASE
    );
    let stored = settings::get_value(&fx.pool, settings::KEY_NGINX_DOWNLOAD_BASES)
        .await
        .unwrap()
        .unwrap();
    assert!(stored.contains("mainline"));

    // 保存为空数组表示恢复默认源
    let (status, view) = fx
        .send(
            "PUT",
            "/api/nginx/download-bases",
            true,
            Some(json!({ "bases": [] })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(
        view["download_bases"],
        json!([frpcert::nginx_versions::DEFAULT_NGINX_DOWNLOAD_BASE])
    );

    // 写操作必须带 CSRF
    let (status, _) = fx
        .send(
            "PUT",
            "/api/nginx/download-bases",
            false,
            Some(json!({ "bases": [] })),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn switching_versions_restarts_with_builtin_stream_and_rolls_back_on_failure() {
    let fx = Fixture::new().await;
    fx.add_domain("www.example.com").await;
    fx.add_stream().await;
    fx.enable_nginx().await;
    // 系统 nginx 走动态模块：配置里应有 load_module
    assert!(
        fx.config_text().contains("load_module"),
        "系统 nginx 应使用动态 stream 模块：\n{}",
        fx.config_text()
    );

    // 安装托管版本 1.30.9（`-V` 含独立 `--with-stream`，内建 stream 模块）
    install_managed(
        &fx.data_dir,
        "1.30.9",
        "--with-http_ssl_module --with-stream",
        false,
    );

    // 切换前未安装的版本提示先下载
    let (status, body) = fx
        .send(
            "PUT",
            "/api/nginx/version",
            true,
            Some(json!({ "version": "9.9.9" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("尚未安装"),
        "{body}"
    );
    let (status, _) = fx
        .send(
            "PUT",
            "/api/nginx/version",
            true,
            Some(json!({ "version": "../etc" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // 切换到托管版本 1.30.9
    let (status, view) = fx
        .send(
            "PUT",
            "/api/nginx/version",
            true,
            Some(json!({ "version": "1.30.9" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["active"], "1.30.9");
    let entry = view["versions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["version"] == "1.30.9")
        .unwrap();
    assert_eq!(entry["active"], true);

    let (status, st) = fx.get("/api/nginx/status").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(st["running"], true, "{st}");
    assert_eq!(st["version"], "1.30.9", "{st}");
    assert!(
        st["bin"]
            .as_str()
            .unwrap()
            .ends_with("nginx/versions/1.30.9/nginx"),
        "应运行托管目录里的二进制：{st}"
    );
    let conf = fx.config_text();
    assert!(
        !conf.contains("load_module"),
        "内建 stream 的 nginx 不应输出 load_module：\n{conf}"
    );
    assert!(
        conf.contains("listen 0.0.0.0:18443;"),
        "TCP 代理应仍在配置里：\n{conf}"
    );
    assert_eq!(
        settings::get_value(&fx.pool, settings::KEY_NGINX_VERSION)
            .await
            .unwrap()
            .as_deref(),
        Some("1.30.9")
    );

    // 正在使用的版本不可删除
    let (status, body) = fx
        .send("DELETE", "/api/nginx/versions/1.30.9", true, None)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("正在使用中"),
        "{body}"
    );

    // 安装一个无法通过 `-t` 的 1.30.8（模拟不可用版本）：切换失败并回滚
    install_managed(&fx.data_dir, "1.30.8", "--with-stream", true);
    let (status, body) = fx
        .send(
            "PUT",
            "/api/nginx/version",
            true,
            Some(json!({ "version": "1.30.8" })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .contains("回滚"),
        "{body}"
    );
    assert_eq!(
        settings::get_value(&fx.pool, settings::KEY_NGINX_VERSION)
            .await
            .unwrap()
            .as_deref(),
        Some("1.30.9"),
        "失败后设置应回滚到 1.30.9"
    );
    let (_, st) = fx.get("/api/nginx/status").await;
    assert_eq!(st["running"], true, "{st}");
    assert_eq!(st["version"], "1.30.9", "应恢复运行原版本：{st}");

    // 切回系统 nginx（空版本）
    let (status, view) = fx
        .send(
            "PUT",
            "/api/nginx/version",
            true,
            Some(json!({ "version": "" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["active"], "");
    let (_, st) = fx.get("/api/nginx/status").await;
    assert_eq!(st["running"], true, "{st}");
    assert_eq!(st["version"], "1.28.3", "应回到系统 nginx：{st}");
    let conf = fx.config_text();
    assert!(
        conf.contains("load_module"),
        "系统 nginx 应重新输出 load_module：\n{conf}"
    );

    // 切回后 1.30.9 可以删除，未在使用的 1.30.8 也可以删除
    let (status, view) = fx
        .send("DELETE", "/api/nginx/versions/1.30.9", true, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert!(
        !view["versions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["version"] == "1.30.9")
    );
    let (status, view) = fx
        .send("DELETE", "/api/nginx/versions/1.30.8", true, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert!(view["versions"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn version_switching_without_enabled_nginx_does_not_start_process() {
    let fx = Fixture::new().await;
    install_managed(&fx.data_dir, "1.30.9", "--with-stream", false);
    let (status, view) = fx
        .send(
            "PUT",
            "/api/nginx/version",
            true,
            Some(json!({ "version": "1.30.9" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["active"], "1.30.9");
    let (_, st) = fx.get("/api/nginx/status").await;
    assert_eq!(st["running"], false, "{st}");
    assert_eq!(st["enabled"], false, "{st}");
    assert_eq!(st["version"], "1.30.9", "{st}");
    assert!(
        st["bin"]
            .as_str()
            .unwrap()
            .ends_with("nginx/versions/1.30.9/nginx"),
        "{st}"
    );

    // 重复保存相同版本不应报错
    let (status, view) = fx
        .send(
            "PUT",
            "/api/nginx/version",
            true,
            Some(json!({ "version": "1.30.9" })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["active"], "1.30.9");
}

#[tokio::test]
async fn download_endpoint_rejects_invalid_versions_without_network() {
    let fx = Fixture::new().await;
    for bad in ["", "latest", "../1.30.9", "1.30"] {
        let (status, _) = fx
            .send(
                "POST",
                "/api/nginx/versions/download",
                true,
                Some(json!({ "version": bad })),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "应拒绝 {bad:?}");
    }
}
