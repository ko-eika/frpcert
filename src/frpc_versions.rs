//! frpc 版本管理：扫描托管版本、按平台下载官方 release、校验并安装、切换/删除。
//!
//! 托管目录：`<DATA_DIR>/frpc/versions/<version>/frpc`（Linux / macOS 可执行位 0755）。
//! 所有 frpc 都从托管目录运行；设置里的 `frpc.version` 为 `x.y.z`，
//! 为空表示尚未选择版本（首次在「穿透服务」页选择后下载安装）。

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use flate2::read::GzDecoder;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::config::Config;
use crate::db::Db;
use crate::frpc::detect_version;
use crate::settings;

/// 内置默认 frpc 版本：仅作为界面占位 / 首次推荐值，首次启动不会自动下载。
pub const DEFAULT_FRPC_VERSION: &str = "0.68.0";
/// 官方 release 下载前缀（未在「配置下载源」里自定义时使用）。
pub const DEFAULT_FRP_DOWNLOAD_BASE: &str = "https://github.com/fatedier/frp/releases/download";
/// GitHub releases API 默认值，用于获取可选版本列表（可在设置里覆盖）。
pub const DEFAULT_FRP_RELEASES_API: &str = "https://api.github.com/repos/fatedier/frp/releases";
/// 设置页给出的常见版本（也可以手动输入任意 x.y.z，下载时按官方 release 命名取文件）。
pub const KNOWN_VERSIONS: &[&str] = &["0.68.0", "0.61.2", "0.58.1", "0.54.0", "0.52.3"];
/// 压缩包 / 解压后二进制的体积上限，避免异常大文件打满磁盘。
pub const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_BINARY_BYTES: u64 = 128 * 1024 * 1024;

// ── 路径 ─────────────────────────────────────────────────────────────

pub fn versions_root(data_dir: &Path) -> PathBuf {
    data_dir.join("frpc").join("versions")
}

/// 某个托管版本的目录（`version` 必须是已规范化的 `x.y.z`）。
pub fn managed_dir(data_dir: &Path, version: &str) -> PathBuf {
    versions_root(data_dir).join(version)
}

/// 某个托管版本的 frpc 路径。
pub fn managed_bin(data_dir: &Path, version: &str) -> PathBuf {
    managed_dir(data_dir, version).join(bin_name())
}

fn bin_name() -> &'static str {
    if cfg!(windows) { "frpc.exe" } else { "frpc" }
}

/// 把 `v0.68.0` / ` 0.68.0 ` 规范化为 `0.68.0`；只接受 `x.y.z` 纯数字，用于路径拼接。
pub fn normalize_version(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    let value = value
        .strip_prefix('v')
        .or_else(|| value.strip_prefix('V'))
        .unwrap_or(value);
    let parts: Vec<&str> = value.split('.').collect();
    if parts.len() != 3 {
        return Err(format!("版本号格式应为 x.y.z（例如 0.68.0）：{raw}"));
    }
    let mut nums = [0u32; 3];
    for (slot, part) in nums.iter_mut().zip(parts.iter()) {
        if part.is_empty() || part.len() > 6 || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(format!("版本号格式应为 x.y.z（例如 0.68.0）：{raw}"));
        }
        *slot = part.parse().map_err(|_| format!("版本号数值过大：{raw}"))?;
    }
    Ok(format!("{}.{}.{}", nums[0], nums[1], nums[2]))
}

fn version_key(version: &str) -> (u32, u32, u32) {
    let mut parts = version.split('.').map(|part| part.parse().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

/// 已安装的托管版本（新版本在前）。
pub fn installed_versions(data_dir: &Path) -> Vec<String> {
    let root = versions_root(data_dir);
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut versions: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let version = normalize_version(&name).ok()?;
            managed_bin(data_dir, &version).is_file().then_some(version)
        })
        .collect();
    versions.sort_by_key(|v| std::cmp::Reverse(version_key(v)));
    versions.dedup();
    versions
}

/// 按设置选择的版本计算 frpc 可执行文件路径。
///
/// - `x.y.z`：`<DATA_DIR>/frpc/versions/x.y.z/frpc`（即使文件缺失也返回该路径，
///   由调用方如实报告「未安装 / 文件缺失」，不会悄悄换成别的版本）；
/// - 空值 / 非法值：回落到内置默认版本 `DEFAULT_FRPC_VERSION` 的托管路径。
pub fn resolve_bin(config: &Config, selection: &str) -> PathBuf {
    let version = normalize_version(selection).unwrap_or_else(|_| DEFAULT_FRPC_VERSION.to_string());
    managed_bin(&config.data_dir, &version)
}

