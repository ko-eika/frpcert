//! 内置 Nginx 的行为测试：用假 nginx 脚本替身（校验 / 常驻 / 启动崩溃），不依赖真实 nginx。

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
use frpcert::nginx::{self as core, NGINX_CONFIG_FILE};
use frpcert::settings;
use serde_json::{Value, json};
use tower::ServiceExt;

const SECRET: &str = "0123456789abcdef0123456789abcdef";
const PASSWORD: &str = "test-password-123";

/// 写入假 nginx 脚本：`-v` 报版本；`-t` 校验（配置含 trigger-nginx-test-fail 时失败）；
/// `-c` 常驻（配置含 trigger-nginx-crash 时立即退出）。
fn fake_nginx(dir: &Path) -> PathBuf {
    let path = dir.join("fake-nginx.sh");
    let script = r#"#!/bin/sh
if [ "$1" = "-v" ]; then echo "nginx version: nginx/1.28.3" >&2; exit 0; fi
if [ "$1" = "-t" ]; then
  cfg="$3"
  if grep -q "trigger-nginx-test-fail" "$cfg"; then echo "nginx: [emerg] configuration test failed" >&2; exit 1; fi
  echo "nginx: configuration file $cfg test is successful" >&2
  exit 0
fi
if [ "$1" = "-c" ]; then
  cfg="$2"
  if grep -q "trigger-nginx-crash" "$cfg"; then echo "nginx: [emerg] crash on start" >&2; exit 1; fi
  trap 'exit 0' TERM INT
  trap 'echo hup >> "$cfg.reloads"; if grep -q "trigger-nginx-crash" "$cfg"; then echo "nginx: [emerg] crash on reload" >&2; exit 1; fi; if grep -q "trigger-nginx-reload-fail" "$cfg"; then echo "nginx: [emerg] reload failed" >&2; exit 1; fi' HUP
  while true; do sleep 0.1; done
fi
exit 2
"#;
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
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
    config: Config,
    data_dir: PathBuf,
    pool: Db,
    cookie: String,
    csrf: String,
}

impl Fixture {
    async fn new() -> Self {
        Self::build(None, false).await
    }

