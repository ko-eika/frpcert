//! 证书文件读写：原子落盘、PEM 拆分、x509 元信息解析。
//!
//! 写入策略：先在同目录写临时文件并 fsync，再 `rename` 覆盖正式文件；
//! 任何一步失败都不会破坏已有的旧证书。

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use chrono::{DateTime, SecondsFormat, Utc};
use uuid::Uuid;
use x509_parser::extensions::GeneralName;
use x509_parser::pem::Pem;

use super::CertError;

/// 自定义上传证书 PEM 体积上限。
pub const MAX_CERT_PEM_BYTES: usize = 256 * 1024;
/// 自定义上传私钥 PEM 体积上限。
pub const MAX_KEY_PEM_BYTES: usize = 64 * 1024;

/// `out_dir` 下的四个证书文件。
#[derive(Debug, Clone)]
pub struct CertFiles {
    pub fullchain: PathBuf,
    pub privkey: PathBuf,
    pub cert: PathBuf,
    pub chain: PathBuf,
}

/// 证书元信息（不含私钥）。
#[derive(Debug, Clone)]
pub struct CertMeta {
    pub subject: String,
    pub issuer: String,
    pub not_before: DateTime<Utc>,
    pub not_after: DateTime<Utc>,
    pub serial: String,
    pub sans: Vec<String>,
}

/// 把 ACME 返回的证书链（PEM）和私钥（PEM）原子写入 `out_dir`。
///
/// - `fullchain.pem`：原样写入（叶子证书 + 中间证书）
/// - `cert.pem`：叶子证书
/// - `chain.pem`：中间证书
/// - `privkey.pem`：私钥，权限 0600
pub fn write_cert_files(out_dir: &Path, chain_pem: &str, key_pem: &str) -> io::Result<CertFiles> {
    let blocks = pem_blocks(chain_pem, "CERTIFICATE");
    let Some((leaf, chain)) = blocks.split_first() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ACME 返回的证书链为空",
        ));
    };
    if !key_pem.contains("PRIVATE KEY") {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "私钥内容不合法"));
    }

    ensure_private_dir(out_dir)?;
    let files = CertFiles {
        fullchain: out_dir.join("fullchain.pem"),
        privkey: out_dir.join("privkey.pem"),
        cert: out_dir.join("cert.pem"),
        chain: out_dir.join("chain.pem"),
    };
    let staged = [
        (
            files.fullchain.clone(),
            chain_pem.as_bytes().to_vec(),
            0o644,
        ),
        (files.cert.clone(), leaf.as_bytes().to_vec(), 0o644),
        (files.chain.clone(), chain.concat().into_bytes(), 0o644),
        (files.privkey.clone(), key_pem.as_bytes().to_vec(), 0o600),
    ];

    // 先把所有临时文件写好，再逐个 rename，避免中途失败留下半新半旧的证书。
    let mut temps: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(staged.len());
    for (path, content, mode) in &staged {
        let tmp = temp_path(path);
        if let Err(err) = write_temp(&tmp, content, *mode) {
            remove_temps(&temps);
            return Err(err);
        }
        temps.push((path.clone(), tmp));
    }
    for (path, tmp) in &temps {
        if let Err(err) = fs::rename(tmp, path) {
            remove_temps(&temps);
            return Err(err);
        }
    }
    Ok(files)
}

/// 原子写入一个 0600 的敏感文件（如 ACME 账户文件），必要时创建父目录。
pub fn write_private_file(path: &Path, content: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    let tmp = temp_path(path);
    write_temp(&tmp, content, 0o600)?;
    fs::rename(&tmp, path)
}