// ── 平台与下载 ───────────────────────────────────────────────────────

/// 返回 frp release 资源名里使用的 `(os, arch)`，例如 `("darwin", "arm64")`。
pub fn platform_triplet() -> Result<(String, String), String> {
    let os = match std::env::consts::OS {
        "linux" => "linux",
        "macos" => "darwin",
        other => {
            return Err(format!(
                "不支持自动下载的平台：{other}（仅支持 Linux / macOS）"
            ));
        }
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "arm" => "arm",
        other => return Err(format!("不支持自动下载的 CPU 架构：{other}")),
    };
    Ok((os.to_string(), arch.to_string()))
}

pub fn asset_name(version: &str, os: &str, arch: &str) -> String {
    format!("frp_{version}_{os}_{arch}.tar.gz")
}

/// 从 `frp_sha256_checksums.txt` 里找指定资源的 SHA-256（小写十六进制）。
pub fn checksum_for(checksums_text: &str, asset: &str) -> Option<String> {
    checksums_text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        (name == asset && hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_lowercase())
    })
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// 从 tar.gz 中只取文件名为 `frpc` 的普通文件（忽略路径，天然避免目录穿越）。
pub fn extract_frpc_from_tar_gz(bytes: &[u8], max_bytes: u64) -> Result<Vec<u8>, String> {
    let decoder = GzDecoder::new(bytes);
    let mut archive = tar::Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|err| format!("解析压缩包失败：{err}"))?;
    for entry in entries {
        let mut entry = entry.map_err(|err| format!("解析压缩包条目失败：{err}"))?;
        let path = entry
            .path()
            .map_err(|err| format!("读取压缩包条目路径失败：{err}"))?
            .into_owned();
        if path.file_name().and_then(|name| name.to_str()) != Some(bin_name()) {
            continue;
        }
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let declared = entry.header().size().unwrap_or(0);
        if declared > max_bytes {
            return Err("压缩包里的 frpc 体积异常，已中止安装".into());
        }
        let mut buffer = Vec::with_capacity(declared as usize);
        entry
            .by_ref()
            .take(max_bytes + 1)
            .read_to_end(&mut buffer)
            .map_err(|err| format!("解压 frpc 失败：{err}"))?;
        if buffer.len() as u64 > max_bytes {
            return Err("解压后的 frpc 体积异常，已中止安装".into());
        }
        if buffer.is_empty() {
            return Err("压缩包里的 frpc 为空".into());
        }
        return Ok(buffer);
    }
    Err("压缩包里没有找到 frpc 可执行文件".into())
}

fn write_executable(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o755);
    }
    let mut file = options
        .open(path)
        .map_err(|err| format!("写入 {} 失败：{err}", path.display()))?;
    file.write_all(bytes)
        .map_err(|err| format!("写入 {} 失败：{err}", path.display()))?;
    file.sync_all()
        .map_err(|err| format!("同步 {} 失败：{err}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
            .map_err(|err| format!("设置可执行权限失败：{err}"))?;
    }
    Ok(())
}

/// 把下载好的二进制安装为托管版本：先写临时文件 → `-v` 验证版本 → 原子替换。
pub fn install_binary(data_dir: &Path, version: &str, binary: &[u8]) -> Result<PathBuf, String> {
    let version = normalize_version(version)?;
    let dir = managed_dir(data_dir, &version);
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("创建版本目录 {} 失败：{err}", dir.display()))?;
    let temp = dir.join(format!(".{}.tmp-{}", bin_name(), std::process::id()));
    if let Err(err) = write_executable(&temp, binary) {
        let _ = std::fs::remove_file(&temp);
        return Err(err);
    }
    let detected = detect_version(&temp);
    if let Err(reason) = match detected {
        Some(found) if found.contains(&version) => Ok(()),
        Some(found) => Err(format!(
            "下载的 frpc 报告版本 {found}，与期望的 {version} 不一致，已放弃安装"
        )),
        None => Err("新下载的 frpc 无法执行（-v 失败），已放弃安装".to_string()),
    } {
        let _ = std::fs::remove_file(&temp);
        return Err(reason);
    }
    let final_path = managed_bin(data_dir, &version);
    if let Err(err) = std::fs::rename(&temp, &final_path) {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("安装 frpc {version} 失败：{err}"));
    }
    Ok(final_path)
}

