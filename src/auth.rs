//! 单管理员认证：argon2 密码哈希、HMAC 签名会话 Cookie、CSRF 校验、登录失败限速。
//!
//! 会话是无状态签名 Cookie：`base64url(claims_json).base64url(HMAC-SHA256)`，
//! HttpOnly + SameSite=Lax；CSRF token 放在 claims 里，所有非 GET 请求必须通过 `X-CSRF-Token` 回传。

use std::collections::VecDeque;
use std::fmt;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use axum::http::{HeaderMap, header};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use uuid::Uuid;

pub const SESSION_COOKIE: &str = "frpcert_session";
pub const CSRF_HEADER: &str = "x-csrf-token";
/// 会话有效期 12 小时。
pub const SESSION_TTL: Duration = Duration::from_secs(12 * 3600);

/// 登录失败限速：5 分钟内失败 5 次后锁定，直到最早的失败过期。
const MAX_FAILURES: usize = 5;
const FAILURE_WINDOW: Duration = Duration::from_secs(5 * 60);

/// 生成 argon2id 密码哈希（PHC 字符串，形如 `$argon2id$v=19$...`）。
pub fn hash_password(password: &str) -> Result<String, String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|err| err.to_string())
}

/// 校验密码与 PHC 哈希是否匹配。哈希串损坏时返回 false。
pub fn verify_password(password_hash: &str, password: &str) -> bool {
    match PasswordHash::new(password_hash) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

/// `ADMIN_PASSWORD` 的编码前缀（Spring Security `DelegatingPasswordEncoder` 风格）。
pub const PASSWORD_PREFIX_ARGON2: &str = "{argon2}";
/// 显式声明明文密码的前缀；不加前缀同样按明文处理。
pub const PASSWORD_PREFIX_NOOP: &str = "{noop}";

/// 解析后的 `ADMIN_PASSWORD` 取值。
#[derive(Clone, PartialEq, Eq)]
pub enum AdminPassword {
    /// `{argon2}$argon2id$...`：值本身是 argon2 PHC 哈希，登录时直接校验。
    Hash(String),
    /// 无前缀或 `{noop}`：明文，启动时现场哈希为 argon2id，之后只保留哈希。
    Plain(String),
}

impl fmt::Debug for AdminPassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hash(_) => f.write_str("AdminPassword::Hash(<redacted>)"),
            Self::Plain(_) => f.write_str("AdminPassword::Plain(<redacted>)"),
        }
    }
}

/// 校验并解析 `ADMIN_PASSWORD`。
///
/// 支持三种写法：
/// - `{argon2}$argon2id$v=19$...`：argon2 PHC 哈希（推荐，`frpcert hash-password` 的默认输出）；
/// - `{noop}明文`：显式明文；
/// - 直接写明文（不加前缀）：启动时现场 argon2id 哈希，仅用于本地开发 / 临时使用。
///
/// 前缀必须是已知算法；`{argon2}` 后必须是合法 PHC 串；未加前缀的 `$argon2...` 会被拒绝，
/// 避免把哈希误当明文密码（导致登录密码变成那一长串哈希）。
pub fn parse_admin_password(raw: &str) -> Result<AdminPassword, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("不能为空".into());
    }
    if let Some(rest) = raw.strip_prefix(PASSWORD_PREFIX_ARGON2) {
        let hash = rest.trim();
        if !hash.starts_with("$argon2") {
            return Err(format!(
                "`{PASSWORD_PREFIX_ARGON2}` 后应为 argon2 PHC 哈希（以 $argon2 开头），例如 {PASSWORD_PREFIX_ARGON2}$argon2id$v=19$..."
            ));
        }
        PasswordHash::new(hash)
            .map_err(|err| format!("`{PASSWORD_PREFIX_ARGON2}` 后的 argon2 哈希不合法：{err}"))?;
        return Ok(AdminPassword::Hash(hash.to_string()));
    }
    if let Some(rest) = raw.strip_prefix(PASSWORD_PREFIX_NOOP) {
        if rest.is_empty() {
            return Err(format!("`{PASSWORD_PREFIX_NOOP}` 后缺少明文密码"));
        }
        return Ok(AdminPassword::Plain(rest.to_string()));
    }
    if raw.starts_with('{') {
        let shown = match raw.find('}') {
            Some(end) if end <= 32 => &raw[..=end],
            _ => "<未知前缀>",
        };
        return Err(format!(
            "不支持的编码前缀 {shown}；可用 {PASSWORD_PREFIX_ARGON2}（argon2 哈希）或 {PASSWORD_PREFIX_NOOP}（明文），也可以直接写明文、不加前缀"
        ));
    }
    if raw.starts_with("$argon2") {
        return Err(format!(
            "检测到 argon2 哈希但缺少编码前缀，请写成 {PASSWORD_PREFIX_ARGON2}$argon2id$...（或直接填明文密码）"
        ));
    }
    Ok(AdminPassword::Plain(raw.to_string()))
}

