//! nginx 托管版本管理：从可配置的下载源（默认 nginx.org 官方 Ubuntu 包目录）解析可用版本，
//! 下载 `.deb` 并提取出 `nginx` 可执行文件，校验 `nginx -v` 版本后安装到
//! `<DATA_DIR>/nginx/versions/<version>/nginx`。
//!
//! 约定：
//! - 设置 `nginx.version` 为空表示使用系统自带 nginx（`/usr/sbin/nginx` 等）；
//! - 选中托管版本后所有 nginx 操作都使用托管目录里的可执行文件；
//! - 下载源是包目录 URL（HTML 索引里包含 `nginx_<版本>-<修订>~<codename>_<arch>.deb`）；
//!   按当前 Linux 发行版 codename 与 CPU 架构挑选对应包，找不到精确 codename 时回退
//!   `noble` / `jammy`；也兼容直接按标准命名拼接下载地址。

use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use flate2::read::GzDecoder;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::config::Config;
use crate::db::Db;
use crate::nginx::{default_nginx_bin, detect_version};
use crate::settings;

/// 默认下载源：nginx.org 官方稳定版 Ubuntu 包目录（可在页面里配置多条并调整顺序）。
pub const DEFAULT_NGINX_DOWNLOAD_BASE: &str =
    "https://nginx.org/packages/ubuntu/pool/nginx/n/nginx";
/// 官方主线版包目录（界面预设之一）。
pub const MAINLINE_NGINX_DOWNLOAD_BASE: &str =
    "https://nginx.org/packages/mainline/ubuntu/pool/nginx/n/nginx";
/// 官方源不可用 / 离线时的常用版本回退（界面「可安装版本」用）。
pub const KNOWN_VERSIONS: &[&str] = &["1.30.9", "1.30.8", "1.30.7", "1.28.0"];
/// `.deb` 与解包后 tar 的体积上限，避免异常源打满磁盘。
pub const MAX_DEB_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_UNPACKED_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_BINARY_BYTES: u64 = 32 * 1024 * 1024;

// ── 路径与版本号 ──────────────────────────────────────────────────────

pub fn versions_root(data_dir: &Path) -> PathBuf {
    data_dir.join("nginx").join("versions")
}

pub fn managed_dir(data_dir: &Path, version: &str) -> PathBuf {
    versions_root(data_dir).join(version)
}

pub fn managed_bin(data_dir: &Path, version: &str) -> PathBuf {
    managed_dir(data_dir, version).join("nginx")
}

/// 把 `v1.30.9` / ` 1.30.9 ` 规范化为 `1.30.9`；只接受 `x.y.z` 纯数字，用于路径拼接。
pub fn normalize_version(raw: &str) -> Result<String, String> {
    let value = raw.trim();
    let value = value
        .strip_prefix('v')
        .or_else(|| value.strip_prefix('V'))
        .unwrap_or(value);
    let parts: Vec<&str> = value.split('.').collect();
    if parts.len() != 3 {
        return Err(format!("版本号格式应为 x.y.z（例如 1.30.9）：{raw}"));
    }
    let mut nums = [0u32; 3];
    for (slot, part) in nums.iter_mut().zip(parts.iter()) {
        if part.is_empty() || part.len() > 6 || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(format!("版本号格式应为 x.y.z（例如 1.30.9）：{raw}"));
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

/// 按设置里选择的版本计算 nginx 可执行文件路径：
/// - `x.y.z` → `<DATA_DIR>/nginx/versions/x.y.z/nginx`（即使缺失也按该路径报告）；
/// - 空 / 非法 → 系统自带 nginx（[`default_nginx_bin`]）。
pub fn resolve_bin(config: &Config, selection: &str) -> PathBuf {
    match normalize_version(selection) {
        Ok(version) if !selection.trim().is_empty() => managed_bin(&config.data_dir, &version),
        _ => default_nginx_bin(),
    }
}

// ── 平台识别与包索引解析 ──────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    /// 发行版 codename（如 `resolute` / `noble` / `bookworm`）。
    pub codename: String,
    /// nginx.org 包命名里的架构：`amd64` / `arm64`。
    pub arch: String,
}

impl Platform {
    pub fn label(&self) -> String {
        format!("{}-{}", self.codename, self.arch)
    }
}

fn os_release_fields() -> (Option<String>, Option<String>) {
    let Ok(text) = std::fs::read_to_string("/etc/os-release") else {
        return (None, None);
    };
    let mut id = None;
    let mut codename = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim().trim_matches('"').to_ascii_lowercase();
        match key.trim() {
            "ID" => id = Some(value),
            "VERSION_CODENAME" => codename = Some(value),
            _ => {}
        }
    }
    (id, codename)
}