fn http_client() -> Result<reqwest::Client, String> {
    // reqwest 使用 rustls-no-provider，必须保证默认加密后端已安装（幂等；测试里不经过 main 也不会崩）。
    crate::init_crypto();
    reqwest::Client::builder()
        .user_agent(concat!("frpcert/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|err| format!("创建 HTTP 客户端失败：{}", describe_error(&err)))
}

/// 把错误及其 `source` 链拼成一行，便于定位网络 / TLS / 代理问题。
fn describe_error(err: &dyn std::error::Error) -> String {
    let mut out = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        out.push('：');
        out.push_str(&cause.to_string());
        source = cause.source();
    }
    out
}

/// 解析后的一条版本源。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSource {
    /// 配置里的原始源地址（用于日志与错误消息展示）。
    pub raw: String,
    /// 实际拼接 `v{version}/...` 的下载前缀。
    pub download_base: String,
    /// 推导出的 GitHub releases API；自建镜像前缀（形如 `http://host`）为 `None`。
    pub releases_api: Option<String>,
    /// 对应的 releases 页面地址（`{镜像前缀?}https://github.com/{owner}/{repo}/releases`）。
    pub page_url: Option<String>,
}

/// 根据 `github.com/` 之前的字符串（可能是空、协议头本身、或镜像/加速前缀）拼出 github 站点根地址。
fn github_origin(prefix: &str) -> String {
    let lower = prefix.to_ascii_lowercase();
    if lower.is_empty() {
        "https://github.com".to_string()
    } else if lower.ends_with("http://") || lower.ends_with("https://") {
        // `https://` 或 `https://镜像前缀/https://`：已经带协议，直接接 github.com
        format!("{prefix}github.com")
    } else {
        format!("{prefix}https://github.com")
    }
}

fn valid_repo_part(part: &str) -> bool {
    !part.is_empty()
        && part.len() <= 100
        && part
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-' | '.'))
}

/// 把配置的「源」解析成下载前缀与版本列表 API：
///
/// - GitHub 仓库 releases 地址：`https://github.com/{owner}/{repo}/releases`
///   （也接受 `/releases/download`、仓库根地址，或前面带镜像/加速前缀，例如
///   `https://gh-proxy.com/https://github.com/fatedier/frp/releases`）
///   → 下载前缀 `{前缀}https://github.com/{owner}/{repo}/releases/download`，
///   版本列表 API `https://api.github.com/repos/{owner}/{repo}/releases`；
/// - GitHub API 地址：`https://api.github.com/repos/{owner}/{repo}/releases` → 同上；
/// - 其它 http/https 前缀（自建镜像，如 `http://127.0.0.1:8077`）→ 原样作为下载前缀，不推导 API。
pub fn resolve_source(raw: &str) -> ResolvedSource {
    let base = raw.trim().trim_end_matches('/');
    let lower = base.to_ascii_lowercase();

    // 1) api.github.com/repos/{owner}/{repo}[/releases]
    if let Some(pos) = lower.find("api.github.com/repos/") {
        let prefix = &base[..pos];
        let rest = &base[pos + "api.github.com/repos/".len()..];
        let mut segs = rest.split('/').filter(|seg| !seg.is_empty());
        let owner = segs.next().unwrap_or("");
        let repo = segs.next().unwrap_or("").trim_end_matches(".git");
        if valid_repo_part(owner) && valid_repo_part(repo) {
            let page = format!("{}/{owner}/{repo}/releases", github_origin(prefix));
            return ResolvedSource {
                raw: base.to_string(),
                download_base: format!("{page}/download"),
                releases_api: Some(format!(
                    "https://api.github.com/repos/{owner}/{repo}/releases"
                )),
                page_url: Some(page),
            };
        }
    }

    // 2) github.com/{owner}/{repo}[/...]，可能前面带镜像 / 加速前缀
    let mut from = 0usize;
    while let Some(rel) = lower[from..].find("github.com/") {
        let pos = from + rel;
        let at_boundary = pos == 0 || base.as_bytes()[pos - 1] == b'/';
        let is_api = lower[..pos].ends_with("api.");
        if is_api || !at_boundary {
            from = pos + 1;
            continue;
        }
        let prefix = &base[..pos];
        let rest = &base[pos + "github.com/".len()..];
        let mut segs = rest.split('/').filter(|seg| !seg.is_empty());
        let owner = segs.next().unwrap_or("");
        let repo = segs.next().unwrap_or("").trim_end_matches(".git");
        if valid_repo_part(owner) && valid_repo_part(repo) {
            let page = format!("{}/{owner}/{repo}/releases", github_origin(prefix));
            return ResolvedSource {
                raw: base.to_string(),
                download_base: format!("{page}/download"),
                releases_api: Some(format!(
                    "https://api.github.com/repos/{owner}/{repo}/releases"
                )),
                page_url: Some(page),
            };
        }
        break;
    }

    // 3) 其它：当作自建镜像的下载前缀原样使用
    ResolvedSource {
        raw: base.to_string(),
        download_base: base.to_string(),
        releases_api: None,
        page_url: None,
    }
}

