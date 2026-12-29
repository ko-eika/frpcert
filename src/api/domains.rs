//! 域名管理接口：列表、新增、编辑、删除、证书详情、自定义上传证书。

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{SecondsFormat, Utc};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, AppState, Authed};
use crate::acme::certfile;
use crate::custom_proxies;
use crate::db;
use crate::domains::{self, CertInfo, DomainRow, DomainView, ValidatedDomain};

#[derive(Debug, Deserialize)]
pub struct DomainPayload {
    pub domain: String,
    #[serde(default)]
    pub extra_domains: String,
    /// frpc 代理名称（`[[proxies]] name`）；留空或等于自身默认 `web-<id>` 表示使用默认名称。
    #[serde(default)]
    pub proxy_name: String,
    /// 自动签发时使用的 DNS 服务商：`aliyun`（默认，阿里云云解析）或 `tencent`（腾讯云 DNSPod）。
    #[serde(default)]
    pub dns_provider: Option<String>,
    pub local_addr: String,
    #[serde(default)]
    pub host_header_rewrite: String,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// 证书方式：`acme`（默认，自动签发）或 `upload`（自定义上传，仅新增时有效；
    /// 编辑时只支持传 `acme` 切回自动签发）。
    #[serde(default)]
    pub cert_source: Option<String>,
    /// 自定义上传的证书链 PEM（仅新增且 `cert_source=upload` 时使用）。
    #[serde(default)]
    pub cert_pem: Option<String>,
    /// 自定义上传的私钥 PEM（仅新增且 `cert_source=upload` 时使用）。
    #[serde(default)]
    pub key_pem: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct EnabledPayload {
    pub enabled: bool,
}

#[derive(Debug, Deserialize)]
pub struct CertUploadPayload {
    pub cert_pem: String,
    pub key_pem: String,
}

fn default_enabled() -> bool {
    true
}

fn cert_source_from_raw(raw: &str) -> Result<&'static str, ApiError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "acme" => Ok(domains::CERT_SOURCE_ACME),
        "upload" => Ok(domains::CERT_SOURCE_UPLOAD),
        other => Err(ApiError::BadRequest(format!(
            "证书方式只能是 acme（自动签发）或 upload（自定义上传），收到「{other}」"
        ))),
    }
}

/// 域名 + 附加域名（小写）：证书需要覆盖的全部名字。
fn expected_cert_names(domain: &str, extra_domains: &str) -> Vec<String> {
    let mut names = vec![domain.trim().to_ascii_lowercase()];
    for extra in extra_domains
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        let name = extra.to_ascii_lowercase();
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

fn parse_payload(
    payload: Result<Json<DomainPayload>, JsonRejection>,
) -> Result<DomainPayload, ApiError> {
    match payload {
        Ok(Json(payload)) => Ok(payload),
        Err(rejection) => Err(ApiError::BadRequest(format!(
            "请求体不合法：{}",
            rejection.body_text()
        ))),
    }
}

fn validate(payload: &DomainPayload, own_id: Option<i64>) -> Result<ValidatedDomain, ApiError> {
    let mut input = ValidatedDomain::new(
        &payload.domain,
        &payload.extra_domains,
        &payload.local_addr,
        &payload.host_header_rewrite,
        payload.enabled,
    )
    .map_err(ApiError::BadRequest)?;
    input.proxy_name =
        domains::normalize_proxy_name(&payload.proxy_name, own_id).map_err(ApiError::BadRequest)?;
    input.dns_provider =
        domains::normalize_dns_provider(payload.dns_provider.as_deref().unwrap_or(""))
            .map_err(ApiError::BadRequest)?;
    Ok(input)
}

/// 自定义代理名称不能与其它域名（含默认 `web-<id>`）或自定义代理重名。
async fn ensure_proxy_name_available(
    state: &AppState,
    proxy_name: &str,
    self_id: Option<i64>,
) -> Result<(), ApiError> {
    if proxy_name.is_empty() {
        return Ok(());
    }
    let rows = domains::list(&state.db).await?;
    if let Some(other) = rows
        .iter()
        .find(|row| Some(row.id) != self_id && domains::effective_proxy_name(row) == proxy_name)
    {
        return Err(ApiError::Conflict(format!(
            "代理名称 {proxy_name} 已被域名 {} 使用，请换一个名称",
            other.domain
        )));
    }
    let proxies = custom_proxies::list(&state.db).await?;
    if proxies.iter().any(|proxy| proxy.name == proxy_name) {
        return Err(ApiError::Conflict(format!(
            "代理名称 {proxy_name} 已被自定义代理使用，请换一个名称"
        )));
    }
    Ok(())
}

/// 域名 + 附加域名（用于检查是否与启用中的自定义代理域名冲突）。
fn domain_candidates(domain: &str, extra_domains: &str) -> Vec<String> {
    let mut out = vec![domain.trim().to_string()];
    out.extend(
        extra_domains
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string),
    );
    out
}