    /// `nginx_bin` 为空时使用假 nginx 脚本；`module` 为 true 时在数据目录放一个假 stream 模块。
    async fn build(bin_override: Option<PathBuf>, module: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path().join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let bin = bin_override.unwrap_or_else(|| fake_nginx(&data_dir));
        if module {
            let modules = data_dir.join("nginx").join("modules");
            std::fs::create_dir_all(&modules).unwrap();
            std::fs::write(modules.join("ngx_stream_module.so"), "fake module").unwrap();
        }
        let config = config_for(&data_dir);
        let pool = db::open(&config.data_dir).await.unwrap();
        settings::set_value(
            &pool,
            settings::KEY_FRPC_DOWNLOAD_BASES,
            r#"["http://127.0.0.1:1"]"#,
        )
        .await
        .unwrap();
        let state =
            AppState::with_provider_and_nginx_bin(config.clone(), pool.clone(), None, bin).unwrap();
        let app = api::router(state.clone());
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
            config,
            data_dir,
            pool,
            cookie,
            csrf,
        }
    }

    fn config_path(&self) -> PathBuf {
        self.data_dir.join("nginx").join(NGINX_CONFIG_FILE)
    }

    fn config_text(&self) -> String {
        std::fs::read_to_string(self.config_path()).unwrap()
    }

    async fn add_domain(&self, domain: &str) {
        let validated = ValidatedDomain::new(domain, "", "127.0.0.1:80", "", true).unwrap();
        domains::insert(&self.pool, &validated).await.unwrap();
        write_cert(&self.data_dir, domain);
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
        assert_eq!(body["running"], true);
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
async fn enable_site_routes_domain_through_nginx_and_toggle_back() {
    let fx = Fixture::new().await;
    fx.add_domain("app.example.com").await;
    {
        let (status, body) = fx.get("/api/nginx/status").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["installed"], true);
        assert_eq!(body["running"], false);
        assert_eq!(body["version"], "1.28.3");
        assert_eq!(body["enabled"], false);
        assert_eq!(body["http_listen"], "127.0.0.1:18080");
    }

    fx.enable_nginx().await;
    let config_path = fx.config_path();
    let text = fx.config_text();
    assert!(
        text.contains("listen 127.0.0.1:18080 default_server;"),
        "{text}"
    );
    assert!(text.contains("return 404;"), "{text}");
    let mode = std::fs::metadata(&config_path)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "nginx.conf 应为 0600");

    let (status, body) = fx
        .send(
            "POST",
            "/api/nginx/sites",
            true,
            Some(json!({
                "domain": "app.example.com",
                "routes": [
                    { "path": "/", "upstream": "http://127.0.0.1:80" },
                    {
                        "path": "/music/",
                        "upstream": "http://192.168.1.20:4533/",
                        "strip_prefix": true,
                        "websocket": false,
                        "host_header": "music.local"
                    },
                    { "path": "/ws", "upstream": "http://127.0.0.1:9000" }
                ]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["domain"], "app.example.com");
    assert_eq!(body["enabled"], true);
    assert_eq!(
        body["routes"][1]["path"], "/music",
        "路径末尾斜杠应规范化去掉"
    );
    let site_id = body["id"].as_i64().unwrap();

    let text = fx.config_text();
    assert!(text.contains("server_name app.example.com;"), "{text}");
    assert!(text.contains("proxy_pass http://127.0.0.1:80;"), "{text}");
    assert!(text.contains("location = /music {"), "{text}");
    assert!(text.contains("location /music/ {"), "{text}");
    assert!(
        text.contains("proxy_pass http://192.168.1.20:4533/;"),
        "{text}"
    );
    assert!(
        text.contains("proxy_set_header Host music.local;"),
        "{text}"
    );
    assert!(text.contains("proxy_set_header Connection \"\";"), "{text}");
    assert!(text.contains("location /ws/ {"), "{text}");
    assert!(
        text.contains("proxy_set_header Upgrade $http_upgrade;"),
        "{text}"
    );

    let (status, view) = fx.get("/api/nginx/config").await;
    assert_eq!(status, StatusCode::OK, "{view}");
    assert_eq!(view["applied"], true, "{view}");
    assert_eq!(view["exists"], true);
    assert!(view["warnings"].as_array().unwrap().is_empty(), "{view}");

    // frpc 预览：启用的站点域名改走 nginx，并固定 Host 为该域名
    let frpc = frpcert::frpc::config_view(&fx.config, &fx.pool)
        .await
        .unwrap();
    assert!(
        frpc.content.contains("localAddr = \"127.0.0.1:18080\""),
        "{}",
        frpc.content
    );
    assert!(
        frpc.content
            .contains("hostHeaderRewrite = \"app.example.com\""),
        "{}",
        frpc.content
    );
    // 受管代理视图标记 via_nginx
    let sites = core::list_sites(&fx.pool).await.unwrap();
    let settings_now = settings::Settings::load(&fx.pool, &fx.config)
        .await
        .unwrap();
    let rows = domains::list(&fx.pool).await.unwrap();
    let views = frpcert::frpc::managed_proxy_views_with_nginx(
        &rows,
        &core::frpc_route_ports(&settings_now, &sites),
        &fx.data_dir,
    );
    assert!(views[0].via_nginx, "启用站点时受管代理应经 nginx 转发");

    // 停用站点：nginx 不再渲染该站点，frpc 回到直连
    let (status, body) = fx
        .send(
            "PUT",
            &format!("/api/nginx/sites/{site_id}/enabled"),
            true,
            Some(json!({ "enabled": false })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], false);
    let text = fx.config_text();
    assert!(!text.contains("server_name app.example.com;"), "{text}");
    let frpc = frpcert::frpc::config_view(&fx.config, &fx.pool)
        .await
        .unwrap();
    assert!(
        frpc.content.contains("localAddr = \"127.0.0.1:80\""),
        "{}",
        frpc.content
    );
    assert!(
        !frpc.content.contains("127.0.0.1:18080"),
        "{}",
        frpc.content
    );

    // 停用后不再经 nginx
    let views = frpcert::frpc::managed_proxy_views_with_nginx(
        &rows,
        &core::frpc_route_ports(&settings_now, &core::list_sites(&fx.pool).await.unwrap()),
        &fx.data_dir,
    );
    assert!(!views[0].via_nginx);
}

#[tokio::test]
async fn validation_failure_keeps_database_and_disk_unchanged() {
    let fx = Fixture::new().await;
    fx.add_domain("app.example.com").await;
    fx.add_domain("app2.example.com").await;
    fx.enable_nginx().await;
    let (status, site) = fx
        .send(
            "POST",
            "/api/nginx/sites",
            true,
            Some(json!({
                "domain": "app.example.com",
                "routes": [{ "path": "/", "upstream": "http://127.0.0.1:80" }]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{site}");
    let site_id = site["id"].as_i64().unwrap();
    let good_config = fx.config_text();

    // 新建时 nginx -t 失败 → 400，站点不落库，磁盘配置不变
    let (status, body) = fx
        .send(
            "POST",
            "/api/nginx/sites",
            true,
            Some(json!({
                "domain": "app2.example.com",
                "routes": [{ "path": "/", "upstream": "http://trigger-nginx-test-fail.invalid:80" }]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let message = body["error"]["message"].as_str().unwrap();
    assert!(message.contains("站点未保存"), "{message}");
    assert!(message.contains("nginx -t 校验失败"), "{message}");
    assert_eq!(core::list_sites(&fx.pool).await.unwrap().len(), 1);
    assert_eq!(fx.config_text(), good_config);

    // 修改时 nginx -t 失败 → 400，数据库回滚为旧路由，配置与进程保持原状
    let (status, body) = fx
        .send(
            "PUT",
            &format!("/api/nginx/sites/{site_id}"),
            true,
            Some(json!({
                "domain": "app.example.com",
                "routes": [{ "path": "/", "upstream": "http://trigger-nginx-test-fail.invalid:80" }]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let message = body["error"]["message"].as_str().unwrap();
    assert!(message.contains("修改未保存"), "{message}");
    let sites = core::list_sites(&fx.pool).await.unwrap();
    assert_eq!(sites[0].routes[0].upstream, "http://127.0.0.1:80");
    assert_eq!(fx.config_text(), good_config);
    let (_, status_body) = fx.get("/api/nginx/status").await;
    assert_eq!(status_body["running"], true, "{status_body}");
}

#[tokio::test]
async fn startup_crash_rolls_back_config_and_restarts_old_one() {
    let fx = Fixture::new().await;
    fx.add_domain("app.example.com").await;
    fx.enable_nginx().await;
    let (status, site) = fx
        .send(
            "POST",
            "/api/nginx/sites",
            true,
            Some(json!({
                "domain": "app.example.com",
                "routes": [{ "path": "/", "upstream": "http://127.0.0.1:80" }]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{site}");
    let site_id = site["id"].as_i64().unwrap();
    let good_config = fx.config_text();

    let (status, body) = fx
        .send(
            "PUT",
            &format!("/api/nginx/sites/{site_id}"),
            true,
            Some(json!({
                "domain": "app.example.com",
                "routes": [{ "path": "/", "upstream": "http://trigger-nginx-crash.invalid:80" }]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let message = body["error"]["message"].as_str().unwrap();
    assert!(message.contains("修改未保存"), "{message}");
    assert!(message.contains("回滚"), "{message}");
    let sites = core::list_sites(&fx.pool).await.unwrap();
    assert_eq!(sites[0].routes[0].upstream, "http://127.0.0.1:80");
    assert_eq!(fx.config_text(), good_config, "应恢复上一份 nginx.conf");
    let (_, status_body) = fx.get("/api/nginx/status").await;
    assert_eq!(status_body["running"], true, "{status_body}");
    assert!(status_body["pid"].as_u64().is_some(), "{status_body}");
    let (_, view) = fx.get("/api/nginx/config").await;
    assert_eq!(view["applied"], true, "{view}");
}

#[tokio::test]
async fn config_change_uses_graceful_reload_and_keeps_master_pid() {
    let fx = Fixture::new().await;
    fx.add_domain("app.example.com").await;
    fx.enable_nginx().await;
    let (_, before) = fx.get("/api/nginx/status").await;
    let pid_before = before["pid"].as_u64().expect("nginx 应在运行");

    // 修改配置（已在运行 → 发 SIGHUP 平滑重载，不应停掉 master 重启）
    let (status, site) = fx
        .send(
            "POST",
            "/api/nginx/sites",
            true,
            Some(json!({
                "domain": "app.example.com",
                "routes": [{ "path": "/", "upstream": "http://127.0.0.1:80" }]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{site}");

    let (_, after) = fx.get("/api/nginx/status").await;
    assert_eq!(after["running"], true, "{after}");
    assert_eq!(
        after["pid"].as_u64(),
        Some(pid_before),
        "保存配置应平滑重载，master PID 不应变化：{after}"
    );
    let message = after["last_apply"]["message"].as_str().unwrap();
    assert!(message.contains("平滑重载"), "{message}");
    let reloads = std::fs::read_to_string(format!("{}.reloads", fx.config_path().display()))
        .expect("假 nginx 应收到 SIGHUP");
    assert!(reloads.contains("hup"), "{reloads}");
    let (_, view) = fx.get("/api/nginx/config").await;
    assert_eq!(view["applied"], true, "{view}");
    assert!(
        view["content"]
            .as_str()
            .unwrap()
            .contains("server_name app.example.com;")
    );
}

#[tokio::test]
async fn reload_failure_rolls_back_to_previous_config() {
    let fx = Fixture::new().await;
    fx.add_domain("app.example.com").await;
    fx.enable_nginx().await;
    let (status, site) = fx
        .send(
            "POST",
            "/api/nginx/sites",
            true,
            Some(json!({
                "domain": "app.example.com",
                "routes": [{ "path": "/", "upstream": "http://127.0.0.1:80" }]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{site}");
    let site_id = site["id"].as_i64().unwrap();
    let good_config = fx.config_text();

    // 假 nginx 在收到 SIGHUP 且新配置含 reload-fail 标记时退出 → 视为重载失败
    let (status, body) = fx
        .send(
            "PUT",
            &format!("/api/nginx/sites/{site_id}"),
            true,
            Some(json!({
                "domain": "app.example.com",
                "routes": [{ "path": "/", "upstream": "http://trigger-nginx-reload-fail.invalid:80" }]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let message = body["error"]["message"].as_str().unwrap();
    assert!(message.contains("修改未保存"), "{message}");
    assert!(message.contains("回滚"), "{message}");
    let sites = core::list_sites(&fx.pool).await.unwrap();
    assert_eq!(sites[0].routes[0].upstream, "http://127.0.0.1:80");
    assert_eq!(fx.config_text(), good_config, "应恢复上一份 nginx.conf");
    let (_, status_body) = fx.get("/api/nginx/status").await;
    assert_eq!(status_body["running"], true, "{status_body}");
    let (_, view) = fx.get("/api/nginx/config").await;
    assert_eq!(view["applied"], true, "{view}");
}

#[tokio::test]
async fn stream_proxy_requires_module_and_checks_conflicts() {
    let fx = Fixture::new().await;
    fx.enable_nginx().await;
    let stream_body = json!({
        "name": "rdp",
        "listen_addr": "0.0.0.0",
        "listen_port": 8443,
        "upstream": "192.168.1.5:3389"
    });
    // 没有 stream 模块时保存失败并回滚
    let (status, body) = fx
        .send(
            "POST",
            "/api/nginx/streams",
            true,
            Some(stream_body.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let message = body["error"]["message"].as_str().unwrap();
    assert!(message.contains("stream"), "{message}");
    assert!(core::list_streams(&fx.pool).await.unwrap().is_empty());

    // 放入数据目录内的假模块后重试
    let modules = fx.data_dir.join("nginx").join("modules");
    std::fs::create_dir_all(&modules).unwrap();
    let module_path = modules.join("ngx_stream_module.so");
    std::fs::write(&module_path, "fake module").unwrap();

    let (status, stream) = fx
        .send("POST", "/api/nginx/streams", true, Some(stream_body))
        .await;
    assert_eq!(status, StatusCode::OK, "{stream}");
    assert_eq!(stream["name"], "rdp");
    assert_eq!(stream["listen_addr"], "0.0.0.0");
    assert_eq!(stream["listen_port"], 8443);
    let stream_id = stream["id"].as_i64().unwrap();

    let text = fx.config_text();
    assert!(text.contains("load_module \""), "{text}");
    assert!(text.contains(module_path.to_str().unwrap()), "{text}");
    assert!(text.contains("listen 0.0.0.0:8443;"), "{text}");
    assert!(text.contains("proxy_pass 192.168.1.5:3389;"), "{text}");

    // 与 0.0.0.0:8443 冲突（127.0.0.1 同端口也冲突）
    let (status, body) = fx
        .send(
            "POST",
            "/api/nginx/streams",
            true,
            Some(json!({
                "name": "dup",
                "listen_addr": "127.0.0.1",
                "listen_port": 8443,
                "upstream": "127.0.0.1:5900"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"].as_str().unwrap().contains("占用"),
        "{body}"
    );

    // 占用 nginx HTTP 端口
    let (status, body) = fx
        .send(
            "POST",
            "/api/nginx/streams",
            true,
            Some(json!({
                "name": "http-clash",
                "listen_addr": "127.0.0.1",
                "listen_port": 18080,
                "upstream": "127.0.0.1:9000"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"].as_str().unwrap().contains("HTTP"),
        "{body}"
    );

    // 占用面板监听端口
    let panel_port = fx
        .config
        .listen_addr
        .rsplit_once(':')
        .unwrap()
        .1
        .parse::<u16>()
        .unwrap();
    let (status, body) = fx
        .send(
            "POST",
            "/api/nginx/streams",
            true,
            Some(json!({
                "name": "panel-clash",
                "listen_addr": "127.0.0.1",
                "listen_port": panel_port,
                "upstream": "127.0.0.1:9000"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("面板监听端口"),
        "{body}"
    );

    // 修改上游并重新应用
    let (status, body) = fx
        .send(
            "PUT",
            &format!("/api/nginx/streams/{stream_id}"),
            true,
            Some(json!({
                "name": "rdp",
                "listen_addr": "0.0.0.0",
                "listen_port": 8443,
                "upstream": "192.168.1.5:3390"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(fx.config_text().contains("proxy_pass 192.168.1.5:3390;"));

    // 停用后 stream 块与 load_module 都不再生成
    let (status, body) = fx
        .send(
            "PUT",
            &format!("/api/nginx/streams/{stream_id}/enabled"),
            true,
            Some(json!({ "enabled": false })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let text = fx.config_text();
    assert!(!text.contains("stream {"), "{text}");
    assert!(!text.contains("load_module"), "{text}");

    // 重新启用再删除
    let (status, _) = fx
        .send(
            "PUT",
            &format!("/api/nginx/streams/{stream_id}/enabled"),
            true,
            Some(json!({ "enabled": true })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = fx
        .send(
            "DELETE",
            &format!("/api/nginx/streams/{stream_id}"),
            true,
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(core::list_streams(&fx.pool).await.unwrap().is_empty());
    assert!(!fx.config_text().contains("stream {"));
}

#[tokio::test]
async fn site_domain_must_be_managed_and_unique() {
    let fx = Fixture::new().await;
    fx.enable_nginx().await;
    let (status, body) = fx
        .send(
            "POST",
            "/api/nginx/sites",
            true,
            Some(json!({
                "domain": "not-managed.example.com",
                "routes": [{ "path": "/", "upstream": "http://127.0.0.1:80" }]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("域名管理"),
        "{body}"
    );

    fx.add_domain("app.example.com").await;
    fx.add_domain("app2.example.com").await;
    let payload = json!({
        "domain": "app.example.com",
        "routes": [{ "path": "/", "upstream": "http://127.0.0.1:80" }]
    });
    let (status, _) = fx
        .send("POST", "/api/nginx/sites", true, Some(payload.clone()))
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = fx
        .send("POST", "/api/nginx/sites", true, Some(payload))
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");

    let (status, second) = fx
        .send(
            "POST",
            "/api/nginx/sites",
            true,
            Some(json!({
                "domain": "app2.example.com",
                "routes": [{ "path": "/", "upstream": "http://127.0.0.1:81" }]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    let second_id = second["id"].as_i64().unwrap();
    let (status, body) = fx
        .send(
            "PUT",
            &format!("/api/nginx/sites/{second_id}"),
            true,
            Some(json!({
                "domain": "app.example.com",
                "routes": [{ "path": "/", "upstream": "http://127.0.0.1:81" }]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    // 非法路由 / 路径 / 上游
    let (status, _) = fx
        .send(
            "PUT",
            &format!("/api/nginx/sites/{second_id}"),
            true,
            Some(json!({
                "domain": "app2.example.com",
                "routes": [{ "path": "/a b", "upstream": "http://127.0.0.1:81" }]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = fx
        .send(
            "PUT",
            &format!("/api/nginx/sites/{second_id}"),
            true,
            Some(json!({
                "domain": "app2.example.com",
                "routes": [{ "path": "/", "upstream": "http://127.0.0.1:81/path" }]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn http_port_changes_validate_and_roll_back() {
    let fx = Fixture::new().await;
    fx.add_domain("app.example.com").await;
    fx.enable_nginx().await;
    let (status, body) = fx
        .send(
            "PUT",
            "/api/nginx/http-port",
            true,
            Some(json!({ "http_port": 8088 })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["http_port"], 8088);
    assert_eq!(body["http_listen"], "127.0.0.1:8088");
    assert!(
        fx.config_text()
            .contains("listen 127.0.0.1:8088 default_server;")
    );

    let panel_port = fx
        .config
        .listen_addr
        .rsplit_once(':')
        .unwrap()
        .1
        .parse::<u16>()
        .unwrap();
    let (status, body) = fx
        .send(
            "PUT",
            "/api/nginx/http-port",
            true,
            Some(json!({ "http_port": panel_port })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("面板监听端口"),
        "{body}"
    );
    let (status, _) = fx
        .send(
            "PUT",
            "/api/nginx/http-port",
            true,
            Some(json!({ "http_port": 80 })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let settings = settings::Settings::load(&fx.pool, &fx.config)
        .await
        .unwrap();
    assert_eq!(settings.nginx_http_port, 8088, "失败的端口修改不应落库");
    assert!(
        fx.config_text()
            .contains("listen 127.0.0.1:8088 default_server;")
    );

    // 启用某个 TCP 代理占用 8444 后，HTTP 端口不能改成 8444
    let modules = fx.data_dir.join("nginx").join("modules");
    std::fs::create_dir_all(&modules).unwrap();
    std::fs::write(modules.join("ngx_stream_module.so"), "fake module").unwrap();
    let (status, body) = fx
        .send(
            "POST",
            "/api/nginx/streams",
            true,
            Some(json!({
                "name": "vnc",
                "listen_addr": "127.0.0.1",
                "listen_port": 8444,
                "upstream": "192.168.1.10:5900"
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = fx
        .send(
            "PUT",
            "/api/nginx/http-port",
            true,
            Some(json!({ "http_port": 8444 })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("TCP 代理"),
        "{body}"
    );
}

#[tokio::test]
async fn missing_binary_fails_enable_and_keeps_disabled() {
    let missing = PathBuf::from("/nonexistent/nginx-bin-for-test");
    let fx = Fixture::build(Some(missing), false).await;
    let (status, body) = fx.get("/api/nginx/status").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["installed"], false);
    assert_eq!(body["running"], false);
    let (status, body) = fx
        .send(
            "PUT",
            "/api/nginx/enabled",
            true,
            Some(json!({ "enabled": true })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("未找到 nginx"),
        "{body}"
    );
    let settings = settings::Settings::load(&fx.pool, &fx.config)
        .await
        .unwrap();
    assert!(!settings.nginx_enabled, "启用失败应回滚开关");
    let (status, body) = fx.send("POST", "/api/nginx/restart", true, None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
}

#[tokio::test]
async fn domain_rename_and_delete_keep_sites_in_sync() {
    let fx = Fixture::new().await;
    fx.add_domain("app.example.com").await;
    fx.enable_nginx().await;
    let (status, site) = fx
        .send(
            "POST",
            "/api/nginx/sites",
            true,
            Some(json!({
                "domain": "app.example.com",
                "routes": [{ "path": "/", "upstream": "http://127.0.0.1:80" }]
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{site}");
    let rows = domains::list(&fx.pool).await.unwrap();
    let domain_id = rows[0].id;
    // 标记为自定义上传证书，避免域名改名时触发后台 ACME 签发
    sqlx::query("UPDATE domains SET cert_source = 'upload' WHERE id = ?")
        .bind(domain_id)
        .execute(&fx.pool)
        .await
        .unwrap();

    // 域名改名 → Nginx 站点域名同步
    let (status, body) = fx
        .send(
            "PUT",
            &format!("/api/domains/{domain_id}"),
            true,
            Some(json!({
                "domain": "renamed.example.com",
                "extra_domains": "",
                "proxy_name": "",
                "local_addr": "127.0.0.1:80",
                "host_header_rewrite": "",
                "enabled": true
            })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let sites = core::list_sites(&fx.pool).await.unwrap();
    assert_eq!(sites[0].domain, "renamed.example.com");

    // 删除域名 → 级联删除 Nginx 站点
    let response = fx
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("DELETE")
                .uri(format!("/api/domains/{domain_id}"))
                .header(header::COOKIE, &fx.cookie)
                .header("X-CSRF-Token", &fx.csrf)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(core::list_sites(&fx.pool).await.unwrap().is_empty());

    // 删除域名后后台 trigger_nginx_apply 会重写配置；等待其完成并确认站点已从磁盘配置移除
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let text = fx.config_text();
        if !text.contains("server_name renamed.example.com;")
            && !text.contains("server_name app.example.com;")
        {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "超时：删除域名后 nginx 配置未更新"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }

    // 关闭 nginx 应停止进程
    let (status, body) = fx
        .send(
            "PUT",
            "/api/nginx/enabled",
            true,
            Some(json!({ "enabled": false })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["running"], false);
    assert_eq!(body["enabled"], false);
}