/// 源在界面/默认值里展示的规范形态：GitHub 源展示为 `.../releases`，其它原样返回。
pub fn source_display(raw: &str) -> String {
    match resolve_source(raw) {
        ResolvedSource {
            page_url: Some(page),
            ..
        } => page,
        ResolvedSource { raw, .. } => raw,
    }
}

/// 从下载源列表推导版本列表 API（按顺序去重；非 GitHub 源不产生 API）。
pub fn releases_apis_from_sources(sources: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in sources {
        if let Some(api) = resolve_source(raw).releases_api
            && !out.contains(&api)
        {
            out.push(api);
        }
    }
    out
}

/// 下载指定版本的官方 frpc（单个下载源；保留给测试/兼容用），校验 SHA-256 并用 `-v` 核对版本后安装。
pub async fn download_and_install(
    data_dir: &Path,
    version: &str,
    base_url: &str,
) -> Result<PathBuf, String> {
    download_and_install_from_sources(
        data_dir,
        version,
        std::slice::from_ref(&base_url.to_string()),
    )
    .await
}

/// 按顺序尝试多个下载源：前一个失败自动换下一个；全部失败时返回汇总原因（单源时保留原始错误）。
/// 每个源都校验同一份 SHA-256 清单并用 `-v` 核对版本，安装成功后不再尝试后续源。
pub async fn download_and_install_from_sources(
    data_dir: &Path,
    version: &str,
    base_urls: &[String],
) -> Result<PathBuf, String> {
    let version = normalize_version(version)?;
    let (os, arch) = platform_triplet()?;
    let asset = asset_name(&version, &os, &arch);
    let sources: Vec<ResolvedSource> = base_urls
        .iter()
        .map(|raw| resolve_source(raw))
        .filter(|source| !source.download_base.is_empty())
        .collect();
    if sources.is_empty() {
        return Err("下载源地址为空".into());
    }
    let mut failures: Vec<(String, String)> = Vec::new();
    for source in &sources {
        match download_from_source(data_dir, &version, &asset, &source.download_base).await {
            Ok(path) => return Ok(path),
            Err(err) => {
                if sources.len() > 1 {
                    tracing::warn!(
                        source = %source.raw,
                        base = %source.download_base,
                        %err,
                        "下载源失败，尝试下一个"
                    );
                }
                failures.push((source.raw.clone(), err));
            }
        }
    }
    if failures.len() == 1 {
        return Err(failures.remove(0).1);
    }
    let details = failures
        .iter()
        .map(|(base, err)| format!("{base} → {err}"))
        .collect::<Vec<_>>()
        .join("；");
    Err(format!(
        "所有下载源都失败了（共 {} 个）：{details}",
        failures.len()
    ))
}