async fn view_of(state: &AppState, row: &DomainRow) -> DomainView {
    let renew_days = state.renew_days().await;
    let issuing = state.certs.is_issuing(&row.domain);
    domains::view(row, &state.config.data_dir, renew_days, Utc::now(), issuing)
}

/// `GET /api/domains`
pub async fn list(
    State(state): State<AppState>,
    _authed: Authed,
) -> Result<Json<Vec<DomainView>>, ApiError> {
    let rows = domains::list(&state.db).await?;
    let renew_days = state.renew_days().await;
    let now = Utc::now();
    Ok(Json(
        rows.iter()
            .map(|row| {
                let issuing = state.certs.is_issuing(&row.domain);
                domains::view(row, &state.config.data_dir, renew_days, now, issuing)
            })
            .collect(),
    ))
}

/// `POST /api/domains`
pub async fn create(
    State(state): State<AppState>,
    _authed: Authed,
    payload: Result<Json<DomainPayload>, JsonRejection>,
) -> Result<Response, ApiError> {
    let payload = parse_payload(payload)?;
    let input = validate(&payload, None)?;
    ensure_proxy_name_available(&state, &input.proxy_name, None).await?;
    let cert_source = match payload
        .cert_source
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None => domains::CERT_SOURCE_ACME,
        Some(raw) => cert_source_from_raw(raw)?,
    };
    let uploaded = if cert_source == domains::CERT_SOURCE_UPLOAD {
        let names = expected_cert_names(&input.domain, &input.extra_domains);
        Some(
            certfile::prepare_uploaded_cert(
                payload.cert_pem.as_deref().unwrap_or(""),
                payload.key_pem.as_deref().unwrap_or(""),
                &names,
                Utc::now(),
            )
            .map_err(|err| ApiError::BadRequest(err.to_string()))?,
        )
    } else {
        if payload.cert_pem.is_some() || payload.key_pem.is_some() {
            return Err(ApiError::BadRequest(
                "选择自动签发时不要提交证书内容（cert_pem / key_pem）".into(),
            ));
        }
        None
    };
    let candidates = domain_candidates(&input.domain, &input.extra_domains);
    if let Some(conflict) =
        custom_proxies::conflict_with_custom_domains(&state.db, &candidates).await?
    {
        return Err(ApiError::Conflict(conflict));
    }
    let mut row = match domains::insert(&state.db, &input).await {
        Ok(row) => row,
        Err(err) if domains::is_unique_violation(&err) => {
            return Err(ApiError::Conflict(format!("域名 {} 已存在", input.domain)));
        }
        Err(err) => return Err(err.into()),
    };
    if let Some(uploaded) = uploaded {
        let out_dir = domains::cert_dir(&state.config.data_dir, &row.domain);
        if let Err(err) =
            certfile::write_cert_files(&out_dir, &uploaded.chain_pem, &uploaded.key_pem)
        {
            // 证书写入失败：回滚刚插入的域名，避免留下「没有证书文件」的空记录
            let _ = domains::delete(&state.db, row.id).await;
            return Err(ApiError::Internal(anyhow::anyhow!(
                "写入上传证书失败：{err}"
            )));
        }
        let not_after = uploaded
            .meta
            .not_after
            .to_rfc3339_opts(SecondsFormat::Secs, true);
        let uploaded_at = db::now_iso();
        domains::record_uploaded(&state.db, row.id, &not_after, &uploaded_at).await?;
        row = domains::get(&state.db, row.id)
            .await?
            .ok_or(ApiError::NotFound)?;
        db::log_event(
            &state.db,
            Some(row.id),
            "info",
            &format!(
                "新增域名 {}（后端 {}，自定义上传证书，有效期至 {not_after}）",
                row.domain, row.local_addr
            ),
            &format!(
                "Added domain {} (backend {}, custom uploaded certificate, valid until {not_after})",
                row.domain, row.local_addr
            ),
        )
        .await;
        // 证书文件已就位，直接重新生成配置即可（不触发 ACME 签发）
        state.trigger_apply();
    } else {
        db::log_event(
            &state.db,
            Some(row.id),
            "info",
            &format!("新增域名 {}（后端 {}）", row.domain, row.local_addr),
            &format!("Added domain {} (backend {})", row.domain, row.local_addr),
        )
        .await;
        // 新增域名后：已配置签发实现时异步签发证书；并重新生成 frpc 配置
        state.certs.trigger(row.id).await;
        state.trigger_apply();
    }
    Ok((StatusCode::CREATED, Json(view_of(&state, &row).await)).into_response())
}

