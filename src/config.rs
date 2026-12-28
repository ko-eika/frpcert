//! 启动配置：只从环境变量读取（见 `.env.example` 与 PLAN.md §9）。
//!
//! 规则：**能在「系统设置」里改的（云平台凭证、ACME、续签/检查间隔、frps、frpc…）一律存数据库，
//! 不再提供环境变量兜底**；环境变量只保留启动前就必须确定的项：
//! 管理员账号密码、会话密钥，以及监听地址 / 数据目录 / 访问路径等进程级参数。

use std::fmt;
use std::path::PathBuf;

use thiserror::Error;

#[derive(Clone)]
pub struct Config {
    pub listen_addr: String,
    /// 访问路径前缀（来自 `BASE_PATH`）：空表示挂在根路径；否则形如 `/frpcert`（无结尾 `/`）。
    /// 用于把管理面板放到 nginx 的子路径下，和同一域名下的其他应用共存。
    pub base_path: String,
    pub data_dir: PathBuf,
    pub admin_user: String,
    /// 管理员密码。支持 Spring Security 风格前缀：`{argon2}$argon2id$...`（argon2 哈希）、
    /// `{noop}明文`，或直接写明文（启动时现场哈希）。见 [`crate::auth::parse_admin_password`]。
    pub admin_password: String,
    pub session_secret: String,
}

/// 默认访问路径前缀：面板挂在 `/frpcert` 下；显式设 `BASE_PATH=/` 可挂到根路径。
pub const DEFAULT_BASE_PATH: &str = "/frpcert";

/// 手写 `Debug`：密码、会话签名串一律脱敏，避免被日志/错误输出带出去。
impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("listen_addr", &self.listen_addr)
            .field("base_path", &self.base_path)
            .field("data_dir", &self.data_dir)
            .field("admin_user", &self.admin_user)
            .field("admin_password", &"<redacted>")
            .field("session_secret", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Error, PartialEq)]