async fn download_from_source(
    data_dir: &Path,
    version: &str,
    asset: &str,
    base: &str,
) -> Result<PathBuf, String> {
    let checksums_url = format!("{base}/v{version}/frp_sha256_checksums.txt");
    let asset_url = format!("{base}/v{version}/{asset}");
    let client = http_client()?;

    let response = client.get(&checksums_url).send().await.map_err(|err| {
        format!(
            "下载校验文件失败（{checksums_url}）：{}",
            describe_error(&err)
        )
    })?;
    if !response.status().is_success() {
        return Err(format!(
            "下载校验文件失败（{checksums_url}）：HTTP {}",
            response.status().as_u16()
        ));
    }
    let checksums = response
        .text()
        .await
        .map_err(|err| format!("读取校验文件失败：{}", describe_error(&err)))?;
    if checksums.len() > 2 * 1024 * 1024 {
        return Err("校验文件体积异常，已中止下载".into());
    }
    let expected = checksum_for(&checksums, asset)
        .ok_or_else(|| format!("校验文件里没有 {asset} 的记录，可能该版本不存在"))?;

    let response = client
        .get(&asset_url)
        .send()
        .await
        .map_err(|err| format!("下载 {asset} 失败（{asset_url}）：{}", describe_error(&err)))?;
    if !response.status().is_success() {
        return Err(format!(
            "下载 {asset} 失败（{asset_url}）：HTTP {}",
            response.status().as_u16()
        ));
    }
    if let Some(length) = response.content_length()
        && length > MAX_ARCHIVE_BYTES
    {
        return Err(format!("压缩包过大（{length} 字节），已中止下载"));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|err| format!("读取下载内容失败：{}", describe_error(&err)))?;
    if bytes.len() as u64 > MAX_ARCHIVE_BYTES {
        return Err("压缩包过大，已中止下载".into());
    }
    let actual = sha256_hex(&bytes);
    if actual != expected {
        return Err(format!(
            "SHA-256 校验失败：期望 {expected}，实际 {actual}，已放弃安装"
        ));
    }
    let binary = extract_frpc_from_tar_gz(&bytes, MAX_BINARY_BYTES)?;
    install_binary(data_dir, version, &binary)
}

/// 解析 GitHub releases API 响应：取 `tag_name`，跳过 draft / prerelease / 非 `x.y.z` 标签，按版本降序去重。
pub fn parse_github_releases(body: &str) -> Result<Vec<String>, String> {
    let value: serde_json::Value = serde_json::from_str(body)
        .map_err(|err| format!("解析 GitHub releases 响应失败：{err}"))?;
    let items = value
        .as_array()
        .ok_or_else(|| "GitHub releases 响应不是数组".to_string())?;
    let mut versions: Vec<String> = Vec::new();
    for item in items {
        if item.get("draft").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        if item
            .get("prerelease")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            continue;
        }
        let Some(tag) = item.get("tag_name").and_then(|v| v.as_str()) else {
            continue;
        };
        if let Ok(version) = normalize_version(tag)
            && !versions.contains(&version)
        {
            versions.push(version);
        }
    }
    if versions.is_empty() {
        return Err("GitHub releases 里没有可用的正式版本".into());
    }
    versions.sort_by_key(|v| std::cmp::Reverse(version_key(v)));
    Ok(versions)
}

/// 请求 GitHub releases API 获取可用版本列表（失败返回中文原因，由调用方决定是否回退常用版本）。
pub async fn fetch_available_versions(api_base: &str) -> Result<Vec<String>, String> {
    let base = api_base.trim_end_matches('/');
    if base.is_empty() {
        return Err("版本列表地址为空".into());
    }
    let url = format!("{base}?per_page=30");
    let client = http_client()?;
    let response = client
        .get(&url)
        .timeout(Duration::from_secs(12))
        .send()
        .await
        .map_err(|err| format!("请求 {url} 失败：{}", describe_error(&err)))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("GitHub API 返回 HTTP {}", status.as_u16()));
    }
    let body = response
        .text()
        .await
        .map_err(|err| format!("读取响应失败：{}", describe_error(&err)))?;
    if body.len() > 2 * 1024 * 1024 {
        return Err("GitHub releases 响应体积异常".into());
    }
    parse_github_releases(&body)
}

#[derive(Debug, Clone, Serialize)]
pub struct AvailableVersions {
    /// 可用版本（新版本在前）；获取失败时回退为内置常用版本。
    pub versions: Vec<String>,
    pub source: String,
    /// `true`：列表来自 GitHub；`false`：回退到内置常用版本。
    pub live: bool,
    pub message: Option<String>,
}

/// 可用版本视图（单源版本列表 API 包装，保留给测试/兼容用）。
pub async fn available_versions_view(api_base: &str) -> AvailableVersions {
    available_versions_view_sources(&[api_base.to_string()]).await
}