/// `PUT /api/domains/{id}`
pub async fn update(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    _authed: Authed,
    payload: Result<Json<DomainPayload>, JsonRejection>,
) -> Result<Json<DomainView>, ApiError> {
    let payload = parse_payload(payload)?;
    if payload.cert_pem.is_some() || payload.key_pem.is_some() {
        return Err(ApiError::BadRequest(
            "更新域名不能同时提交证书内容，请使用「上传证书」接口（PUT /api/domains/{id}/cert）"
                .into(),
        ));
    }
    let input = validate(&payload, Some(id))?;
    let Some(existing) = domains::get(&state.db, id).await? else {
        return Err(ApiError::NotFound);
    };
    let requested_source = match payload
        .cert_source
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        None => None,
        Some(raw) => Some(cert_source_from_raw(raw)?),
    };
    if requested_source == Some(domains::CERT_SOURCE_UPLOAD)
        && existing.cert_source != domains::CERT_SOURCE_UPLOAD
    {
        return Err(ApiError::BadRequest(
            "切换为自定义上传证书请使用「上传证书」接口（PUT /api/domains/{id}/cert）".into(),
        ));
    }
    let switch_to_acme = requested_source == Some(domains::CERT_SOURCE_ACME)
        && existing.cert_source != domains::CERT_SOURCE_ACME;
    ensure_proxy_name_available(&state, &input.proxy_name, Some(id)).await?;
    let candidates = domain_candidates(&input.domain, &input.extra_domains);
    if let Some(conflict) =
        custom_proxies::conflict_with_custom_domains(&state.db, &candidates).await?
    {
        return Err(ApiError::Conflict(conflict));
    }
    let domain_changed = existing.domain != input.domain;
    // 主域名或附加域名变化 → 现有证书的 SAN 对不上了，需要重新签发（自定义证书则提示重新上传）
    let cert_input_changed = domain_changed || existing.extra_domains != input.extra_domains;
    let mut row = match domains::update(&state.db, id, &input, domain_changed).await {
        Ok(row) => row,
        Err(err) if domains::is_unique_violation(&err) => {
            return Err(ApiError::Conflict(format!("域名 {} 已存在", input.domain)));
        }
        Err(err) => return Err(err.into()),
    };
    // 域名改名时同步 Nginx 站点的关联域名；附加域名变化会影响 nginx server_name，稍后重新应用
    if domain_changed {
        crate::nginx::rename_site_domain(&state.db, &existing.domain, &row.domain).await?;
    }
    let nginx_site_affected = domain_changed || existing.extra_domains != row.extra_domains;

    let mut notes: Vec<&str> = Vec::new();
    let mut notes_en: Vec<&str> = Vec::new();
    if domain_changed {
        notes.push("域名变更，证书状态已重置");
        notes_en.push("domain changed, certificate status reset");
    }
    if existing.extra_domains != input.extra_domains {
        notes.push("附加域名变更");
        notes_en.push("extra domains changed");
    }
    if existing.local_addr != input.local_addr {
        notes.push("后端地址变更");
        notes_en.push("backend address changed");
    }
    if existing.host_header_rewrite != input.host_header_rewrite {
        notes.push("Host 改写变更");
        notes_en.push("Host rewrite changed");
    }
    if domains::effective_proxy_name(&existing) != domains::effective_proxy_name(&row) {
        notes.push("代理名称变更");
        notes_en.push("proxy name changed");
    }
    if existing.dns_provider != row.dns_provider {
        notes.push("DNS 服务商变更");
        notes_en.push("DNS provider changed");
    }
    if (existing.enabled != 0) != input.enabled {
        notes.push(if input.enabled {
            "已启用"
        } else {
            "已停用"
        });
        notes_en.push(if input.enabled { "enabled" } else { "disabled" });
    }
    if switch_to_acme {
        domains::mark_acme(&state.db, id).await?;
        row = domains::get(&state.db, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        notes.push("证书方式改为自动签发");
        notes_en.push("certificate mode switched to automatic issuance");
    } else if cert_input_changed && row.cert_source == domains::CERT_SOURCE_UPLOAD {
        domains::record_error(
            &state.db,
            id,
            "域名或附加域名已变更，自定义上传证书可能不再匹配，请重新上传证书",
        )
        .await?;
        row = domains::get(&state.db, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        notes.push("自定义证书需重新上传");
        notes_en.push("custom certificate needs re-upload");
    }
    let detail = if notes.is_empty() {
        "无字段变化".to_string()
    } else {
        notes.join("，")
    };
    let detail_en = if notes_en.is_empty() {
        "no field changes".to_string()
    } else {
        notes_en.join(", ")
    };
    db::log_event(
        &state.db,
        Some(row.id),
        "info",
        &format!("修改域名 {}（{detail}）", row.domain),
        &format!("Updated domain {} ({detail_en})", row.domain),
    )
    .await;
    let should_trigger =
        switch_to_acme || (cert_input_changed && row.cert_source != domains::CERT_SOURCE_UPLOAD);
    if should_trigger {
        state.certs.trigger(row.id).await;
    }
    if nginx_site_affected {
        state.trigger_nginx_apply();
    }
    state.trigger_apply();
    Ok(Json(view_of(&state, &row).await))
}

/// `PUT /api/domains/{id}/enabled`：只切换域名启用状态并重新应用配置。
/// 供「代理配置」里自动生成代理的启用 / 停用按钮使用，与域名管理中的记录保持同步。
pub async fn toggle_enabled(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    _authed: Authed,
    payload: Result<Json<EnabledPayload>, JsonRejection>,
) -> Result<Json<DomainView>, ApiError> {
    let Json(payload) = payload.map_err(|rejection| {
        ApiError::BadRequest(format!("请求体不合法：{}", rejection.body_text()))
    })?;
    let Some(existing) = domains::get(&state.db, id).await? else {
        return Err(ApiError::NotFound);
    };
    domains::set_enabled(&state.db, id, payload.enabled).await?;
    let row = domains::get(&state.db, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    db::log_event(
        &state.db,
        Some(row.id),
        "info",
        &format!(
            "{}域名 {}（{}）",
            if payload.enabled { "启用" } else { "停用" },
            row.domain,
            if existing.enabled != 0 {
                "原为启用"
            } else {
                "原为停用"
            }
        ),
        &format!(
            "{} domain {} (was {})",
            if payload.enabled {
                "Enabled"
            } else {
                "Disabled"
            },
            row.domain,
            if existing.enabled != 0 {
                "enabled"
            } else {
                "disabled"
            }
        ),
    )
    .await;
    state.trigger_apply();
    Ok(Json(view_of(&state, &row).await))
}

#[derive(Debug, Deserialize)]
pub struct DeleteQuery {
    pub delete_certs: Option<String>,
}

/// `DELETE /api/domains/{id}?delete_certs=0|1`
pub async fn delete(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(query): Query<DeleteQuery>,
    _authed: Authed,
) -> Result<Json<Value>, ApiError> {
    let Some(row) = domains::get(&state.db, id).await? else {
        return Err(ApiError::NotFound);
    };
    // 等该域名正在进行的签发结束，避免删除后还有任务往证书目录写文件
    state.certs.wait_idle(&row.domain).await;
    domains::delete(&state.db, id).await?;
    // 同时移除关联的 Nginx HTTP 站点并重新应用 nginx 配置
    if crate::nginx::delete_site_by_domain(&state.db, &row.domain).await? {
        state.trigger_nginx_apply();
    }
    let want_delete = matches!(query.delete_certs.as_deref(), Some("1") | Some("true"));
    let mut deleted_files = false;
    if want_delete {
        let dir = domains::cert_dir(&state.config.data_dir, &row.domain);
        if dir.exists() {
            tokio::fs::remove_dir_all(&dir).await.map_err(|err| {
                ApiError::Internal(anyhow::anyhow!(
                    "删除证书目录 {} 失败：{err}",
                    dir.display()
                ))
            })?;
            deleted_files = true;
        }
    }
    db::log_event(
        &state.db,
        None,
        "info",
        &format!(
            "删除域名 {}（{}）",
            row.domain,
            if deleted_files {
                "同时删除证书文件"
            } else {
                "保留证书文件"
            }
        ),
        &format!(
            "Deleted domain {} ({})",
            row.domain,
            if deleted_files {
                "certificate files deleted"
            } else {
                "certificate files kept"
            }
        ),
    )
    .await;
    state.trigger_apply();
    Ok(Json(json!({ "ok": true, "deleted_files": deleted_files })))
}

/// `GET /api/domains/{id}/cert`：证书元信息（不含私钥）；还没证书时 404。
pub async fn cert(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    _authed: Authed,
) -> Result<Json<CertInfo>, ApiError> {
    let Some(row) = domains::get(&state.db, id).await? else {
        return Err(ApiError::NotFound);
    };
    let renew_days = state.renew_days().await;
    let mut info = domains::cert_info(&row, &state.config.data_dir, renew_days, Utc::now());
    domains::apply_issuing(&mut info, state.certs.is_issuing(&row.domain));
    if info.status == domains::CERT_STATUS_MISSING {
        return Err(ApiError::NotFound);
    }
    Ok(Json(info))
}

/// `PUT /api/domains/{id}/cert`：上传（或替换）自定义证书，并把域名证书来源切换为 `upload`。
///
/// 证书会校验 PEM 结构、未过期、SAN 是否覆盖主域名与附加域名，并核对私钥是否匹配；
/// 校验通过后原子写入 `certs/<域名>/`，随后重新应用 frpc 配置。
pub async fn upload_cert(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    _authed: Authed,
    payload: Result<Json<CertUploadPayload>, JsonRejection>,
) -> Result<Json<DomainView>, ApiError> {
    let Json(payload) = payload.map_err(|rejection| {
        ApiError::BadRequest(format!("请求体不合法：{}", rejection.body_text()))
    })?;
    let Some(existing) = domains::get(&state.db, id).await? else {
        return Err(ApiError::NotFound);
    };
    let names = expected_cert_names(&existing.domain, &existing.extra_domains);
    let uploaded =
        certfile::prepare_uploaded_cert(&payload.cert_pem, &payload.key_pem, &names, Utc::now())
            .map_err(|err| ApiError::BadRequest(err.to_string()))?;
    // 等可能正在进行的自动签发结束，避免刚上传的文件被随后写回覆盖。
    state.certs.wait_idle(&existing.domain).await;
    let out_dir = domains::cert_dir(&state.config.data_dir, &existing.domain);
    certfile::write_cert_files(&out_dir, &uploaded.chain_pem, &uploaded.key_pem)
        .map_err(|err| ApiError::Internal(anyhow::anyhow!("写入上传证书失败：{err}")))?;
    let not_after = uploaded
        .meta
        .not_after
        .to_rfc3339_opts(SecondsFormat::Secs, true);
    let uploaded_at = db::now_iso();
    domains::record_uploaded(&state.db, id, &not_after, &uploaded_at).await?;
    let row = domains::get(&state.db, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    db::log_event(
        &state.db,
        Some(id),
        "info",
        &format!("上传自定义证书：{}（有效期至 {not_after}）", row.domain),
        &format!(
            "Uploaded custom certificate: {} (valid until {not_after})",
            row.domain
        ),
    )
    .await;
    state.trigger_apply();
    // 上传/替换证书后也按配置同步到云平台（后台执行，不阻塞上传请求）
    state.deploy.spawn_sync_domain(id);
    Ok(Json(view_of(&state, &row).await))
}

/// `POST /api/domains/{id}/renew`：强制重新签发（不受剩余天数阈值限制），后台执行，立即返回 202。
///
/// 「重试失败任务」也走这个接口。未配置签发凭证时 400；该域名已在签发中时 409。
pub async fn renew(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    _authed: Authed,
) -> Result<Response, ApiError> {
    let Some(row) = domains::get(&state.db, id).await? else {
        return Err(ApiError::NotFound);
    };
    if row.cert_source == domains::CERT_SOURCE_UPLOAD {
        return Err(ApiError::BadRequest(format!(
            "域名 {} 使用自定义上传证书，不支持自动续签；请在「域名管理」重新上传证书",
            row.domain
        )));
    }
    if !state.certs.has_provider() {
        return Err(ApiError::BadRequest(
            "未配置 DNS API 凭证，无法签发证书（请在「系统设置 → 云平台 API 凭证」填写阿里云 AK/SK 或腾讯云 SecretId/SecretKey）".into(),
        ));
    }
    if !state.certs.trigger(id).await {
        return Err(ApiError::Conflict(format!(
            "域名 {} 正在签发中，请稍后再试",
            row.domain
        )));
    }
    db::log_event(
        &state.db,
        Some(id),
        "info",
        &format!("手动触发续签：{}", row.domain),
        &format!("Manually triggered renewal: {}", row.domain),
    )
    .await;
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({ "ok": true, "status": domains::CERT_STATUS_ISSUING })),
    )
        .into_response())
}