/// 当前平台（仅 Linux 支持下载 nginx.org 官方的 Linux 包）。
pub fn current_platform() -> Result<Platform, String> {
    let os = std::env::consts::OS;
    if os != "linux" {
        return Err(format!(
            "不支持自动下载的平台：{os}（托管 nginx 使用 nginx.org 的 Linux 官方包，仅支持 Linux）"
        ));
    }
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => return Err(format!("不支持自动下载的 CPU 架构：{other}")),
    };
    let (_, codename) = os_release_fields();
    Ok(Platform {
        codename: codename.unwrap_or_else(|| "noble".to_string()),
        arch: arch.to_string(),
    })
}

/// codename 优先级：当前系统 codename 最优先，其次回退到 Ubuntu noble / jammy。
fn preferred_codenames(platform: &Platform) -> Vec<String> {
    let mut out = Vec::new();
    for candidate in [platform.codename.as_str(), "noble", "jammy"] {
        if !candidate.is_empty() && !out.iter().any(|item| item == candidate) {
            out.push(candidate.to_string());
        }
    }
    out
}

fn parse_arch_ok(arch: &str) -> bool {
    !arch.is_empty()
        && arch.len() <= 16
        && arch
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn is_codename_ok(codename: &str) -> bool {
    !codename.is_empty()
        && codename.len() <= 32
        && codename
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebEntry {
    pub filename: String,
    pub version: String,
    pub codename: String,
    pub arch: String,
}

/// 解析类似 `nginx_1.30.9-1~noble_amd64.deb` 的文件名（`nginx-dbg_*` 等其它包会被忽略）。
pub fn parse_deb_filename(filename: &str) -> Option<DebEntry> {
    let body = filename.strip_prefix("nginx_")?.strip_suffix(".deb")?;
    let (version_rev, arch) = body.rsplit_once('_')?;
    if !parse_arch_ok(arch) {
        return None;
    }
    let (raw_version, rest) = version_rev.split_once('-')?;
    let version = normalize_version(raw_version).ok()?;
    let (_, codename) = rest.rsplit_once('~')?;
    if !is_codename_ok(codename) {
        return None;
    }
    Some(DebEntry {
        filename: filename.to_string(),
        version,
        codename: codename.to_string(),
        arch: arch.to_string(),
    })
}

/// 从包目录的 HTML 索引里解析所有 `nginx_*.deb` 项（按文件名去重）。
pub fn parse_deb_index(html: &str) -> Vec<DebEntry> {
    let mut out: Vec<DebEntry> = Vec::new();
    let bytes = html.as_bytes();
    let mut from = 0usize;
    while let Some(rel) = html[from..].find("nginx_") {
        let start = from + rel;
        let boundary_ok = start == 0
            || !(bytes[start - 1].is_ascii_alphanumeric()
                || matches!(bytes[start - 1], b'_' | b'-' | b'.'));
        if !boundary_ok {
            from = start + 1;
            continue;
        }
        let Some(deb_rel) = html[start..].find(".deb") else {
            break;
        };
        let end = start + deb_rel + 4;
        let filename = &html[start..end];
        let chars_ok = filename.len() <= 220
            && filename.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'~' | b'+')
            });
        if chars_ok
            && let Some(entry) = parse_deb_filename(filename)
            && !out
                .iter()
                .any(|existing| existing.filename == entry.filename)
        {
            out.push(entry);
        }
        from = end;
    }
    out
}

fn entry_rank(entry: &DebEntry, platform: &Platform, preferred: &[String]) -> Option<usize> {
    if entry.arch != platform.arch {
        return None;
    }
    preferred
        .iter()
        .position(|codename| codename == &entry.codename)
}

/// 从索引项里挑出适用于当前平台的版本（每个版本取优先级最高的 codename），版本号降序。
pub fn versions_from_entries(entries: &[DebEntry], platform: &Platform) -> Vec<String> {
    let preferred = preferred_codenames(platform);
    let mut best: HashMap<&str, (usize, &DebEntry)> = HashMap::new();
    for entry in entries {
        let Some(rank) = entry_rank(entry, platform, &preferred) else {
            continue;
        };
        match best.get(entry.version.as_str()) {
            Some((existing_rank, _)) if *existing_rank <= rank => {}
            _ => {
                best.insert(entry.version.as_str(), (rank, entry));
            }
        }
    }
    let mut versions: Vec<String> = best.into_keys().map(str::to_string).collect();
    versions.sort_by_key(|v| std::cmp::Reverse(version_key(v)));
    versions
}