/// 把 `ADMIN_PASSWORD` 解析成最终用于校验登录的 argon2 PHC 哈希：
/// 带 `{argon2}` 前缀的哈希原样返回；明文（含 `{noop}`）现场用随机盐哈希。
pub fn resolve_admin_password(raw: &str) -> Result<String, String> {
    match parse_admin_password(raw)? {
        AdminPassword::Hash(hash) => Ok(hash),
        AdminPassword::Plain(plain) => hash_password(&plain),
    }
}

/// 常量时间比较两个字节串：先各自算一次带固定密钥的 HMAC-SHA256 再比较摘要。
///
/// 比较两个随机摘要的耗时不会泄露原内容的差异位置。
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    fn digest(data: &[u8]) -> impl AsRef<[u8]> {
        let mut mac = Hmac::<Sha256>::new_from_slice(b"frpcert-constant-time-compare")
            .expect("固定密钥长度合法");
        mac.update(data);
        mac.finalize().into_bytes()
    }
    digest(a).as_ref() == digest(b).as_ref()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SessionClaims {
    /// 用户名。
    pub u: String,
    /// CSRF token。
    pub csrf: String,
    /// 签发时间（unix 秒）。
    pub iat: u64,
    /// 过期时间（unix 秒）。
    pub exp: u64,
}

/// 新建会话 claims（CSRF token 为 244 位随机）。
pub fn new_session(username: &str, now: u64) -> SessionClaims {
    SessionClaims {
        u: username.to_string(),
        csrf: random_token(),
        iat: now,
        exp: now + SESSION_TTL.as_secs(),
    }
}

/// 为 claims 生成签名 token。
pub fn sign_session(secret: &[u8], claims: &SessionClaims) -> String {
    let payload = serde_json::to_vec(claims).expect("SessionClaims 一定可序列化");
    let payload_b64 = URL_SAFE_NO_PAD.encode(&payload);
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).expect("HMAC 接受任意长度的密钥");
    mac.update(payload_b64.as_bytes());
    let sig = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
    format!("{payload_b64}.{sig}")
}

/// 校验 token：签名正确、未过期才返回 claims。
pub fn verify_session(secret: &[u8], token: &str, now: u64) -> Option<SessionClaims> {
    let (payload_b64, sig_b64) = token.split_once('.')?;
    let sig = URL_SAFE_NO_PAD.decode(sig_b64).ok()?;
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).ok()?;
    mac.update(payload_b64.as_bytes());
    mac.verify_slice(&sig).ok()?;
    let payload = URL_SAFE_NO_PAD.decode(payload_b64).ok()?;
    let claims: SessionClaims = serde_json::from_slice(&payload).ok()?;
    if claims.exp <= now {
        return None;
    }
    Some(claims)
}

/// 会话 Cookie 的 `Path`：根路径部署用 `/`，子路径部署（`BASE_PATH`）用前缀本身，
/// 避免把管理员会话 Cookie 带给同一域名下的其他应用。
pub fn cookie_path(base_path: &str) -> &str {
    if base_path.is_empty() { "/" } else { base_path }
}

/// `Set-Cookie` 值：HttpOnly + SameSite=Lax + `Path=<path>`。
pub fn session_cookie_header(token: &str, max_age: Duration, path: &str) -> String {
    format!(
        "{SESSION_COOKIE}={token}; Path={path}; HttpOnly; SameSite=Lax; Max-Age={}",
        max_age.as_secs()
    )
}

