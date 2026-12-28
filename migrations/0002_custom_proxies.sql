-- 自定义代理：除「域名管理」自动生成的 HTTPS 代理外，管理员手工维护的 frpc [[proxies]] 块。
CREATE TABLE custom_proxies (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  name       TEXT NOT NULL UNIQUE,
  enabled    INTEGER NOT NULL DEFAULT 1,
  content    TEXT NOT NULL,                       -- 完整的 [[proxies]] TOML 块（含 name / type 等字段）
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
