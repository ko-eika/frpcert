-- 内置 nginx：按域名/路径反代的 HTTP 站点（routes 为 JSON 数组）与 TCP 端口代理（stream）
CREATE TABLE nginx_sites (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  domain     TEXT NOT NULL UNIQUE,
  enabled    INTEGER NOT NULL DEFAULT 1,
  routes     TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE nginx_streams (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  name        TEXT NOT NULL DEFAULT '',
  enabled     INTEGER NOT NULL DEFAULT 1,
  listen_addr TEXT NOT NULL DEFAULT '127.0.0.1',
  listen_port INTEGER NOT NULL,
  upstream    TEXT NOT NULL,
  created_at  TEXT NOT NULL,
  updated_at  TEXT NOT NULL
);

CREATE INDEX idx_nginx_streams_port ON nginx_streams(listen_addr, listen_port);
