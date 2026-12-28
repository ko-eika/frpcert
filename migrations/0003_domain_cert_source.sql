-- 域名证书来源：acme = 自动签发（Let's Encrypt DNS-01），upload = 自定义上传（不自动续签）
ALTER TABLE domains ADD COLUMN cert_source TEXT NOT NULL DEFAULT 'acme';