/// 在索引项里找指定版本、适用于当前平台的包文件名。
pub fn package_for_version(
    entries: &[DebEntry],
    version: &str,
    platform: &Platform,
) -> Option<String> {
    let preferred = preferred_codenames(platform);
    entries
        .iter()
        .filter(|entry| entry.version == version)
        .filter_map(|entry| entry_rank(entry, platform, &preferred).map(|rank| (rank, entry)))
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, entry)| entry.filename.clone())
}

// ── 下载与解包 ────────────────────────────────────────────────────────

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn http_client() -> Result<reqwest::Client, String> {
    // reqwest 使用 rustls-no-provider，必须保证默认加密后端已安装（幂等）。
    crate::init_crypto();
    reqwest::Client::builder()
        .user_agent(concat!("frpcert/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|err| format!("创建 HTTP 客户端失败：{}", describe_error(&err)))
}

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

fn normalize_source_list(sources: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in sources {
        let value = raw.trim().trim_end_matches('/').to_string();
        if !value.is_empty() && !out.contains(&value) {
            out.push(value);
        }
    }
    out
}

async fn fetch_index_text(client: &reqwest::Client, base: &str) -> Result<String, String> {
    let url = format!("{base}/");
    let response = client
        .get(&url)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|err| format!("请求下载源索引失败（{url}）：{}", describe_error(&err)))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!(
            "请求下载源索引失败（{url}）：HTTP {}",
            status.as_u16()
        ));
    }
    if let Some(length) = response.content_length()
        && length > 2 * 1024 * 1024
    {
        return Err("下载源索引体积异常，已中止解析".into());
    }
    let text = response
        .text()
        .await
        .map_err(|err| format!("读取下载源索引失败：{}", describe_error(&err)))?;
    if text.len() > 2 * 1024 * 1024 {
        return Err("下载源索引体积异常，已中止解析".into());
    }
    Ok(text)
}

/// 解析后的一条版本源。
#[derive(Debug, Clone)]
pub struct VersionSource {
    pub base: String,
}

pub fn resolve_source(raw: &str) -> VersionSource {
    VersionSource {
        base: raw.trim().trim_end_matches('/').to_string(),
    }
}

/// 请求下载源索引获取可用版本列表（单个源）。
pub async fn fetch_available_versions(source: &str) -> Result<Vec<String>, String> {
    let platform = current_platform()?;
    let base = source.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("下载源地址为空".into());
    }
    let client = http_client()?;
    let html = fetch_index_text(&client, base).await?;
    let entries = parse_deb_index(&html);
    let versions = versions_from_entries(&entries, &platform);
    if versions.is_empty() {
        return Err(format!(
            "下载源索引里没有适用于当前平台 {} 的 nginx 包",
            platform.label()
        ));
    }
    Ok(versions)
}

#[derive(Debug, Clone, Serialize)]
pub struct AvailableNginxVersions {
    pub versions: Vec<String>,
    pub source: String,
    /// `true`：来自下载源实时索引；`false`：回退到内置常用版本。
    pub live: bool,
    pub message: Option<String>,
}