/// 解析证书链里的叶子证书，得到展示用的元信息。
pub fn parse_leaf_cert(chain_pem: &str) -> Result<CertMeta, CertError> {
    let pem = Pem::iter_from_buffer(chain_pem.as_bytes())
        .next()
        .ok_or_else(|| CertError::Other("证书链为空".into()))?
        .map_err(|err| CertError::Other(format!("解析 PEM 失败：{err:?}")))?;
    let cert = pem
        .parse_x509()
        .map_err(|err| CertError::Other(format!("解析证书失败：{err:?}")))?;
    let validity = cert.validity();
    let sans = match cert.subject_alternative_name() {
        Ok(Some(san)) => san
            .value
            .general_names
            .iter()
            .filter_map(|name| match name {
                GeneralName::DNSName(dns) => Some((*dns).to_string()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    Ok(CertMeta {
        subject: cert.subject().to_string(),
        issuer: cert.issuer().to_string(),
        not_before: from_unix(validity.not_before.timestamp())?,
        not_after: from_unix(validity.not_after.timestamp())?,
        serial: cert.raw_serial_as_string(),
        sans,
    })
}

/// 剩余天数（向下取整；已过期时为负数）。
pub fn days_left(not_after: DateTime<Utc>, now: DateTime<Utc>) -> i64 {
    (not_after - now).num_days()
}

/// 自定义上传并校验通过的证书（规范化后的 PEM 与元信息）。
#[derive(Debug, Clone)]
pub struct UploadedCert {
    /// 规范化后的证书链：叶子证书在前，可含中间证书。
    pub chain_pem: String,
    /// 规范化后的私钥 PEM（PKCS#8 / PKCS#1 / SEC1）。
    pub key_pem: String,
    pub meta: CertMeta,
}

/// 证书名（SAN）是否覆盖期望的域名；支持单级泛域名 `*.example.com`。
pub fn san_covers(cert_name: &str, expected: &str) -> bool {
    let cert_name = cert_name.trim().trim_end_matches('.').to_ascii_lowercase();
    let expected = expected.trim().trim_end_matches('.').to_ascii_lowercase();
    if cert_name == expected {
        return true;
    }
    let Some(suffix) = cert_name.strip_prefix("*.") else {
        return false;
    };
    // 泛域名只匹配同一级子域：www.example.com 匹配 *.example.com；example.com / a.b.example.com 不匹配。
    expected
        .split_once('.')
        .is_some_and(|(label, rest)| !label.is_empty() && rest == suffix)
}

fn decode_pem_body(block: &str) -> Result<Vec<u8>, CertError> {
    let body: String = block
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("-----"))
        .collect::<Vec<_>>()
        .join("");
    BASE64
        .decode(body.as_bytes())
        .map_err(|_| CertError::Other("PEM 内容不是合法的 base64".into()))
}

fn leaf_spki_der(chain_pem: &str) -> Result<Vec<u8>, CertError> {
    let pem = Pem::iter_from_buffer(chain_pem.as_bytes())
        .next()
        .ok_or_else(|| CertError::Other("证书链为空".into()))?
        .map_err(|err| CertError::Other(format!("解析 PEM 失败：{err:?}")))?;
    let cert = pem
        .parse_x509()
        .map_err(|err| CertError::Other(format!("解析证书失败：{err:?}")))?;
    Ok(cert.public_key().raw.to_vec())
}

/// 读取一个 DER TLV，返回 `(tag, value, 剩余字节)`。只支持定长编码。
fn der_tlv(input: &[u8]) -> Result<(u8, &[u8], &[u8]), CertError> {
    let bad = || CertError::Other("密钥 DER 结构不合法".into());
    let (&tag, rest) = input.split_first().ok_or_else(bad)?;
    let (&len_byte, rest) = rest.split_first().ok_or_else(bad)?;
    let (len, rest) = if len_byte & 0x80 == 0 {
        (len_byte as usize, rest)
    } else {
        let count = (len_byte & 0x7f) as usize;
        if count == 0 || count > 4 || rest.len() < count {
            return Err(bad());
        }
        let mut len = 0usize;
        for byte in &rest[..count] {
            len = (len << 8) | usize::from(*byte);
        }
        (len, &rest[count..])
    };
    if rest.len() < len {
        return Err(bad());
    }
    Ok((tag, &rest[..len], &rest[len..]))
}

/// 读取一个期望标签的 DER TLV，返回 `(value, 剩余字节)`。
fn der_expect(input: &[u8], tag: u8) -> Result<(&[u8], &[u8]), CertError> {
    let (got, value, rest) = der_tlv(input)?;
    if got != tag {
        return Err(CertError::Other(format!(
            "密钥 DER 结构不符合预期（期望标签 0x{tag:02x}，实际 0x{got:02x}）"
        )));
    }
    Ok((value, rest))
}

/// 去掉 INTEGER 编码可能带的前导 0x00，便于比较模数。
fn strip_leading_zeros(bytes: &[u8]) -> &[u8] {
    let start = bytes.iter().take_while(|b| **b == 0).count();
    &bytes[start.min(bytes.len())..]
}

/// BIT STRING 的内容（去掉首字节的「未使用位数」）。
fn bit_string_bytes(value: &[u8]) -> Result<&[u8], CertError> {
    value
        .split_first()
        .map(|(_unused, bits)| bits)
        .ok_or_else(|| CertError::Other("密钥 BIT STRING 为空".into()))
}

/// SubjectPublicKeyInfo 里的公钥 BIT STRING 内容。
fn spki_public_bits(spki: &[u8]) -> Result<Vec<u8>, CertError> {
    let (seq, _) = der_expect(spki, 0x30)?;
    let (_algorithm, rest) = der_expect(seq, 0x30)?;
    let (bits, _) = der_expect(rest, 0x03)?;
    Ok(bit_string_bytes(bits)?.to_vec())
}

/// 证书 SPKI 中 RSA 公钥的模数。
fn rsa_modulus_from_spki(spki: &[u8]) -> Result<Vec<u8>, CertError> {
    let public = spki_public_bits(spki)?;
    let (seq, _) = der_expect(&public, 0x30)?;
    let (modulus, _) = der_expect(seq, 0x02)?;
    Ok(strip_leading_zeros(modulus).to_vec())
}

/// PKCS#1（`RSA PRIVATE KEY`）私钥的模数。
fn rsa_modulus_from_pkcs1(der: &[u8]) -> Result<Vec<u8>, CertError> {
    let (seq, _) = der_expect(der, 0x30)?;
    let (_version, rest) = der_expect(seq, 0x02)?;
    let (modulus, _) = der_expect(rest, 0x02)?;
    Ok(strip_leading_zeros(modulus).to_vec())
}

/// SEC1（`EC PRIVATE KEY`）私钥里 `[1]` 公钥字段中的公钥点。
fn ec_point_from_sec1(der: &[u8]) -> Result<Vec<u8>, CertError> {
    let (seq, _) = der_expect(der, 0x30)?;
    let mut rest = seq;
    while !rest.is_empty() {
        let (tag, value, next) = der_tlv(rest)?;
        if tag == 0xA1 {
            let (bits, _) = der_expect(value, 0x03)?;
            return Ok(bit_string_bytes(bits)?.to_vec());
        }
        rest = next;
    }
    Err(CertError::Other(
        "SEC1（EC PRIVATE KEY）私钥缺少公钥字段，无法核对是否与证书匹配；\
         请用 `openssl pkcs8 -topk8 -nocrypt` 转换为 PKCS#8 后再上传"
            .into(),
    ))
}

/// 校验并规范化「自定义上传」的证书链与私钥。
///
/// 校验项：PEM 结构 / base64、叶子证书可解析、未过期、SAN 覆盖 `expected_names`
/// （支持 `*.example.com` 泛域名），并核对私钥与证书公钥是否匹配
/// （PKCS#8 / PKCS#1 / SEC1 三种私钥格式都校验）。
pub fn prepare_uploaded_cert(
    cert_pem: &str,
    key_pem: &str,
    expected_names: &[String],
    now: DateTime<Utc>,
) -> Result<UploadedCert, CertError> {
    let cert_pem = cert_pem.trim();
    let key_pem = key_pem.trim();
    if cert_pem.is_empty() {
        return Err(CertError::Other("证书内容不能为空".into()));
    }
    if key_pem.is_empty() {
        return Err(CertError::Other("私钥内容不能为空".into()));
    }
    if cert_pem.len() > MAX_CERT_PEM_BYTES {
        return Err(CertError::Other(format!(
            "证书内容过大（{} 字节，上限 {MAX_CERT_PEM_BYTES} 字节）",
            cert_pem.len()
        )));
    }
    if key_pem.len() > MAX_KEY_PEM_BYTES {
        return Err(CertError::Other(format!(
            "私钥内容过大（{} 字节，上限 {MAX_KEY_PEM_BYTES} 字节）",
            key_pem.len()
        )));
    }

    let cert_blocks = pem_blocks(cert_pem, "CERTIFICATE");
    if cert_blocks.is_empty() {
        return Err(CertError::Other(
            "证书内容不是 PEM 格式（缺少 CERTIFICATE 块）".into(),
        ));
    }
    for block in &cert_blocks {
        decode_pem_body(block)
            .map_err(|_| CertError::Other("证书 PEM 内容不是合法的 base64".into()))?;
    }
    let chain_pem = cert_blocks.concat();
    let meta = parse_leaf_cert(&chain_pem)?;
    if meta.not_after <= now {
        return Err(CertError::Other(format!(
            "证书已过期（到期时间 {}）",
            meta.not_after.to_rfc3339_opts(SecondsFormat::Secs, true)
        )));
    }

    if !expected_names.is_empty() {
        let missing: Vec<&str> = expected_names
            .iter()
            .filter(|name| !meta.sans.iter().any(|san| san_covers(san, name)))
            .map(String::as_str)
            .collect();
        if !missing.is_empty() {
            let have = if meta.sans.is_empty() {
                "无".to_string()
            } else {
                meta.sans.join(", ")
            };
            return Err(CertError::Other(format!(
                "证书 SAN 未覆盖：{}（第一张证书 SAN：{have}；证书链第一张应为叶子证书）",
                missing.join(", ")
            )));
        }
    }

    let key_label = ["PRIVATE KEY", "RSA PRIVATE KEY", "EC PRIVATE KEY"]
        .iter()
        .copied()
        .find(|label| key_pem.contains(&format!("-----BEGIN {label}-----")));
    let Some(label) = key_label else {
        return Err(CertError::Other(
            "私钥内容不是 PEM 格式（缺少 PRIVATE KEY 块）".into(),
        ));
    };
    let key_blocks = pem_blocks(key_pem, label);
    let key_block = key_blocks
        .first()
        .ok_or_else(|| CertError::Other("私钥 PEM 块不完整".into()))?;
    let key_der = decode_pem_body(key_block)
        .map_err(|_| CertError::Other("私钥 PEM 内容不是合法的 base64".into()))?;
    let cert_spki = leaf_spki_der(&chain_pem)?;
    let mismatch = || CertError::Other("证书与私钥不匹配".into());

    match label {
        // PKCS#8：交给 rcgen 导出公钥后与证书 SPKI 整体比对。
        "PRIVATE KEY" => {
            let key_pair = rcgen::KeyPair::from_pem(key_block)
                .map_err(|err| CertError::Other(format!("无法解析私钥（需 PKCS#8 PEM）：{err}")))?;
            let pem = key_pair.public_key_pem();
            let public_block = pem_blocks(&pem, "PUBLIC KEY")
                .into_iter()
                .next()
                .ok_or_else(|| CertError::Other("无法导出私钥对应的公钥".into()))?;
            if decode_pem_body(&public_block)? != cert_spki {
                return Err(mismatch());
            }
        }
        // PKCS#1（RSA PRIVATE KEY）：比对模数。
        "RSA PRIVATE KEY" => {
            let key_modulus = rsa_modulus_from_pkcs1(&key_der)?;
            let cert_modulus = rsa_modulus_from_spki(&cert_spki)
                .map_err(|_| CertError::Other("证书公钥不是 RSA，无法与 RSA 私钥匹配".into()))?;
            if key_modulus != cert_modulus {
                return Err(mismatch());
            }
        }
        // SEC1（EC PRIVATE KEY）：比对内嵌的公钥点。
        "EC PRIVATE KEY" => {
            let key_point = ec_point_from_sec1(&key_der)?;
            let cert_point = spki_public_bits(&cert_spki)
                .map_err(|_| CertError::Other("无法读取证书公钥，无法与 EC 私钥匹配".into()))?;
            if key_point != cert_point {
                return Err(mismatch());
            }
        }
        _ => unreachable!("key_label 只包含三种已处理的标签"),
    }

    Ok(UploadedCert {
        chain_pem,
        key_pem: key_block.clone(),
        meta,
    })
}

/// 按行切出指定标签的 PEM 块，保留原始文本。
pub fn pem_blocks(pem: &str, label: &str) -> Vec<String> {
    let begin = format!("-----BEGIN {label}-----");
    let end = format!("-----END {label}-----");
    let mut blocks = Vec::new();
    let mut current: Option<Vec<&str>> = None;
    for line in pem.lines() {
        let line = line.trim();
        if line == begin {
            current = Some(vec![line]);
        } else if line == end {
            if let Some(mut block) = current.take() {
                block.push(line);
                block.push("");
                blocks.push(block.join("\n"));
            }
        } else if let Some(block) = current.as_mut()
            && !line.is_empty()
        {
            block.push(line);
        }
    }
    blocks
}

fn from_unix(timestamp: i64) -> Result<DateTime<Utc>, CertError> {
    DateTime::from_timestamp(timestamp, 0)
        .ok_or_else(|| CertError::Other(format!("证书时间戳越界：{timestamp}")))
}

fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!(".{name}.tmp-{}", Uuid::new_v4()))
}

fn write_temp(path: &Path, content: &[u8], mode: u32) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    let mut file = options.open(path)?;
    file.write_all(content)?;
    file.sync_all()
}