/// `Set-Cookie` 值：让浏览器立即删除会话 Cookie。
pub fn clear_cookie_header(path: &str) -> String {
    format!("{SESSION_COOKIE}=; Path={path}; HttpOnly; SameSite=Lax; Max-Age=0")
}

/// 从请求头里取出指定 Cookie 的值。
pub fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    for value in headers.get_all(header::COOKIE) {
        let Ok(raw) = value.to_str() else { continue };
        for pair in raw.split(';') {
            let Some((key, value)) = pair.trim().split_once('=') else {
                continue;
            };
            if key.trim() == name {
                return Some(value.trim());
            }
        }
    }
    None
}

pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// 两个 UUIDv4 拼成的随机串（约 244 位随机，取自系统 CSPRNG）。
fn random_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// 登录失败限速器（进程内，单管理员足够）。
#[derive(Debug, Default)]
pub struct LoginLimiter {
    failures: Mutex<VecDeque<Instant>>,
}

impl LoginLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    /// 记录一次失败；达到阈值后返回 true（已锁定）。
    pub fn record_failure(&self, now: Instant) -> bool {
        let mut failures = self.failures.lock().expect("限速器锁未被污染");
        prune(&mut failures, now);
        failures.push_back(now);
        failures.len() >= MAX_FAILURES
    }

    /// 当前是否处于锁定期；返回还需等待多久。
    pub fn retry_after(&self, now: Instant) -> Option<Duration> {
        let mut failures = self.failures.lock().expect("限速器锁未被污染");
        prune(&mut failures, now);
        if failures.len() < MAX_FAILURES {
            return None;
        }
        let earliest = *failures.front()?;
        let unlock_at = earliest + FAILURE_WINDOW;
        Some(unlock_at.saturating_duration_since(now))
    }

    pub fn reset(&self) {
        self.failures.lock().expect("限速器锁未被污染").clear();
    }

    pub fn failure_count(&self, now: Instant) -> usize {
        let mut failures = self.failures.lock().expect("限速器锁未被污染");
        prune(&mut failures, now);
        failures.len()
    }
}