/// 按顺序尝试多个下载源获取可用版本列表；全部失败时回退 `KNOWN_VERSIONS` 并给出原因。
pub async fn available_versions_view_sources(sources: &[String]) -> AvailableNginxVersions {
    let bases = normalize_source_list(sources);
    if bases.is_empty() {
        return AvailableNginxVersions {
            versions: KNOWN_VERSIONS.iter().map(|v| v.to_string()).collect(),
            source: String::new(),
            live: false,
            message: Some("无法获取版本列表（未配置下载源），已回退到内置常用版本".into()),
        };
    }
    let mut failures: Vec<(String, String)> = Vec::new();
    for base in &bases {
        match fetch_available_versions(base).await {
            Ok(versions) => {
                return AvailableNginxVersions {
                    versions,
                    source: base.clone(),
                    live: true,
                    message: None,
                };
            }
            Err(err) => {
                if bases.len() > 1 {
                    tracing::warn!(%base, %err, "nginx 版本列表源失败，尝试下一个");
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
    AvailableNginxVersions {
        versions: KNOWN_VERSIONS.iter().map(|v| v.to_string()).collect(),
        source: bases.first().cloned().unwrap_or_default(),
        live: false,
        message: Some(format!(
            "无法从下载源获取版本列表（{detail}），已回退到内置常用版本"
        )),
    }
}

/// 解析 ar 归档（`.deb` 外层格式），返回 (文件名, 内容切片)。
fn parse_ar_entries(bytes: &[u8]) -> Result<Vec<(String, &[u8])>, String> {
    if !bytes.starts_with(b"!<arch>\n") {
        return Err("不是有效的 .deb 包（缺少 ar 文件头）".into());
    }
    let mut entries = Vec::new();
    let mut offset = 8usize;
    while offset + 60 <= bytes.len() {
        let header = &bytes[offset..offset + 60];
        if &header[58..60] != b"`\n" {
            return Err("解析 .deb 包失败（ar 头损坏）".into());
        }
        let name = std::str::from_utf8(&header[0..16])
            .map_err(|_| "解析 .deb 包失败（文件名不是 UTF-8）".to_string())?
            .trim()
            .trim_end_matches('/')
            .to_string();
        let size_text = std::str::from_utf8(&header[48..58])
            .map_err(|_| "解析 .deb 包失败（大小字段非法）".to_string())?
            .trim();
        let size: usize = size_text
            .parse()
            .map_err(|_| format!("解析 .deb 包失败（大小字段非法：{size_text}）"))?;
        let start = offset + 60;
        let end = start
            .checked_add(size)
            .ok_or_else(|| "解析 .deb 包失败（条目过大）".to_string())?;
        if end > bytes.len() {
            return Err("解析 .deb 包失败（文件被截断）".into());
        }
        entries.push((name, &bytes[start..end]));
        offset = end + (size % 2);
    }
    Ok(entries)
}

/// 带大小上限的 `Vec<u8>` 写入器，避免异常压缩包解压后占满内存。
struct LimitedVec {
    data: Vec<u8>,
    limit: u64,
}

impl Write for LimitedVec {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.data.len() as u64 + buf.len() as u64 > self.limit {
            return Err(std::io::Error::other("解压后的内容超过体积上限"));
        }
        self.data.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn extract_tar_member(tar_bytes: &[u8], max_bytes: u64) -> Result<Vec<u8>, String> {
    let mut archive = tar::Archive::new(Cursor::new(tar_bytes));
    let entries = archive
        .entries()
        .map_err(|err| format!("解析 .deb 内 tar 失败：{err}"))?;
    for entry in entries {
        let mut entry = entry.map_err(|err| format!("解析 tar 条目失败：{err}"))?;
        let path = entry
            .path()
            .map_err(|err| format!("读取 tar 条目路径失败：{err}"))?
            .into_owned();
        let text = path.to_string_lossy().replace('\\', "/");
        let normalized = text.trim_start_matches("./");
        if !(normalized == "usr/sbin/nginx" || normalized.ends_with("/usr/sbin/nginx")) {
            continue;
        }
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let declared = entry.header().size().unwrap_or(0);
        if declared > max_bytes {
            return Err("包里的 nginx 可执行文件体积异常，已中止安装".into());
        }
        let mut buffer = Vec::with_capacity(declared as usize);
        entry
            .by_ref()
            .take(max_bytes + 1)
            .read_to_end(&mut buffer)
            .map_err(|err| format!("读取包里的 nginx 失败：{err}"))?;
        if buffer.len() as u64 > max_bytes {
            return Err("解包后的 nginx 体积异常，已中止安装".into());
        }
        if buffer.is_empty() {
            return Err("包里的 nginx 可执行文件为空".into());
        }
        return Ok(buffer);
    }
    Err("包里没有找到 usr/sbin/nginx".into())
}

/// 从 `.deb` 包字节里提取 `usr/sbin/nginx` 可执行文件内容（支持 `data.tar.zst` / `.xz` / `.gz` / `.tar`）。
pub fn extract_nginx_from_deb(bytes: &[u8], max_bytes: u64) -> Result<Vec<u8>, String> {
    let entries = parse_ar_entries(bytes)?;
    let Some((name, data)) = entries.iter().find(|(name, _)| {
        name == "data.tar.zst"
            || name == "data.tar.xz"
            || name == "data.tar.gz"
            || name == "data.tar"
    }) else {
        return Err("不是有效的 nginx .deb 包（缺少 data.tar）".into());
    };
    let tar_bytes: Vec<u8> = if name.ends_with(".zst") {
        // Ubuntu 26.04 等新版 dpkg 默认用 zstd 压缩 data.tar；用纯 Rust 解码器避免依赖系统 zstd
        let mut decoder = ruzstd::decoding::StreamingDecoder::new(Cursor::new(*data))
            .map_err(|err| format!("解压 .deb 里的 data.tar.zst 失败：{err}"))?
            .take(MAX_UNPACKED_BYTES + 1);
        let mut out = Vec::new();
        decoder
            .read_to_end(&mut out)
            .map_err(|err| format!("解压 .deb 里的 data.tar.zst 失败：{err}"))?;
        if out.len() as u64 > MAX_UNPACKED_BYTES {
            return Err("解压后的 data.tar 体积异常，已中止安装".into());
        }
        out
    } else if name.ends_with(".xz") {
        let mut out = LimitedVec {
            data: Vec::new(),
            limit: MAX_UNPACKED_BYTES,
        };
        lzma_rs::xz_decompress(&mut Cursor::new(*data), &mut out)
            .map_err(|err| format!("解压 .deb 里的 data.tar.xz 失败：{err}"))?;
        out.data
    } else if name.ends_with(".gz") {
        let mut decoder = GzDecoder::new(Cursor::new(*data)).take(MAX_UNPACKED_BYTES + 1);
        let mut out = Vec::new();
        decoder
            .read_to_end(&mut out)
            .map_err(|err| format!("解压 .deb 里的 data.tar.gz 失败：{err}"))?;
        if out.len() as u64 > MAX_UNPACKED_BYTES {
            return Err("解压后的 data.tar 体积异常，已中止安装".into());
        }
        out
    } else {
        (*data).to_vec()
    };
    extract_tar_member(&tar_bytes, max_bytes)
}

fn write_executable(path: &Path, bytes: &[u8]) -> Result<(), String> {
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

/// 安装下载好的二进制为托管版本：写临时文件 → `nginx -v` 校验版本 → 原子替换。
pub fn install_binary(data_dir: &Path, version: &str, binary: &[u8]) -> Result<PathBuf, String> {
    let version = normalize_version(version)?;
    let dir = managed_dir(data_dir, &version);
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("创建版本目录 {} 失败：{err}", dir.display()))?;
    let temp = dir.join(format!(".nginx.tmp-{}", std::process::id()));
    if let Err(err) = write_executable(&temp, binary) {
        let _ = std::fs::remove_file(&temp);
        return Err(err);
    }
    let detected = detect_version(&temp);
    let check = match detected {
        Some(found) if found == version => Ok(()),
        Some(found) => Err(format!(
            "下载的 nginx 报告版本 {found}，与期望的 {version} 不一致，已放弃安装"
        )),
        None => Err(
            "新下载的 nginx 无法执行（-v 失败，可能缺少运行库或平台不匹配），已放弃安装"
                .to_string(),
        ),
    };
    if let Err(reason) = check {
        let _ = std::fs::remove_file(&temp);
        return Err(reason);
    }
    let final_path = managed_bin(data_dir, &version);
    if let Err(err) = std::fs::rename(&temp, &final_path) {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("安装 nginx {version} 失败：{err}"));
    }
    Ok(final_path)
}

/// 删除一个托管版本目录。
pub fn remove_version(data_dir: &Path, version: &str) -> Result<(), String> {
    let version = normalize_version(version)?;
    let dir = managed_dir(data_dir, &version);
    if !dir.is_dir() {
        return Err(format!("nginx {version} 未安装"));
    }
    std::fs::remove_dir_all(&dir).map_err(|err| format!("删除 nginx {version} 失败：{err}"))
}

async fn download_bytes(
    client: &reqwest::Client,
    url: &str,
    limit: u64,
) -> Result<Vec<u8>, String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|err| format!("下载失败（{url}）：{}", describe_error(&err)))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("下载失败（{url}）：HTTP {}", status.as_u16()));
    }
    if let Some(length) = response.content_length()
        && length > limit
    {
        return Err(format!("下载内容过大（{length} 字节），已中止下载"));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|err| format!("读取下载内容失败：{}", describe_error(&err)))?;
    if bytes.len() as u64 > limit {
        return Err("下载内容过大，已中止下载".into());
    }
    Ok(bytes.to_vec())
}

