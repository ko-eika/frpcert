-- FrpCert v1 初始表结构（见 PLAN.md §6）
-- 时间统一存 UTC ISO8601 字符串（秒精度，带 Z），例如 2026-12-25T12:00:00Z。

CREATE TABLE settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE domains (
  id                  INTEGER PRIMARY KEY AUTOINCREMENT,
  domain              TEXT NOT NULL UNIQUE,
  extra_domains       TEXT NOT NULL DEFAULT '',   -- 逗号分隔：附加 SAN / 精确域名，可含泛域名 *.example.com
  local_addr          TEXT NOT NULL,              -- 如 127.0.0.1:8080
  host_header_rewrite TEXT NOT NULL DEFAULT '',   -- 可选，空则不改写 Host
  enabled             INTEGER NOT NULL DEFAULT 1,
  cert_not_after      TEXT,                       -- 从证书文件解析
  last_renew_at       TEXT,
  last_error          TEXT,
  created_at          TEXT NOT NULL,
  updated_at          TEXT NOT NULL
);

CREATE TABLE events (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  domain_id  INTEGER,
  level      TEXT NOT NULL,                       -- info | warn | error
  message    TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE INDEX idx_events_created_at ON events(created_at DESC);
CREATE INDEX idx_events_domain_id ON events(domain_id);