/// 可用版本视图：按顺序尝试多个版本列表 API，成功即返回；全部失败时回退 `KNOWN_VERSIONS` 并给出汇总原因。
pub async fn available_versions_view_sources(api_bases: &[String]) -> AvailableVersions {
    let sources: Vec<String> = api_bases
        .iter()
        .map(|base| base.trim().trim_end_matches('/').to_string())
        .filter(|base| !base.is_empty())
        .collect();
    if sources.is_empty() {
        return AvailableVersions {
            versions: KNOWN_VERSIONS.iter().map(|v| v.to_string()).collect(),
            source: String::new(),
            live: false,
            message: Some("无法获取版本列表（未配置版本列表源），已回退到内置常用版本".into()),
        };
    }
    let mut failures: Vec<(String, String)> = Vec::new();
    for base in &sources {
        match fetch_available_versions(base).await {
            Ok(versions) => {
                return AvailableVersions {
                    versions,
                    source: base.clone(),
                    live: true,
                    message: None,
                };
            }
            Err(err) => {
                if sources.len() > 1 {
                    tracing::warn!(%base, %err, "版本列表源失败，尝试下一个");
                }
                failures.push((base.clone(), err));
            }
        }
    }
    let detail = failures
        .iter()
        .map(|(base, err)| format!("{base} → {err}"))
        .collect::<Vec<_>>()
        .join("；");
    AvailableVersions {
        versions: KNOWN_VERSIONS.iter().map(|v| v.to_string()).collect(),
        source: sources.first().cloned().unwrap_or_default(),
        live: false,
        message: Some(format!(
            "无法从版本列表源获取版本列表（{detail}），已回退到内置常用版本"
        )),
    }
}

/// 删除一个托管版本目录。
pub fn remove_version(data_dir: &Path, version: &str) -> Result<(), String> {
    let version = normalize_version(version)?;
    let dir = managed_dir(data_dir, &version);
    if !dir.is_dir() {
        return Err(format!("frpc {version} 未安装"));
    }
    std::fs::remove_dir_all(&dir).map_err(|err| format!("删除 frpc {version} 失败：{err}"))
}

// ── 给设置页的版本视图 ───────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VersionEntry {
    /// 托管版本号 `x.y.z`（对应设置里可选的值）。
    pub version: String,
    pub path: String,
    pub installed: bool,
    /// 运行 `frpc -v` 探测到的版本（托管版本即版本号本身）。
    pub detected: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct VersionsView {
    /// 设置里选中的托管版本 `x.y.z`（未设置时为默认版本）。
    pub active: String,
    pub versions: Vec<VersionEntry>,
    pub known_versions: Vec<String>,
    /// 例如 `darwin_arm64`。
    pub platform: String,
    /// 生效的第一个下载源（为兼容保留；完整有序列表见 `download_bases`）。
    pub download_base: String,
    /// 生效的下载源（按顺序尝试，前一个失败自动换下一个）。
    pub download_bases: Vec<String>,
    pub download_supported: bool,
}

/// 同步构建版本视图（调用 `frpc -v` 探测已安装版本，放到阻塞线程池里调）。
///
/// `selected` 为空表示尚未选择版本：`active` 为空，不生成待安装条目，
/// 界面引导用户从已安装 / 可安装列表里挑选。
pub fn build_view(config: &Config, selected: &str, download_bases: &[String]) -> VersionsView {
    let selected = normalize_version(selected).unwrap_or_default();
    let bases: Vec<String> = if download_bases.is_empty() {
        vec![DEFAULT_FRP_DOWNLOAD_BASE.to_string()]
    } else {
        download_bases.to_vec()
    };
    let installed = installed_versions(&config.data_dir);
    let mut versions = Vec::with_capacity(installed.len() + 1);
    for version in &installed {
        versions.push(VersionEntry {
            version: version.clone(),
            path: managed_bin(&config.data_dir, version).display().to_string(),
            installed: true,
            detected: Some(version.clone()),
            active: selected == *version,
        });
    }
    if !selected.is_empty() && !installed.iter().any(|v| v == &selected) {
        versions.push(VersionEntry {
            version: selected.clone(),
            path: managed_bin(&config.data_dir, &selected)
                .display()
                .to_string(),
            installed: false,
            detected: None,
            active: true,
        });
    }
    let (platform, download_supported) = match platform_triplet() {
        Ok((os, arch)) => (format!("{os}_{arch}"), true),
        Err(_) => (
            format!("{}_{}", std::env::consts::OS, std::env::consts::ARCH),
            false,
        ),
    };
    VersionsView {
        active: selected,
        versions,
        known_versions: KNOWN_VERSIONS.iter().map(|v| v.to_string()).collect(),
        platform,
        download_base: bases.first().cloned().unwrap_or_default(),
        download_bases: bases,
        download_supported,
    }
}