async fn download_from_source(
    data_dir: &Path,
    version: &str,
    base: &str,
    platform: &Platform,
) -> Result<PathBuf, String> {
    let client = http_client()?;
    let index_result = fetch_index_text(&client, base).await;
    let mut filenames: Vec<String> = Vec::new();
    let mut index_error: Option<String> = None;
    match index_result {
        Ok(html) => {
            let entries = parse_deb_index(&html);
            if let Some(filename) = package_for_version(&entries, version, platform) {
                filenames.push(filename);
            } else {
                return Err(format!(
                    "下载源索引里没有 nginx {version} 适用于 {} 的包（版本号可能不存在）",
                    platform.label()
                ));
            }
        }
        Err(err) => {
            index_error = Some(err);
            // 索引不可用时按标准命名尝试直接下载。
            for codename in preferred_codenames(platform) {
                filenames.push(format!(
                    "nginx_{version}-1~{codename}_{}.deb",
                    platform.arch
                ));
            }
        }
    }
    let mut last_error = String::new();
    for filename in filenames {
        let url = format!("{base}/{filename}");
        let bytes = match download_bytes(&client, &url, MAX_DEB_BYTES).await {
            Ok(bytes) => bytes,
            Err(err) => {
                last_error = err;
                continue;
            }
        };
        let binary = extract_nginx_from_deb(&bytes, MAX_BINARY_BYTES)
            .map_err(|err| format!("解析 {filename} 失败：{err}"))?;
        return install_binary(data_dir, version, &binary);
    }
    if let Some(index_error) = index_error {
        return Err(format!(
            "{index_error}；按标准包名直接下载也失败：{last_error}"
        ));
    }
    Err(if last_error.is_empty() {
        format!("下载 nginx {version} 失败")
    } else {
        last_error
    })
}

