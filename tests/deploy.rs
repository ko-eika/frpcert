//! 集成测试：多 DNS 服务商（腾讯云 DNSPod）与云平台证书同步（阿里云 / 腾讯云）。
//!
//! 外部云 API 用本地 axum mock 服务模拟，不访问真实网络；只有假凭证字符串。

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use frpcert::acme::dnspod::TencentDns;
use frpcert::acme::{
    CertError, CertProvider, DnsChallenge, DnsProviderKind, IssueRequest, IssuedCert,
};
use frpcert::config::Config;
use frpcert::db;
use frpcert::deploy::aliyun::AliyunDeployer;
use frpcert::deploy::tencent::TencentDeployer;
use frpcert::deploy::{
    self, CloudDeployer, DefaultCloudDeployer, DeployManager, KIND_ALIYUN_CDN, KIND_ALIYUN_SLB,
    KIND_TENCENT_CDN, KIND_TENCENT_CLB, STATUS_ERROR, STATUS_OK,
};
use frpcert::domains::{self, ValidatedDomain};
use frpcert::settings::CloudCredentials;
use serde_json::{Value, json};
use sqlx::SqlitePool;

fn test_config(data_dir: &Path) -> Config {
    let dir = data_dir.to_str().unwrap().to_string();
    let map: HashMap<&str, &str> = [
        ("DATA_DIR", dir.as_str()),
        ("ADMIN_PASSWORD", "test-password"),
        ("SESSION_SECRET", "0123456789abcdef0123456789abcdef"),
    ]
    .into_iter()
    .collect();
    Config::from_lookup(|key| map.get(key).map(|value| value.to_string())).unwrap()
}

// ── 阿里云 mock ─────────────────────────────────────────────────────

/// mock 服务端记录下来的请求参数（Action → 参数表）。
type SeenRequests = Arc<Mutex<Vec<HashMap<String, String>>>>;

async fn aliyun_handler(
    State(seen): State<SeenRequests>,
    Query(params): Query<HashMap<String, String>>,
) -> Json<Value> {
    let action = params.get("Action").cloned().unwrap_or_default();
    seen.lock().unwrap().push(params);
    match action.as_str() {
        "UploadServerCertificate" => Json(json!({
            "RequestId": "req-upload",
            "ServerCertificateId": "cert-ali-123"
        })),
        _ => Json(json!({ "RequestId": "req-ok" })),
    }
}

async fn spawn_aliyun_mock() -> (String, SeenRequests) {
    let seen: SeenRequests = Arc::new(Mutex::new(Vec::new()));
    let router = Router::new()
        .route("/", get(aliyun_handler))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{addr}/"), seen)
}

// ── 腾讯云 mock ─────────────────────────────────────────────────────

#[derive(Clone, Default)]
struct TencentSeen {
    requests: Arc<Mutex<Vec<(String, String, Value)>>>,
}