pub enum ConfigError {
    #[error("缺少环境变量 {0}")]
    Missing(&'static str),
    #[error("环境变量 {name} 的值不合法：{reason}")]
    Invalid { name: &'static str, reason: String },
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// 从任意键值来源构建配置（便于测试）。
    pub fn from_lookup<F: Fn(&str) -> Option<String>>(lookup: F) -> Result<Self, ConfigError> {
        let get = |key: &str| -> Option<String> {
            lookup(key)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let string = |key: &'static str, default: &str| -> String {
            get(key).unwrap_or_else(|| default.to_string())
        };

        let admin_password = get("ADMIN_PASSWORD").ok_or(ConfigError::Missing("ADMIN_PASSWORD"))?;
        crate::auth::parse_admin_password(&admin_password).map_err(|reason| {
            ConfigError::Invalid {
                name: "ADMIN_PASSWORD",
                reason,
            }
        })?;

        let session_secret = get("SESSION_SECRET").ok_or(ConfigError::Missing("SESSION_SECRET"))?;
        if session_secret.len() < 32 {
            return Err(ConfigError::Invalid {
                name: "SESSION_SECRET",
                reason: format!("至少 32 字节，当前 {} 字节", session_secret.len()),
            });
        }

        Ok(Self {
            listen_addr: string("LISTEN_ADDR", "0.0.0.0:8100"),
            base_path: match get("BASE_PATH") {
                None => DEFAULT_BASE_PATH.to_string(),
                Some(raw) => normalize_base_path(&raw).map_err(|reason| ConfigError::Invalid {
                    name: "BASE_PATH",
                    reason,
                })?,
            },
            data_dir: PathBuf::from(string("DATA_DIR", "/data")),
            admin_user: string("ADMIN_USER", "admin"),
            admin_password,
            session_secret,
        })
    }
}

/// 规范化访问路径前缀（`BASE_PATH`）。
///
/// 默认值是 [`DEFAULT_BASE_PATH`]（`/frpcert`）；显式设 `BASE_PATH=/` 表示挂在根路径。
///
/// - 空串 / `/` → `""`（挂在根路径）；
/// - 否则补上前导 `/`、去掉结尾 `/`，返回形如 `/frpcert` 或 `/a/b`；
/// - 只允许 `[A-Za-z0-9._~-]` 与 `/` 分隔，禁止 `//`、`.`、`..`，并且不能以 `/api` 开头
///   （根路径上的 `/api/healthz` 要留给容器健康检查）。
pub fn normalize_base_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return Ok(String::new());
    }
    let with_slash = if trimmed.starts_with('/') {
        trimmed.to_string()
    } else {
        format!("/{trimmed}")
    };
    let value = with_slash.trim_end_matches('/').to_string();
    if value.is_empty() {
        return Ok(String::new());
    }
    if value.len() > 128 {
        return Err("长度不能超过 128 个字符".into());
    }
    if value.contains("//") {
        return Err(format!("不能包含连续的 /：{raw}"));
    }
    for segment in value.split('/').skip(1) {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(format!("路径片段不合法：{raw}"));
        }
        if !segment
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~'))
        {
            return Err(format!("只能包含字母、数字与 - _ . ~（收到 {segment:?}）"));
        }
    }
    if value == "/api" || value.starts_with("/api/") {
        return Err("不能以 /api 开头（与接口路径冲突）".into());
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn config_from(pairs: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        Config::from_lookup(|key| map.get(key).cloned())
    }

    const SECRET: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn applies_defaults() {
        let config = config_from(&[("ADMIN_PASSWORD", "pw"), ("SESSION_SECRET", SECRET)]).unwrap();
        assert_eq!(config.listen_addr, "0.0.0.0:8100");
        assert_eq!(config.base_path, "/frpcert");
        assert_eq!(config.data_dir, PathBuf::from("/data"));
        assert_eq!(config.admin_user, "admin");
    }

    #[test]
    fn reads_overrides() {
        let config = config_from(&[
            ("ADMIN_USER", "root"),
            ("SESSION_SECRET", SECRET),
            (
                "ADMIN_PASSWORD",
                "{argon2}$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHRzYWx0c2FsdA$aGFzaGhhc2hoYXNoaGFzaA",
            ),
            ("LISTEN_ADDR", "127.0.0.1:9000"),
            ("DATA_DIR", "/tmp/data"),
            ("BASE_PATH", "/panel"),
        ])
        .unwrap();
        assert_eq!(config.admin_user, "root");
        assert_eq!(config.listen_addr, "127.0.0.1:9000");
        assert_eq!(config.data_dir, PathBuf::from("/tmp/data"));
        assert_eq!(config.base_path, "/panel");
        assert!(config.admin_password.starts_with("{argon2}"));
    }

    #[test]
    fn requires_admin_password_and_session_secret() {
        assert_eq!(
            config_from(&[("SESSION_SECRET", SECRET)]).unwrap_err(),
            ConfigError::Missing("ADMIN_PASSWORD")
        );
        assert_eq!(
            config_from(&[("ADMIN_PASSWORD", "pw")]).unwrap_err(),
            ConfigError::Missing("SESSION_SECRET")
        );
    }

    #[test]
    fn validates_values() {
        let err =
            config_from(&[("ADMIN_PASSWORD", "pw"), ("SESSION_SECRET", "short")]).unwrap_err();
        assert!(matches!(
            err,
            ConfigError::Invalid {
                name: "SESSION_SECRET",
                ..
            }
        ));

        for bad in [
            "{argon2}not-a-hash",
            "{bcrypt}$2a$10$xxxx",
            "$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHRzYWx0c2FsdA$aGFzaGhhc2hoYXNoaGFzaA",
        ] {
            let err =
                config_from(&[("ADMIN_PASSWORD", bad), ("SESSION_SECRET", SECRET)]).unwrap_err();
            assert!(
                matches!(
                    err,
                    ConfigError::Invalid {
                        name: "ADMIN_PASSWORD",
                        ..
                    }
                ),
                "case {bad:?} got {err:?}"
            );
        }
    }

    #[test]
    fn normalizes_base_path() {
        assert_eq!(normalize_base_path("").unwrap(), "");
        assert_eq!(normalize_base_path("   ").unwrap(), "");
        assert_eq!(normalize_base_path("/").unwrap(), "");
        assert_eq!(normalize_base_path("/frpcert").unwrap(), "/frpcert");
        assert_eq!(normalize_base_path("frpcert").unwrap(), "/frpcert");
        assert_eq!(normalize_base_path("/frpcert/").unwrap(), "/frpcert");
        assert_eq!(normalize_base_path(" /a/b/ ").unwrap(), "/a/b");
        assert_eq!(normalize_base_path("/panel_1.2~x").unwrap(), "/panel_1.2~x");
        for bad in [
            "/a//b",
            "/a/../b",
            "/../x",
            "/a b",
            "/api",
            "/api/x",
            "/frp?cert",
            "/a\\b",
            "/a#b",
        ] {
            assert!(normalize_base_path(bad).is_err(), "{bad:?} 应当被拒绝");
        }
    }

    #[test]
    fn reads_base_path_from_env() {
        // 不设置 / 留空 → 默认 /frpcert；`frpcert` 自动补前导斜杠；`/` 显式挂到根路径
        for pairs in [
            vec![],
            vec![("BASE_PATH", "")],
            vec![("BASE_PATH", "frpcert")],
            vec![("BASE_PATH", "/frpcert/")],
        ] {
            let mut all = vec![("ADMIN_PASSWORD", "pw"), ("SESSION_SECRET", SECRET)];
            all.extend(pairs);
            let config = config_from(&all).unwrap();
            assert_eq!(config.base_path, "/frpcert");
        }
        let root = config_from(&[
            ("ADMIN_PASSWORD", "pw"),
            ("SESSION_SECRET", SECRET),
            ("BASE_PATH", "/"),
        ])
        .unwrap();
        assert_eq!(root.base_path, "");

        let err = config_from(&[
            ("ADMIN_PASSWORD", "pw"),
            ("SESSION_SECRET", SECRET),
            ("BASE_PATH", "/api"),
        ])
        .unwrap_err();
        assert!(matches!(
            err,
            ConfigError::Invalid {
                name: "BASE_PATH",
                ..
            }
        ));
    }

    #[test]
    fn debug_output_redacts_secrets() {
        let config = config_from(&[
            (
                "ADMIN_PASSWORD",
                "{argon2}$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHRzYWx0c2FsdA$aGFzaGhhc2hoYXNoaGFzaA",
            ),
            ("SESSION_SECRET", SECRET),
        ])
        .unwrap();
        let text = format!("{config:?}");
        for secret in [SECRET, "$argon2id$"] {
            assert!(
                !text.contains(secret),
                "Debug 输出不应包含 {secret:?}: {text}"
            );
        }
        assert!(text.contains("<redacted>"));
        assert!(text.contains("admin"));

        // 开发用的明文密码同样不能出现在 Debug 里。
        let plain = config_from(&[
            ("ADMIN_PASSWORD", "plain-secret-pw"),
            ("SESSION_SECRET", SECRET),
        ])
        .unwrap();
        let text = format!("{plain:?}");
        assert!(!text.contains("plain-secret-pw"), "{text}");
    }

    #[test]
    fn blank_values_fall_back_to_defaults() {
        let config = config_from(&[
            ("ADMIN_PASSWORD", "pw"),
            ("SESSION_SECRET", SECRET),
            ("LISTEN_ADDR", "   "),
            ("BASE_PATH", ""),
        ])
        .unwrap();
        assert_eq!(config.listen_addr, "0.0.0.0:8100");
        assert_eq!(config.base_path, "/frpcert");
    }
}