/// 按顺序尝试多个下载源下载并安装指定 nginx 版本；全部失败时返回汇总原因。
pub async fn download_and_install_from_sources(
    data_dir: &Path,
    version: &str,
    base_urls: &[String],
) -> Result<PathBuf, String> {
    let version = normalize_version(version)?;
    let platform = current_platform()?;
    let sources = normalize_source_list(base_urls);
    if sources.is_empty() {
        return Err("下载源地址为空".into());
    }
    let mut failures: Vec<(String, String)> = Vec::new();
    for base in &sources {
        match download_from_source(data_dir, &version, base, &platform).await {
            Ok(path) => return Ok(path),
            Err(err) => {
                if sources.len() > 1 {
                    tracing::warn!(%base, %err, "nginx 下载源失败，尝试下一个");
                }
                failures.push((base.clone(), err));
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

// ── 给界面的版本视图 ──────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct NginxVersionEntry {
    pub version: String,
    pub path: String,
    pub installed: bool,
    pub detected: Option<String>,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct NginxVersionsView {
    /// 当前选中的托管版本；空字符串表示使用系统 nginx。
    pub active: String,
    /// 实际生效的可执行文件路径。
    pub effective_bin: String,
    pub effective_version: Option<String>,
    /// 系统自带 nginx。
    pub system_bin: String,
    pub system_installed: bool,
    pub system_version: Option<String>,
    pub versions: Vec<NginxVersionEntry>,
    pub known_versions: Vec<String>,
    pub platform: String,
    pub download_base: String,
    pub download_bases: Vec<String>,
    pub default_download_base: String,
    pub download_supported: bool,
}

pub fn build_view(
    config: &Config,
    selected: &str,
    download_bases: &[String],
    platform: Result<Platform, String>,
) -> NginxVersionsView {
    let selected = normalize_version(selected).unwrap_or_default();
    let bases: Vec<String> = if download_bases.is_empty() {
        vec![DEFAULT_NGINX_DOWNLOAD_BASE.to_string()]
    } else {
        download_bases.to_vec()
    };
    let system_bin = default_nginx_bin();
    let system_installed = system_bin.is_file();
    let system_version = system_installed
        .then(|| detect_version(&system_bin))
        .flatten();

    let installed = installed_versions(&config.data_dir);
    let mut versions = Vec::with_capacity(installed.len() + 1);
    for version in &installed {
        versions.push(NginxVersionEntry {
            version: version.clone(),
            path: managed_bin(&config.data_dir, version).display().to_string(),
            installed: true,
            detected: Some(version.clone()),
            active: selected == *version,
        });
    }
    if !selected.is_empty() && !installed.iter().any(|v| v == &selected) {
        versions.push(NginxVersionEntry {
            version: selected.clone(),
            path: managed_bin(&config.data_dir, &selected)
                .display()
                .to_string(),
            installed: false,
            detected: None,
            active: true,
        });
    }
    let effective_bin = resolve_bin(config, &selected);
    let effective_version = effective_bin
        .is_file()
        .then(|| detect_version(&effective_bin))
        .flatten();
    let (platform_label, download_supported) = match &platform {
        Ok(p) => (p.label(), true),
        Err(_) => (
            format!("{}_{}", std::env::consts::OS, std::env::consts::ARCH),
            false,
        ),
    };
    NginxVersionsView {
        active: selected,
        effective_bin: effective_bin.display().to_string(),
        effective_version,
        system_bin: system_bin.display().to_string(),
        system_installed,
        system_version,
        versions,
        known_versions: KNOWN_VERSIONS.iter().map(|v| v.to_string()).collect(),
        platform: platform_label,
        download_base: bases.first().cloned().unwrap_or_default(),
        download_bases: bases,
        default_download_base: DEFAULT_NGINX_DOWNLOAD_BASE.to_string(),
        download_supported,
    }
}

/// 读取设置（选中版本 + 下载源）并构建版本视图（供 API 使用）。
pub async fn versions_view(config: &Config, db: &Db) -> Result<NginxVersionsView, String> {
    let settings = settings::Settings::load(db, config)
        .await
        .map_err(|err| format!("读取 nginx 版本设置失败：{err}"))?;
    let selected = settings.nginx_version;
    let download_bases = settings.nginx_download_bases;
    let config = config.clone();
    let platform = current_platform();
    tokio::task::spawn_blocking(move || build_view(&config, &selected, &download_bases, platform))
        .await
        .map_err(|err| format!("构建 nginx 版本视图失败：{err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_version_accepts_semver_and_rejects_traversal() {
        assert_eq!(normalize_version("1.30.9").unwrap(), "1.30.9");
        assert_eq!(normalize_version(" v1.30.9 ").unwrap(), "1.30.9");
        assert_eq!(normalize_version("1.30.09").unwrap(), "1.30.9");
        for bad in [
            "",
            "system",
            "1.30",
            "1.30.9.1",
            "1.30.",
            ".30.9",
            "../etc",
            "1.30.9-rc1",
            "a.b.c",
            "1.30.9/x",
        ] {
            assert!(normalize_version(bad).is_err(), "应拒绝 {bad:?}");
        }
    }

    #[test]
    fn parses_deb_index_and_selects_platform_versions() {
        let html = r#"<html><body><pre>
<a href="../">../</a>
<a href="nginx-dbg_1.30.9-1~noble_amd64.deb">nginx-dbg_1.30.9-1~noble_amd64.deb</a>
<a href="nginx_1.30.9-1~noble_amd64.deb">nginx_1.30.9-1~noble_amd64.deb</a>
<a href="nginx_1.30.9-1~resolute_amd64.deb">nginx_1.30.9-1~resolute_amd64.deb</a>
<a href="nginx_1.30.9-1~resolute_arm64.deb">nginx_1.30.9-1~resolute_arm64.deb</a>
<a href="nginx_1.30.8-1~jammy_amd64.deb">nginx_1.30.8-1~jammy_amd64.deb</a>
<a href="nginx_1.30.7-1~precise_i386.deb">nginx_1.30.7-1~precise_i386.deb</a>
<a href="nginx_0.8.0-1~precise_amd64.deb">nginx_0.8.0-1~precise_amd64.deb</a>
</pre></body></html>"#;
        let entries = parse_deb_index(html);
        assert_eq!(entries.len(), 6, "{entries:?}");
        let resolute = Platform {
            codename: "resolute".into(),
            arch: "amd64".into(),
        };
        assert_eq!(
            versions_from_entries(&entries, &resolute),
            vec!["1.30.9".to_string(), "1.30.8".to_string()]
        );
        assert_eq!(
            package_for_version(&entries, "1.30.9", &resolute).as_deref(),
            Some("nginx_1.30.9-1~resolute_amd64.deb")
        );
        // noble 平台优先 noble 的包，没有 noble 时回退 jammy
        let noble = Platform {
            codename: "noble".into(),
            arch: "amd64".into(),
        };
        assert_eq!(
            versions_from_entries(&entries, &noble),
            vec!["1.30.9".to_string(), "1.30.8".to_string()]
        );
        assert_eq!(
            package_for_version(&entries, "1.30.9", &noble).as_deref(),
            Some("nginx_1.30.9-1~noble_amd64.deb")
        );
        assert_eq!(
            package_for_version(&entries, "1.30.8", &noble).as_deref(),
            Some("nginx_1.30.8-1~jammy_amd64.deb")
        );
        assert!(
            package_for_version(
                &entries,
                "1.30.9",
                &Platform {
                    codename: "resolute".into(),
                    arch: "arm64".into(),
                }
            )
            .is_some()
        );
        assert!(package_for_version(&entries, "9.9.9", &resolute).is_none());
    }

    fn make_ar(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::from(&b"!<arch>\n"[..]);
        for (name, data) in entries {
            let mut header = [b' '; 60];
            let name_bytes = format!("{name}/");
            header[..name_bytes.len()].copy_from_slice(name_bytes.as_bytes());
            let size = format!("{}", data.len());
            header[48..48 + size.len()].copy_from_slice(size.as_bytes());
            header[58] = b'`';
            header[59] = b'\n';
            out.extend_from_slice(&header);
            out.extend_from_slice(data);
            if data.len() % 2 == 1 {
                out.push(b'\n');
            }
        }
        out
    }

    fn make_tar_with_file(path: &str, content: &[u8]) -> Vec<u8> {
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        let mut out = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut out);
            builder
                .append_data(&mut header, path, Cursor::new(content))
                .unwrap();
            builder.finish().unwrap();
        }
        out
    }

    #[test]
    fn extracts_nginx_from_deb_ar_with_gzip_or_plain_tar() {
        // tar.gz 形式（测试环境不依赖外部 xz 工具；真实 nginx.org 包走 xz 分支）
        let binary = b"fake-nginx-binary".to_vec();
        let tar_bytes = make_tar_with_file("./usr/sbin/nginx", &binary);
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&tar_bytes).unwrap();
        let gz = encoder.finish().unwrap();
        let deb = make_ar(&[
            ("debian-binary", b"2.0\n"),
            ("control.tar.gz", b"control"),
            ("data.tar.gz", &gz),
        ]);
        let extracted = extract_nginx_from_deb(&deb, MAX_BINARY_BYTES).unwrap();
        assert_eq!(extracted, binary);

        // 明文 data.tar 也支持
        let deb_plain = make_ar(&[("debian-binary", b"2.0\n"), ("data.tar", &tar_bytes)]);
        let extracted = extract_nginx_from_deb(&deb_plain, MAX_BINARY_BYTES).unwrap();
        assert_eq!(extracted, binary);

        // Ubuntu 26.04 的包使用 data.tar.zst（真实 nginx.org 1.30.9 包即如此）
        let zst_fixture = include_bytes!("../tests/fixtures/nginx-data.tar.zst");
        let deb_zst = make_ar(&[
            ("debian-binary", b"2.0\n"),
            ("control.tar.zst", b"control"),
            ("data.tar.zst", zst_fixture),
        ]);
        let extracted = extract_nginx_from_deb(&deb_zst, MAX_BINARY_BYTES).unwrap();
        assert_eq!(extracted, b"fake-nginx-zstd");
    }

    #[test]
    fn rejects_invalid_deb_and_missing_binary() {
        assert!(extract_nginx_from_deb(b"not-a-deb", MAX_BINARY_BYTES).is_err());
        let tar_bytes = make_tar_with_file("./usr/share/doc/readme", b"hello");
        let deb = make_ar(&[("data.tar", &tar_bytes)]);
        let err = extract_nginx_from_deb(&deb, MAX_BINARY_BYTES).unwrap_err();
        assert!(err.contains("没有找到 usr/sbin/nginx"), "{err}");
    }

    #[cfg(unix)]
    #[test]
    fn install_binary_verifies_reported_version() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path();
        let script = b"#!/bin/sh\nif [ \"$1\" = \"-v\" ]; then echo \"nginx version: nginx/1.30.9\" >&2; exit 0; fi\nexit 0\n";
        let path = install_binary(data_dir, "1.30.9", script).unwrap();
        assert!(path.is_file());
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
        assert_eq!(installed_versions(data_dir), vec!["1.30.9".to_string()]);
        assert_eq!(detect_version(&path).as_deref(), Some("1.30.9"));

        // 版本不一致拒绝安装并清理目录
        let err = install_binary(data_dir, "1.31.0", script).unwrap_err();
        assert!(err.contains("不一致"), "{err}");
        assert!(!managed_dir(data_dir, "1.31.0").join("nginx").exists());

        remove_version(data_dir, "1.30.9").unwrap();
        assert!(installed_versions(data_dir).is_empty());
        assert!(remove_version(data_dir, "1.30.9").is_err());
    }

    #[test]
    fn view_marks_active_selection_and_system_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let config = crate::config::Config::from_lookup(|key| match key {
            "DATA_DIR" => Some(dir.path().display().to_string()),
            "ADMIN_USER" => Some("admin".to_string()),
            "ADMIN_PASSWORD" => Some("password".to_string()),
            "SESSION_SECRET" => Some("0123456789abcdef0123456789abcdef".to_string()),
            _ => None,
        })
        .unwrap();
        let platform = Ok(Platform {
            codename: "resolute".into(),
            arch: "amd64".into(),
        });
        let view = build_view(&config, "", &[], platform.clone());
        assert_eq!(view.active, "");
        assert!(view.download_supported);
        assert_eq!(view.platform, "resolute-amd64");
        assert_eq!(view.download_bases[0], DEFAULT_NGINX_DOWNLOAD_BASE);
        assert_eq!(view.default_download_base, DEFAULT_NGINX_DOWNLOAD_BASE);
        let view = build_view(&config, "1.30.9", &[], platform);
        assert_eq!(view.active, "1.30.9");
        assert_eq!(view.versions.len(), 1);
        assert!(!view.versions[0].installed);
        assert!(view.versions[0].active);
        assert!(view.effective_bin.ends_with("nginx/versions/1.30.9/nginx"));
    }
}