async fn tencent_handler(
    State(seen): State<TencentSeen>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Json<Value> {
    let action = headers
        .get("x-tc-action")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    let auth = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    seen.requests
        .lock()
        .unwrap()
        .push((action.clone(), auth.clone(), body.clone()));
    assert!(auth.starts_with("TC3-HMAC-SHA256 Credential=AKIDtest/"));
    // DNSPod 模拟：a.example.com 不存在，example.com 存在
    if action == "DescribeDomain" {
        let domain = body.get("Domain").and_then(Value::as_str).unwrap_or("");
        if domain == "example.com" {
            return Json(
                json!({ "Response": { "Domain": { "Name": "example.com" }, "RequestId": "r1" } }),
            );
        }
        return Json(json!({
            "Response": {
                "Error": { "Code": "ResourceNotFound.NoDataOfRecord", "Message": "记录列表为空" },
                "RequestId": "r1"
            }
        }));
    }
    if action == "DescribeRecordList" {
        return Json(json!({ "Response": { "RecordList": [], "RequestId": "r1" } }));
    }
    if action == "CreateRecord" {
        return Json(json!({ "Response": { "RecordId": 456, "RequestId": "r1" } }));
    }
    if action == "UploadCertificate" {
        return Json(json!({ "Response": { "CertificateId": "cert-tx-123", "RequestId": "r1" } }));
    }
    Json(json!({ "Response": { "RequestId": "r1" } }))
}

async fn spawn_tencent_mock() -> (String, TencentSeen) {
    let seen = TencentSeen::default();
    let router = Router::new()
        .route("/", post(tencent_handler))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    (format!("http://{addr}"), seen)
}

// ── 测试 ────────────────────────────────────────────────────────────

#[tokio::test]
async fn dnspod_presents_reuses_and_cleans_up_txt_record() {
    let (endpoint, seen) = spawn_tencent_mock().await;
    let dns = TencentDns::new("AKIDtest", "testsecret")
        .unwrap()
        .with_endpoint(endpoint)
        .unwrap();

    let record = dns
        .present("app.example.com", "challenge-token")
        .await
        .unwrap();
    assert_eq!(record.zone, "example.com");
    assert_eq!(record.fqdn, "_acme-challenge.app.example.com");
    assert_eq!(record.record_id, "456");
    assert_eq!(record.provider, DnsProviderKind::Tencent);
    assert_eq!(dns.kind(), DnsProviderKind::Tencent);

    dns.cleanup(&record).await.unwrap();

    let requests = seen.requests.lock().unwrap().clone();
    let actions: Vec<&str> = requests
        .iter()
        .map(|(action, _, _)| action.as_str())
        .collect();
    // 先探测 app.example.com（不存在）再探测 example.com，然后查、建、删
    assert_eq!(
        actions,
        vec![
            "DescribeDomain",
            "DescribeDomain",
            "DescribeRecordList",
            "CreateRecord",
            "DeleteRecord"
        ]
    );
    let create = requests
        .iter()
        .find(|(action, _, _)| action == "CreateRecord")
        .unwrap();
    assert_eq!(create.2["Domain"], "example.com");
    assert_eq!(create.2["SubDomain"], "_acme-challenge.app");
    assert_eq!(create.2["RecordType"], "TXT");
    assert_eq!(create.2["Value"], "challenge-token");
    assert_eq!(create.2["TTL"], 600);
    let delete = requests
        .iter()
        .find(|(action, _, _)| action == "DeleteRecord")
        .unwrap();
    assert_eq!(delete.2["Domain"], "example.com");
    assert_eq!(delete.2["RecordId"], 456);

    // 缓存按完整记录名生效：换了子域名仍需重新探测一次
    seen.requests.lock().unwrap().clear();
    let record2 = dns.present("www.example.com", "other-token").await.unwrap();
    assert_eq!(record2.zone, "example.com");
    let actions: Vec<String> = seen
        .requests
        .lock()
        .unwrap()
        .iter()
        .map(|(action, _, _)| action.clone())
        .collect();
    assert_eq!(
        actions,
        vec![
            "DescribeDomain",
            "DescribeDomain",
            "DescribeRecordList",
            "CreateRecord"
        ]
    );
}

#[tokio::test]
async fn dnspod_zone_not_found_is_reported() {
    let (endpoint, _seen) = spawn_tencent_mock().await;
    let dns = TencentDns::new("AKIDtest", "testsecret")
        .unwrap()
        .with_endpoint(endpoint)
        .unwrap();
    let err = dns.present("app.unknown.test", "v").await.unwrap_err();
    assert!(err.to_string().contains("找不到对应的托管域名"), "{err}");
}

#[tokio::test]
async fn aliyun_deployer_updates_cdn_and_slb() {
    let (endpoint, seen) = spawn_aliyun_mock().await;
    let deployer = AliyunDeployer::new("LTAI-test-id", "test-secret")
        .unwrap()
        .with_endpoints(endpoint.clone(), endpoint.clone());

    let msg = deployer
        .deploy_cdn("static.example.com", "CERT-PEM-DATA", "KEY-PEM-DATA")
        .await
        .unwrap();
    assert!(msg.contains("static.example.com"));

    let msg = deployer
        .deploy_slb(
            "cn-hangzhou",
            "lb-abc",
            443,
            "CERT-PEM-DATA",
            "KEY-PEM-DATA",
        )
        .await
        .unwrap();
    assert!(msg.contains("cert-ali-123"));

    let requests = seen.lock().unwrap().clone();
    let actions: Vec<&str> = requests
        .iter()
        .map(|params| params.get("Action").map(String::as_str).unwrap_or(""))
        .collect();
    assert_eq!(
        actions,
        vec![
            "SetCdnDomainSSLCertificate",
            "UploadServerCertificate",
            "SetListenerAttribute"
        ]
    );
    let cdn = &requests[0];
    assert_eq!(cdn["DomainName"], "static.example.com");
    assert_eq!(cdn["CertType"], "upload");
    assert_eq!(cdn["SSLPub"], "CERT-PEM-DATA");
    assert_eq!(cdn["SSLPri"], "KEY-PEM-DATA");
    assert_eq!(cdn["SSLProtocol"], "on");
    assert!(cdn.contains_key("Signature"));
    let bind = &requests[2];
    assert_eq!(bind["RegionId"], "cn-hangzhou");
    assert_eq!(bind["LoadBalancerId"], "lb-abc");
    assert_eq!(bind["ListenerPort"], "443");
    assert_eq!(bind["ServerCertificateId"], "cert-ali-123");
}

#[tokio::test]
async fn tencent_deployer_updates_cdn_and_clb() {
    let (endpoint, seen) = spawn_tencent_mock().await;
    let deployer = TencentDeployer::new("AKIDtest", "testsecret")
        .unwrap()
        .with_endpoints(endpoint.clone(), endpoint.clone());

    let msg = deployer
        .deploy_cdn("static.example.com", "CERT-PEM-DATA", "KEY-PEM-DATA")
        .await
        .unwrap();
    assert!(msg.contains("static.example.com"));

    let msg = deployer
        .deploy_clb(
            "ap-guangzhou",
            "lb-tx",
            "lbl-tx",
            "CERT-PEM-DATA",
            "KEY-PEM-DATA",
        )
        .await
        .unwrap();
    assert!(msg.contains("cert-tx-123"));

    let requests = seen.requests.lock().unwrap().clone();
    let actions: Vec<&str> = requests
        .iter()
        .map(|(action, _, _)| action.as_str())
        .collect();
    assert_eq!(
        actions,
        vec!["UpdateCertificate", "UploadCertificate", "ModifyListener"]
    );
    assert_eq!(requests[0].2["Domain"], "static.example.com");
    assert_eq!(requests[0].2["Certificate"], "CERT-PEM-DATA");
    assert_eq!(requests[0].2["PrivateKey"], "KEY-PEM-DATA");
    assert_eq!(requests[1].2["CertificateContent"], "CERT-PEM-DATA");
    assert_eq!(requests[1].2["CertificateType"], "SVR");
    assert_eq!(requests[2].2["LoadBalancerId"], "lb-tx");
    assert_eq!(requests[2].2["ListenerId"], "lbl-tx");
    assert_eq!(requests[2].2["Certificate"]["CertId"], "cert-tx-123");
}

#[tokio::test]
async fn default_deployer_reports_missing_credentials() {
    let deployer = DefaultCloudDeployer::new(CloudCredentials::default());
    let err = deployer
        .deploy(
            KIND_ALIYUN_CDN,
            &json!({"domain":"a.example.com"}),
            "c",
            "k",
        )
        .await
        .unwrap_err();
    assert!(err.contains("系统设置") && err.contains("阿里云"), "{err}");
    let err = deployer
        .deploy(
            KIND_TENCENT_CDN,
            &json!({"domain":"a.example.com"}),
            "c",
            "k",
        )
        .await
        .unwrap_err();
    assert!(err.contains("系统设置") && err.contains("腾讯云"), "{err}");
}

// ── DeployManager（Mock CloudDeployer） ─────────────────────────────

struct MockDeployer {
    calls: Mutex<Vec<(String, Value)>>,
    fail_kind: Option<String>,
}

#[async_trait]
impl CloudDeployer for MockDeployer {
    async fn deploy(
        &self,
        kind: &str,
        config: &Value,
        cert_pem: &str,
        key_pem: &str,
    ) -> Result<String, String> {
        self.calls
            .lock()
            .unwrap()
            .push((kind.to_string(), config.clone()));
        // 确认传入的是证书内容而不是占位
        assert!(cert_pem.contains("CERT-PEM"));
        assert!(key_pem.contains("KEY-PEM"));
        if self.fail_kind.as_deref() == Some(kind) {
            Err("模拟云平台报错".into())
        } else {
            Ok(format!("已同步 {kind}"))
        }
    }
}

async fn setup_domain(pool: &SqlitePool, domain: &str) -> i64 {
    let input = ValidatedDomain::new(domain, "", "127.0.0.1:8080", "", true).unwrap();
    domains::insert(pool, &input).await.unwrap().id
}

fn write_fake_cert(data_dir: &Path, domain: &str) {
    let dir = domains::cert_dir(data_dir, domain);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("fullchain.pem"), "-----CERT-PEM-----").unwrap();
    std::fs::write(dir.join("privkey.pem"), "-----KEY-PEM-----").unwrap();
}