/// 读取当前设置（选中的版本与下载源）并返回版本视图（供 API 使用）。
pub async fn versions_view(config: &Config, db: &Db) -> Result<VersionsView, String> {
    let settings = settings::Settings::load(db, config)
        .await
        .map_err(|err| format!("读取 frpc 版本设置失败：{err}"))?;
    let selected = settings.frpc_version;
    let download_bases = settings.frpc_download_bases;
    let config = config.clone();
    // build_view 会同步执行 `frpc -v`，放到阻塞线程池避免卡住异步运行时。
    tokio::task::spawn_blocking(move || build_view(&config, &selected, &download_bases))
        .await
        .map_err(|err| format!("构建 frpc 版本视图失败：{err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_version_accepts_semver_and_rejects_traversal() {
        assert_eq!(normalize_version("0.68.0").unwrap(), "0.68.0");
        assert_eq!(normalize_version(" v0.68.0 ").unwrap(), "0.68.0");
        assert_eq!(normalize_version("0.61.02").unwrap(), "0.61.2");
        for bad in [
            "",
            "env",
            "0.68",
            "0.68.0.1",
            "0.68.",
            ".68.0",
            "../etc",
            "0.68.0-rc1",
            "a.b.c",
            "0.68.0/x",
            "0.68.0\n1",
        ] {
            assert!(normalize_version(bad).is_err(), "应拒绝 {bad:?}");
        }
    }

    #[test]
    fn asset_name_matches_official_release_naming() {
        assert_eq!(
            asset_name("0.68.0", "darwin", "arm64"),
            "frp_0.68.0_darwin_arm64.tar.gz"
        );
        assert_eq!(
            asset_name("0.68.0", "linux", "amd64"),
            "frp_0.68.0_linux_amd64.tar.gz"
        );
        let (os, arch) = platform_triplet().unwrap();
        assert!(!os.is_empty() && !arch.is_empty());
    }

    #[test]
    fn checksum_for_parses_sha256sum_output() {
        let text = "9f344774971dfb9ae90ee1f633de68d1755c98510227a67289ec78081fc5c8fa  frp_0.68.0_darwin_arm64.tar.gz\n\
                    ecf99eecdcea216f37dec5726f8020af66468dd4e13516e3b5c7863ea316f031  frp_0.68.0_android_arm64.tar.gz\n";
        assert_eq!(
            checksum_for(text, "frp_0.68.0_darwin_arm64.tar.gz").as_deref(),
            Some("9f344774971dfb9ae90ee1f633de68d1755c98510227a67289ec78081fc5c8fa")
        );
        assert_eq!(checksum_for(text, "frp_0.68.0_linux_amd64.tar.gz"), None);
        assert_eq!(
            checksum_for(
                "bad  frp_0.68.0_linux_amd64.tar.gz",
                "frp_0.68.0_linux_amd64.tar.gz"
            ),
            None
        );
        assert_eq!(checksum_for("*abc", "abc"), None);
    }

    #[test]
    fn sha256_hex_matches_known_digest() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn extract_rejects_archive_without_frpc() {
        let mut builder = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_size(3);
        header.set_cksum();
        builder
            .append_data(
                &mut header,
                "frp_0.68.0_darwin_arm64/README.md",
                &b"hey"[..],
            )
            .unwrap();
        let tar_bytes = builder.into_inner().unwrap();
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut encoder, &tar_bytes).unwrap();
        let gz = encoder.finish().unwrap();
        let err = extract_frpc_from_tar_gz(&gz, 1024).unwrap_err();
        assert!(err.contains("没有找到 frpc"), "{err}");
    }

    #[test]
    fn parse_github_releases_filters_and_sorts() {
        let body = r#"[
            {"tag_name": "v0.61.2", "draft": false, "prerelease": false},
            {"tag_name": "v0.68.0", "draft": false, "prerelease": false},
            {"tag_name": "v0.69.0-rc1", "draft": false, "prerelease": true},
            {"tag_name": "v0.70.0", "draft": true, "prerelease": false},
            {"tag_name": "nightly", "draft": false, "prerelease": false},
            {"tag_name": "v0.61.2", "draft": false, "prerelease": false}
        ]"#;
        assert_eq!(
            parse_github_releases(body).unwrap(),
            vec!["0.68.0".to_string(), "0.61.2".to_string()]
        );
        assert!(
            parse_github_releases("[]")
                .unwrap_err()
                .contains("没有可用的正式版本")
        );
        assert!(
            parse_github_releases("{}")
                .unwrap_err()
                .contains("不是数组")
        );
        assert!(
            parse_github_releases("not json")
                .unwrap_err()
                .contains("解析")
        );
    }

    #[test]
    fn installed_versions_are_sorted_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = versions_root(dir.path());
        for version in ["0.58.1", "0.68.0", "0.61.2"] {
            let bin = managed_bin(dir.path(), version);
            std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
            std::fs::write(&bin, b"x").unwrap();
        }
        // 缺失 frpc 的目录 / 非法目录名被忽略
        std::fs::create_dir_all(managed_dir(dir.path(), "0.50.0")).unwrap();
        std::fs::create_dir_all(root.join("junk")).unwrap();
        assert_eq!(
            installed_versions(dir.path()),
            vec![
                "0.68.0".to_string(),
                "0.61.2".to_string(),
                "0.58.1".to_string()
            ]
        );
    }

    #[test]
    fn resolve_source_derives_download_base_and_api_from_releases_url() {
        // 仓库 releases 地址（用户直觉写法）
        let resolved = resolve_source("https://github.com/fatedier/frp/releases");
        assert_eq!(
            resolved.download_base,
            "https://github.com/fatedier/frp/releases/download"
        );
        assert_eq!(
            resolved.releases_api.as_deref(),
            Some("https://api.github.com/repos/fatedier/frp/releases")
        );
        assert_eq!(
            resolved.page_url.as_deref(),
            Some("https://github.com/fatedier/frp/releases")
        );

        // 旧的 download 前缀写法和仓库根地址 → 归一化到同一个结果
        for raw in [
            "https://github.com/fatedier/frp/releases/download",
            "https://github.com/fatedier/frp/releases/download/",
            "https://github.com/fatedier/frp",
            "https://github.com/fatedier/frp/",
            "https://github.com/fatedier/frp/releases/tag/v0.68.0",
        ] {
            let r = resolve_source(raw);
            assert_eq!(
                r.download_base, "https://github.com/fatedier/frp/releases/download",
                "{raw}"
            );
            assert_eq!(
                r.releases_api.as_deref(),
                Some("https://api.github.com/repos/fatedier/frp/releases"),
                "{raw}"
            );
        }

        // 镜像 / 加速前缀（gh-proxy 形式）：下载前缀保留前缀，API 仍指向官方 api.github.com
        let resolved =
            resolve_source("https://gh-proxy.com/https://github.com/fatedier/frp/releases");
        assert_eq!(
            resolved.download_base,
            "https://gh-proxy.com/https://github.com/fatedier/frp/releases/download"
        );
        assert_eq!(
            resolved.releases_api.as_deref(),
            Some("https://api.github.com/repos/fatedier/frp/releases")
        );
        assert_eq!(
            source_display("https://gh-proxy.com/https://github.com/fatedier/frp/releases"),
            "https://gh-proxy.com/https://github.com/fatedier/frp/releases"
        );

        // api.github.com 地址
        let resolved = resolve_source("https://api.github.com/repos/fatedier/frp/releases");
        assert_eq!(
            resolved.download_base,
            "https://github.com/fatedier/frp/releases/download"
        );
        assert!(resolved.releases_api.is_some());

        // 自建镜像 / 本地镜像前缀：原样作为下载前缀，不推导 API
        let resolved = resolve_source("http://127.0.0.1:8077/");
        assert_eq!(resolved.download_base, "http://127.0.0.1:8077");
        assert_eq!(resolved.releases_api, None);
        assert_eq!(
            source_display("http://127.0.0.1:8077/"),
            "http://127.0.0.1:8077"
        );

        // 空串
        let resolved = resolve_source("  ");
        assert_eq!(resolved.download_base, "");

        // 伪造的 github 域名不应被识别
        let resolved = resolve_source("https://mygithub.com/fatedier/frp/releases");
        assert_eq!(resolved.releases_api, None);
        assert_eq!(
            resolved.download_base,
            "https://mygithub.com/fatedier/frp/releases"
        );

        // 官方默认下载前缀展示为 releases 地址
        assert_eq!(
            source_display(DEFAULT_FRP_DOWNLOAD_BASE),
            "https://github.com/fatedier/frp/releases"
        );

        // 从源列表推导 API（保序去重；非 GitHub 源跳过）
        let apis = releases_apis_from_sources(&[
            "http://127.0.0.1:1".to_string(),
            "https://gh-proxy.com/https://github.com/fatedier/frp/releases".to_string(),
            "https://github.com/fatedier/frp".to_string(),
        ]);
        assert_eq!(
            apis,
            vec!["https://api.github.com/repos/fatedier/frp/releases".to_string()]
        );
        assert!(releases_apis_from_sources(&["http://127.0.0.1:1".to_string()]).is_empty());
    }
}