fn prune(failures: &mut VecDeque<Instant>, now: Instant) {
    while let Some(front) = failures.front() {
        if now.saturating_duration_since(*front) >= FAILURE_WINDOW {
            failures.pop_front();
        } else {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn hash_and_verify_password_roundtrip() {
        let hash = hash_password("correct horse").unwrap();
        assert!(hash.starts_with("$argon2id$"), "unexpected hash: {hash}");
        assert!(verify_password(&hash, "correct horse"));
        assert!(!verify_password(&hash, "wrong horse"));
        assert!(!verify_password("not a phc string", "correct horse"));
    }

    #[test]
    fn admin_password_prefixes() {
        let hash = hash_password("correct horse").unwrap();
        // {argon2} + PHC 哈希：原样返回，可直接校验
        let encoded = resolve_admin_password(&format!("{PASSWORD_PREFIX_ARGON2}{hash}")).unwrap();
        assert_eq!(encoded, hash);
        assert!(verify_password(&encoded, "correct horse"));
        assert!(!verify_password(&encoded, "wrong horse"));

        // 无前缀 / {noop}：明文现场哈希，只返回 PHC
        for raw in ["plain-pw", "{noop}plain-pw"] {
            let resolved = resolve_admin_password(raw).unwrap();
            assert!(resolved.starts_with("$argon2id$"), "{resolved}");
            assert!(verify_password(&resolved, "plain-pw"));
            assert!(!verify_password(&resolved, "wrong"));
        }

        // 错误用法给出明确原因
        for (raw, hint) in [
            ("{argon2}$not-a-hash", "argon2 PHC"),
            ("{argon2}", "argon2 PHC"),
            ("{bcrypt}$2a$10$xxx", "不支持的编码前缀"),
            ("{unknown}secret", "不支持的编码前缀"),
            ("{noop}", "缺少明文"),
            (
                "$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA",
                "缺少编码前缀",
            ),
            ("   ", "不能为空"),
        ] {
            let err = parse_admin_password(raw).unwrap_err();
            assert!(err.contains(hint), "raw={raw:?} err={err:?}");
        }
        assert!(format!("{:?}", AdminPassword::Plain("secret".into())).contains("<redacted>"));
        assert!(!format!("{:?}", AdminPassword::Plain("secret".into())).contains("secret"));
    }

    #[test]
    fn session_roundtrip_and_rejects_tampering_or_expiry() {
        let secret = b"0123456789abcdef0123456789abcdef";
        let claims = new_session("admin", 1_000);
        let token = sign_session(secret, &claims);
        assert_eq!(
            verify_session(secret, &token, 1_000 + 10),
            Some(claims.clone())
        );
        // 过期
        assert!(verify_session(secret, &token, claims.exp).is_none());
        assert!(verify_session(secret, &token, claims.exp + 1).is_none());
        // 改了 payload
        let mut parts: Vec<&str> = token.split('.').collect();
        let forged_payload = URL_SAFE_NO_PAD.encode(
            serde_json::to_vec(&SessionClaims {
                csrf: "x".into(),
                ..claims.clone()
            })
            .unwrap(),
        );
        parts[0] = &forged_payload;
        assert!(verify_session(secret, &parts.join("."), 1_000).is_none());
        // 换了密钥
        assert!(verify_session(b"another-secret-another-secret-!!", &token, 1_000).is_none());
        // 格式不对
        assert!(verify_session(secret, "garbage", 1_000).is_none());
        assert!(verify_session(secret, "", 1_000).is_none());
    }

    #[test]
    fn csrf_token_is_random_per_session() {
        let a = new_session("admin", 1_000);
        let b = new_session("admin", 1_000);
        assert_ne!(a.csrf, b.csrf);
        assert!(a.csrf.len() >= 60);
    }

    #[test]
    fn cookie_header_has_security_attributes() {
        let header = session_cookie_header("tok", SESSION_TTL, "/");
        assert!(header.starts_with("frpcert_session=tok;"));
        assert!(header.contains("HttpOnly"));
        assert!(header.contains("SameSite=Lax"));
        assert!(header.contains("Path=/"));
        assert!(header.contains("Max-Age=43200"));
        let cleared = clear_cookie_header("/");
        assert!(cleared.contains("Max-Age=0"));

        // 子路径部署：Cookie 只发给前缀下的请求。
        assert_eq!(cookie_path(""), "/");
        assert_eq!(cookie_path("/frpcert"), "/frpcert");
        let scoped = session_cookie_header("tok", SESSION_TTL, cookie_path("/frpcert"));
        assert!(scoped.contains("Path=/frpcert;"));
        assert!(!scoped.contains("Path=/;"));
        assert!(clear_cookie_header(cookie_path("/frpcert")).contains("Path=/frpcert;"));
    }

    #[test]
    fn parses_cookie_header() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::COOKIE,
            HeaderValue::from_static("a=1; frpcert_session=abc.def; b=2"),
        );
        assert_eq!(cookie_value(&headers, SESSION_COOKIE), Some("abc.def"));
        assert_eq!(cookie_value(&headers, "missing"), None);
        assert_eq!(cookie_value(&HeaderMap::new(), SESSION_COOKIE), None);
    }

    #[test]
    fn constant_time_eq_works() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b""));
    }

    #[test]
    fn limiter_locks_after_threshold_and_recovers() {
        let limiter = LoginLimiter::new();
        let t0 = Instant::now();
        for i in 0..MAX_FAILURES - 1 {
            assert!(!limiter.record_failure(t0 + Duration::from_secs(i as u64)));
            assert!(
                limiter
                    .retry_after(t0 + Duration::from_secs(i as u64))
                    .is_none()
            );
        }
        let locked_at = t0 + Duration::from_secs(10);
        assert!(limiter.record_failure(locked_at));
        let wait = limiter.retry_after(locked_at).unwrap();
        assert!(wait > Duration::from_secs(0) && wait <= FAILURE_WINDOW);
        // 窗口过去后自动解锁（最早的失败是 t0）
        assert!(
            limiter
                .retry_after(t0 + FAILURE_WINDOW + Duration::from_secs(1))
                .is_none()
        );
        limiter.reset();
        assert_eq!(limiter.failure_count(locked_at), 0);
    }
}
