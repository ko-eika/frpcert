-- 域名对应的 frpc 代理名称：空字符串表示默认按域名 ID 生成 web-<ID>
ALTER TABLE domains ADD COLUMN proxy_name TEXT NOT NULL DEFAULT '';
