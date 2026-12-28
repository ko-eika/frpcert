-- 多 DNS 服务商（域名默认自动签发走哪个 DNS 解析）与证书部署目标（签发/续签后自动同步到云平台）
ALTER TABLE domains ADD COLUMN dns_provider TEXT NOT NULL DEFAULT 'aliyun';

CREATE TABLE deploy_targets (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  domain_id    INTEGER NOT NULL,
  kind         TEXT NOT NULL,                  -- aliyun_cdn | aliyun_slb | tencent_cdn | tencent_clb
  name         TEXT NOT NULL DEFAULT '',       -- 展示用备注名（留空时前端按 kind + 配置显示）
  enabled      INTEGER NOT NULL DEFAULT 1,
  config       TEXT NOT NULL,                  -- JSON 对象，字段按 kind 校验
  last_status  TEXT NOT NULL DEFAULT 'pending', -- pending | ok | error
  last_error   TEXT,
  last_sync_at TEXT,
  created_at   TEXT NOT NULL,
  updated_at   TEXT NOT NULL
);

CREATE INDEX idx_deploy_targets_domain_id ON deploy_targets(domain_id);