#[tokio::test]
async fn deploy_manager_syncs_enabled_targets_and_records_results() {
    let dir = tempfile::tempdir().unwrap();
    let config = Arc::new(test_config(dir.path()));
    let pool = db::open(&config.data_dir).await.unwrap();
    let domain_id = setup_domain(&pool, "app.example.com").await;
    write_fake_cert(&config.data_dir, "app.example.com");

    let cdn = deploy::validate_target(
        KIND_ALIYUN_CDN,
        "主站",
        true,
        &json!({"domain": "app.example.com"}),
    )
    .unwrap();
    let clb = deploy::validate_target(
        KIND_TENCENT_CLB,
        "",
        true,
        &json!({"region": "ap-guangzhou", "load_balancer_id": "lb-1", "listener_id": "lbl-1"}),
    )
    .unwrap();
    let disabled = deploy::validate_target(
        KIND_ALIYUN_SLB,
        "",
        false,
        &json!({"region_id": "cn-hangzhou", "load_balancer_id": "lb-2", "listener_port": 443}),
    )
    .unwrap();
    deploy::insert(&pool, domain_id, &cdn).await.unwrap();
    deploy::insert(&pool, domain_id, &clb).await.unwrap();
    deploy::insert(&pool, domain_id, &disabled).await.unwrap();

    let mock = Arc::new(MockDeployer {
        calls: Mutex::new(Vec::new()),
        fail_kind: Some(KIND_TENCENT_CLB.to_string()),
    });
    let manager = DeployManager::with_deployer(pool.clone(), config.clone(), mock.clone());
    let results = manager.sync_domain(domain_id).await;
    assert_eq!(results.len(), 2, "停用的目标不应同步");
    assert!(results[0].ok);
    assert!(!results[1].ok);
    assert!(results[1].message.contains("模拟云平台报错"));
    assert_eq!(mock.calls.lock().unwrap().len(), 2);

    let rows = deploy::list_for_domain(&pool, domain_id).await.unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].last_status, STATUS_OK);
    assert!(rows[0].last_sync_at.is_some());
    assert_eq!(rows[1].last_status, STATUS_ERROR);
    assert_eq!(rows[1].last_error.as_deref(), Some("模拟云平台报错"));
    assert_eq!(rows[2].last_status, "pending");

    // 事件记录成功 / 失败，不包含证书或私钥内容
    let events: Vec<(String, String)> =
        sqlx::query_as("SELECT level, message FROM events ORDER BY id ASC")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(
        events
            .iter()
            .any(|(level, msg)| level == "info" && msg.contains("证书已同步到阿里云 CDN"))
    );
    assert!(
        events
            .iter()
            .any(|(level, msg)| level == "error" && msg.contains("证书同步失败：腾讯云 CLB"))
    );
    for (_, message) in &events {
        assert!(!message.contains("CERT-PEM"));
        assert!(!message.contains("KEY-PEM"));
    }

    // 删除域名时同步目标一并清理
    domains::delete(&pool, domain_id).await.unwrap();
    assert!(
        deploy::list_for_domain(&pool, domain_id)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn deploy_manager_reports_missing_cert_files() {
    let dir = tempfile::tempdir().unwrap();
    let config = Arc::new(test_config(dir.path()));
    let pool = db::open(&config.data_dir).await.unwrap();
    let domain_id = setup_domain(&pool, "nocert.example.com").await;
    let cdn = deploy::validate_target(
        KIND_TENCENT_CDN,
        "",
        true,
        &json!({"domain": "nocert.example.com"}),
    )
    .unwrap();
    deploy::insert(&pool, domain_id, &cdn).await.unwrap();

    let mock = Arc::new(MockDeployer {
        calls: Mutex::new(Vec::new()),
        fail_kind: None,
    });
    let manager = DeployManager::with_deployer(pool.clone(), config.clone(), mock.clone());
    let results = manager.sync_domain(domain_id).await;
    assert_eq!(results.len(), 1);
    assert!(!results[0].ok);
    assert!(results[0].message.contains("证书文件不存在"));
    assert!(mock.calls.lock().unwrap().is_empty());
    let rows = deploy::list_for_domain(&pool, domain_id).await.unwrap();
    assert_eq!(rows[0].last_status, STATUS_ERROR);
}

// ── 签发成功自动触发同步（CertManager → DeployManager）────────────────

/// 记录收到的证书 / 私钥内容的假部署器。
struct RecordingDeployer {
    calls: Mutex<Vec<(String, String, String)>>,
}

#[async_trait]
impl CloudDeployer for RecordingDeployer {
    async fn deploy(
        &self,
        kind: &str,
        _config: &Value,
        cert_pem: &str,
        key_pem: &str,
    ) -> Result<String, String> {
        self.calls.lock().unwrap().push((
            kind.to_string(),
            cert_pem.to_string(),
            key_pem.to_string(),
        ));
        Ok("已上传".into())
    }
}

/// 生成自签证书并落盘的假签发实现。
struct IssueProvider;

#[async_trait]
impl CertProvider for IssueProvider {
    async fn issue(&self, req: &IssueRequest) -> Result<IssuedCert, CertError> {
        use frpcert::acme::certfile::{parse_leaf_cert, write_cert_files};

        let mut names = vec![req.domain.clone()];
        for extra in &req.extra_domains {
            if !names.contains(extra) {
                names.push(extra.clone());
            }
        }
        let key = rcgen::KeyPair::generate().map_err(|err| CertError::Crypto(err.to_string()))?;
        let params = rcgen::CertificateParams::new(names)
            .map_err(|err| CertError::Crypto(err.to_string()))?;
        let cert_pem = params
            .self_signed(&key)
            .map_err(|err| CertError::Crypto(err.to_string()))?
            .pem();
        let key_pem = key.serialize_pem();
        let files = write_cert_files(&req.out_dir, &cert_pem, &key_pem)?;
        let meta = parse_leaf_cert(&cert_pem).map_err(|err| CertError::Other(err.to_string()))?;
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

#[tokio::test]
async fn certificate_issue_success_automatically_syncs_deploy_targets() {
    use frpcert::api::AppState;

    let dir = tempfile::tempdir().unwrap();
    let config = test_config(dir.path());
    let pool = db::open(&config.data_dir).await.unwrap();
    let domain_id = setup_domain(&pool, "sync.example.com").await;

    let target = deploy::validate_target(
        KIND_ALIYUN_CDN,
        "主站 CDN",
        true,
        &json!({"domain": "sync.example.com"}),
    )
    .unwrap();
    deploy::insert(&pool, domain_id, &target).await.unwrap();

    let deployer = Arc::new(RecordingDeployer {
        calls: Mutex::new(Vec::new()),
    });
    let manager =
        DeployManager::with_deployer(pool.clone(), Arc::new(config.clone()), deployer.clone());
    let state = AppState::with_provider_and_deployer(
        config.clone(),
        pool.clone(),
        Some(Arc::new(IssueProvider)),
        Some(manager),
    )
    .unwrap();

    let issued = state
        .certs
        .issue_domain(domain_id)
        .await
        .expect("签发应成功");
    assert!(issued.sans.contains(&"sync.example.com".to_string()));

    {
        let calls = deployer.calls.lock().unwrap();
        assert_eq!(calls.len(), 1, "签发成功后应自动同步一次");
        assert_eq!(calls[0].0, KIND_ALIYUN_CDN);
        assert!(calls[0].1.contains("BEGIN CERTIFICATE"));
        assert!(calls[0].2.contains("PRIVATE KEY"));
    }

    let rows = deploy::list_for_domain(&pool, domain_id).await.unwrap();
    assert_eq!(rows[0].last_status, STATUS_OK);
    assert!(rows[0].last_sync_at.is_some());

    let events: Vec<(String, String)> =
        sqlx::query_as("SELECT level, message FROM events ORDER BY id ASC")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(
        events
            .iter()
            .any(|(level, msg)| level == "info" && msg.contains("证书已同步到阿里云 CDN"))
    );
    for (_, message) in &events {
        assert!(!message.contains("PRIVATE KEY"));
        assert!(!message.contains("BEGIN CERTIFICATE"));
    }
}