fn remove_temps(temps: &[(PathBuf, PathBuf)]) {
    for (_, tmp) in temps {
        let _ = fs::remove_file(tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{CertificateParams, KeyPair};

    fn self_signed(names: Vec<String>) -> String {
        let key = KeyPair::generate().unwrap();
        let params = CertificateParams::new(names).unwrap();
        params.self_signed(&key).unwrap().pem()
    }

    #[test]
    fn pem_blocks_splits_chain() {
        let a = self_signed(vec!["a.example.com".into()]);
        let b = self_signed(vec!["b.example.com".into()]);
        let chain = format!("{a}{b}\nnoise\n");
        let blocks = pem_blocks(&chain, "CERTIFICATE");
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0], a);
        assert_eq!(blocks[1], b);
        assert!(pem_blocks(&chain, "PRIVATE KEY").is_empty());
    }

    #[test]
    fn write_cert_files_creates_all_four_files() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("app.example.com");
        let leaf = self_signed(vec!["app.example.com".into()]);
        let intermediate = self_signed(vec!["intermediate.example.com".into()]);
        let chain_pem = format!("{leaf}{intermediate}");
        let key_pem = "-----BEGIN PRIVATE KEY-----\nZm9v\n-----END PRIVATE KEY-----\n";

        let files = write_cert_files(&out, &chain_pem, key_pem).unwrap();
        assert_eq!(fs::read_to_string(&files.fullchain).unwrap(), chain_pem);
        assert_eq!(fs::read_to_string(&files.cert).unwrap(), leaf);
        assert_eq!(fs::read_to_string(&files.chain).unwrap(), intermediate);
        assert_eq!(fs::read_to_string(&files.privkey).unwrap(), key_pem);

        // 不留临时文件。
        let names: Vec<String> = fs::read_dir(&out)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 4, "unexpected files: {names:?}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&files.privkey).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            let dir_mode = fs::metadata(&out).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
        }
    }

    #[test]
    fn write_cert_files_replaces_existing_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("app.example.com");
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("fullchain.pem"), "old").unwrap();
        fs::write(out.join("privkey.pem"), "old").unwrap();

        let leaf = self_signed(vec!["app.example.com".into()]);
        let key_pem = "-----BEGIN PRIVATE KEY-----\nZm9v\n-----END PRIVATE KEY-----\n";
        write_cert_files(&out, &leaf, key_pem).unwrap();
        assert_eq!(fs::read_to_string(out.join("fullchain.pem")).unwrap(), leaf);
        assert_eq!(
            fs::read_to_string(out.join("privkey.pem")).unwrap(),
            key_pem
        );
    }

    #[test]
    fn write_cert_files_rejects_bad_input_without_touching_old_files() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("app.example.com");
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("fullchain.pem"), "old").unwrap();

        assert!(write_cert_files(&out, "", "key").is_err());
        assert!(
            write_cert_files(
                &out,
                "not a pem",
                "-----BEGIN PRIVATE KEY-----\nx\n-----END PRIVATE KEY-----\n"
            )
            .is_err()
        );
        assert_eq!(
            fs::read_to_string(out.join("fullchain.pem")).unwrap(),
            "old"
        );
    }

    #[test]
    fn parse_leaf_cert_reads_sans_and_validity() {
        let pem = self_signed(vec!["app.example.com".into(), "*.example.com".into()]);
        let meta = parse_leaf_cert(&pem).unwrap();
        let mut sans = meta.sans.clone();
        sans.sort();
        assert_eq!(sans, vec!["*.example.com", "app.example.com"]);
        assert!(meta.not_after > meta.not_before);
        assert!(!meta.serial.is_empty());
    }

    #[test]
    fn parse_leaf_cert_uses_first_certificate_in_chain() {
        let leaf = self_signed(vec!["app.example.com".into()]);
        let other = self_signed(vec!["other.example.com".into()]);
        let meta = parse_leaf_cert(&format!("{leaf}{other}")).unwrap();
        assert_eq!(meta.sans, vec!["app.example.com"]);
    }

    #[test]
    fn parse_leaf_cert_rejects_garbage() {
        assert!(parse_leaf_cert("").is_err());
        assert!(
            parse_leaf_cert("-----BEGIN CERTIFICATE-----\nZm9v\n-----END CERTIFICATE-----\n")
                .is_err()
        );
    }

    fn cert_and_key(
        names: &[&str],
        not_before: (i32, u8, u8),
        not_after: (i32, u8, u8),
    ) -> (String, String) {
        let key = KeyPair::generate().unwrap();
        let mut params =
            CertificateParams::new(names.iter().map(|s| s.to_string()).collect::<Vec<_>>())
                .unwrap();
        params.not_before = rcgen::date_time_ymd(not_before.0, not_before.1, not_before.2);
        params.not_after = rcgen::date_time_ymd(not_after.0, not_after.1, not_after.2);
        let cert = params.self_signed(&key).unwrap().pem();
        (cert, key.serialize_pem())
    }

    fn upload_now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-26T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    /// 构造一个 DER TLV（测试用）。
    fn der(tag: u8, value: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        let len = value.len();
        if len < 0x80 {
            out.push(len as u8);
        } else if len <= 0xff {
            out.push(0x81);
            out.push(len as u8);
        } else {
            out.push(0x82);
            out.push((len >> 8) as u8);
            out.push((len & 0xff) as u8);
        }
        out.extend_from_slice(value);
        out
    }

    fn der_seq(parts: &[Vec<u8>]) -> Vec<u8> {
        der(0x30, &parts.concat())
    }

    fn pem_block(label: &str, der: &[u8]) -> String {
        format!(
            "-----BEGIN {label}-----\n{}\n-----END {label}-----\n",
            BASE64.encode(der)
        )
    }

    #[test]
    fn prepare_uploaded_cert_accepts_valid_chain_and_wildcard_coverage() {
        let (leaf, key) = cert_and_key(
            &["app.example.com", "*.example.com"],
            (2026, 1, 1),
            (2027, 12, 1),
        );
        let (intermediate, _) =
            cert_and_key(&["intermediate.example.com"], (2026, 1, 1), (2036, 1, 1));
        let chain = format!("{leaf}{intermediate}");
        let expected: Vec<String> = ["app.example.com", "www.example.com", "*.example.com"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let uploaded = prepare_uploaded_cert(&chain, &key, &expected, upload_now()).unwrap();
        assert_eq!(uploaded.meta.sans.len(), 2);
        assert_eq!(uploaded.chain_pem, chain);
        assert!(uploaded.key_pem.starts_with("-----BEGIN PRIVATE KEY-----"));
        assert!(uploaded.meta.not_after > upload_now());
    }

    #[test]
    fn prepare_uploaded_cert_rejects_mismatched_key() {
        let (leaf, _) = cert_and_key(&["app.example.com"], (2026, 1, 1), (2027, 12, 1));
        let (_, other_key) = cert_and_key(&["app.example.com"], (2026, 1, 1), (2027, 12, 1));
        let err = prepare_uploaded_cert(
            &leaf,
            &other_key,
            &["app.example.com".to_string()],
            upload_now(),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("不匹配"), "{err}");
    }

    #[test]
    fn prepare_uploaded_cert_rejects_expired_and_uncovered() {
        let (expired, expired_key) = cert_and_key(&["app.example.com"], (2025, 1, 1), (2026, 1, 1));
        let err = prepare_uploaded_cert(
            &expired,
            &expired_key,
            &["app.example.com".to_string()],
            upload_now(),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("已过期"), "{err}");

        let (wildcard, wildcard_key) =
            cert_and_key(&["*.example.com"], (2026, 1, 1), (2027, 12, 1));
        // 泛域名不覆盖 apex，也不覆盖二级子域
        for expected in ["example.com", "a.b.example.com"] {
            let err = prepare_uploaded_cert(
                &wildcard,
                &wildcard_key,
                &[expected.to_string()],
                upload_now(),
            )
            .unwrap_err()
            .to_string();
            assert!(
                err.contains("未覆盖") && err.contains(expected),
                "{expected}: {err}"
            );
        }
        // 叶子在前时才按第一张校验；若把中间证书放前面，叶子 SAN 对不上应报未覆盖
        let (leaf, leaf_key) = cert_and_key(&["app.example.com"], (2026, 1, 1), (2027, 12, 1));
        let (other, _) = cert_and_key(&["other.example.com"], (2026, 1, 1), (2027, 12, 1));
        let chain = format!("{other}{leaf}");
        let err = prepare_uploaded_cert(
            &chain,
            &leaf_key,
            &["app.example.com".to_string()],
            upload_now(),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("未覆盖") && err.contains("第一张"), "{err}");
    }

    #[test]
    fn prepare_uploaded_cert_rejects_malformed_input() {
        let (leaf, key) = cert_and_key(&["app.example.com"], (2026, 1, 1), (2027, 12, 1));
        let expected = vec!["app.example.com".to_string()];
        for (cert, key, needle) in [
            ("", key.as_str(), "证书内容不能为空"),
            (leaf.as_str(), "", "私钥内容不能为空"),
            ("not a pem", key.as_str(), "缺少 CERTIFICATE 块"),
            (leaf.as_str(), "not a key", "缺少 PRIVATE KEY 块"),
            (
                "-----BEGIN CERTIFICATE-----\n!!!\n-----END CERTIFICATE-----\n",
                key.as_str(),
                "base64",
            ),
            (
                leaf.as_str(),
                "-----BEGIN PRIVATE KEY-----\n!!!\n-----END PRIVATE KEY-----\n",
                "base64",
            ),
            (
                leaf.as_str(),
                "-----BEGIN PRIVATE KEY-----\nZm9v\n-----END PRIVATE KEY-----\n",
                "无法解析私钥",
            ),
        ] {
            let err = prepare_uploaded_cert(cert, key, &expected, upload_now())
                .unwrap_err()
                .to_string();
            assert!(err.contains(needle), "needle={needle} err={err}");
        }
    }

    #[test]
    fn der_helpers_read_rsa_and_ec_public_material() {
        // 长短两种长度编码都能解析
        let long = der(0x04, &[0u8; 200]);
        let (tag, value, rest) = der_tlv(&long).unwrap();
        assert_eq!(tag, 0x04);
        assert_eq!(value.len(), 200);
        assert!(rest.is_empty());
        assert!(der_tlv(&[0x30, 0x05, 0x01]).is_err(), "长度越界应报错");
        assert!(der_tlv(&[]).is_err());

        // RSA：PKCS#1 私钥与证书 SPKI 的模数一致（前导 0x00 需忽略）
        let modulus = vec![0x00, 0xAB, 0xCD];
        let exponent = vec![0x01, 0x00, 0x01];
        let pkcs1 = der_seq(&[
            der(0x02, &[0x00]),
            der(0x02, &modulus),
            der(0x02, &exponent),
        ]);
        let rsa_public = der_seq(&[der(0x02, &modulus), der(0x02, &exponent)]);
        let spki = der_seq(&[
            der_seq(&[der(
                0x06,
                &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01],
            )]),
            der(0x03, &[&[0x00][..], &rsa_public[..]].concat()),
        ]);
        assert_eq!(rsa_modulus_from_pkcs1(&pkcs1).unwrap(), vec![0xAB, 0xCD]);
        assert_eq!(rsa_modulus_from_spki(&spki).unwrap(), vec![0xAB, 0xCD]);

        // EC：SEC1 的 [1] 公钥字段与证书 SPKI 的 BIT STRING 一致
        let point = vec![0x04, 0x01, 0x02, 0x03];
        let sec1 = der_seq(&[
            der(0x02, &[0x01]),
            der(0x04, &[0x09, 0x09]),
            der(0xA1, &der(0x03, &[&[0x00][..], &point[..]].concat())),
        ]);
        let ec_spki = der_seq(&[
            der_seq(&[der(0x06, &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01])]),
            der(0x03, &[&[0x00][..], &point[..]].concat()),
        ]);
        assert_eq!(ec_point_from_sec1(&sec1).unwrap(), point);
        assert_eq!(spki_public_bits(&ec_spki).unwrap(), point);

        // SEC1 缺少 [1] 公钥字段 → 明确报错
        let sec1_no_public = der_seq(&[der(0x02, &[0x01]), der(0x04, &[0x09, 0x09])]);
        let err = ec_point_from_sec1(&sec1_no_public).unwrap_err().to_string();
        assert!(err.contains("缺少公钥"), "{err}");
    }

    #[test]
    fn prepare_uploaded_cert_rejects_pkcs1_and_sec1_key_mismatch() {
        let (leaf, _) = cert_and_key(&["app.example.com"], (2026, 1, 1), (2027, 12, 1));
        let expected = vec!["app.example.com".to_string()];

        // PKCS#1 RSA 私钥 vs EC 证书：证书公钥不是 RSA
        let pkcs1 = der_seq(&[
            der(0x02, &[0x00]),
            der(0x02, &[0x00, 0xAB, 0xCD]),
            der(0x02, &[0x01, 0x00, 0x01]),
        ]);
        let err = prepare_uploaded_cert(
            &leaf,
            &pem_block("RSA PRIVATE KEY", &pkcs1),
            &expected,
            upload_now(),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("RSA"), "{err}");

        // SEC1 EC 私钥（公钥点与证书不符）→ 证书与私钥不匹配
        let sec1 = der_seq(&[
            der(0x02, &[0x01]),
            der(0x04, &[0x09, 0x09]),
            der(0xA1, &der(0x03, &[0x00, 0x04, 0x01, 0x02, 0x03])),
        ]);
        let err = prepare_uploaded_cert(
            &leaf,
            &pem_block("EC PRIVATE KEY", &sec1),
            &expected,
            upload_now(),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("不匹配"), "{err}");

        // SEC1 缺少公钥字段 → 提示转换 PKCS#8
        let sec1_no_public = der_seq(&[der(0x02, &[0x01]), der(0x04, &[0x09, 0x09])]);
        let err = prepare_uploaded_cert(
            &leaf,
            &pem_block("EC PRIVATE KEY", &sec1_no_public),
            &expected,
            upload_now(),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("缺少公钥"), "{err}");
    }

    #[test]
    fn days_left_truncates_towards_zero() {
        let now = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        let in_30_days = now + chrono::Duration::days(30);
        let in_29_and_half = now + chrono::Duration::hours(29 * 24 + 12);
        let yesterday = now - chrono::Duration::days(1);
        assert_eq!(days_left(in_30_days, now), 30);
        assert_eq!(days_left(in_29_and_half, now), 29);
        assert_eq!(days_left(yesterday, now), -1);
    }
}
