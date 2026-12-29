// 与后端 API 对应的类型定义（见 PLAN.md §8）。

export type CertStatus = 'missing' | 'issuing' | 'valid' | 'expiring' | 'expired' | 'error'

/** 证书来源：acme = 自动签发；upload = 自定义上传（不自动续签） */
export type CertSource = 'acme' | 'upload'

/** 自动签发（DNS-01）使用的 DNS 服务商 */
export type DnsProvider = 'aliyun' | 'tencent'

/** 证书同步目标类型：阿里云 / 腾讯云的 CDN、SLB、CLB */
export type DeployTargetKind = 'aliyun_cdn' | 'aliyun_slb' | 'tencent_cdn' | 'tencent_clb'

export type DeployTargetStatus = 'pending' | 'ok' | 'error'

export interface CdnTargetConfig {
  domain: string
}

export interface AliyunSlbTargetConfig {
  region_id: string
  load_balancer_id: string
  listener_port: number
}

export interface TencentClbTargetConfig {
  region: string
  load_balancer_id: string
  listener_id: string
}

export type DeployTargetConfig =
  | CdnTargetConfig
  | AliyunSlbTargetConfig
  | TencentClbTargetConfig
  | Record<string, unknown>

export interface DeployTargetView {
  id: number
  domain_id: number
  kind: DeployTargetKind
  kind_label: string
  name: string
  enabled: boolean
  config: Record<string, unknown>
  summary: string
  last_status: DeployTargetStatus
  last_error: string | null
  last_sync_at: string | null
  created_at: string
  updated_at: string
}

export interface DeployTargetPayload {
  kind: DeployTargetKind
  name: string
  enabled: boolean
  config: DeployTargetConfig
  /** 保存后是否立即同步（默认 true；目标停用时不生效） */
  sync?: boolean
}

export interface TargetSyncResult {
  target_id: number
  kind: string
  kind_label: string
  name: string
  ok: boolean
  message: string
}

export interface DeploySyncResponse {
  results: TargetSyncResult[]
  targets: DeployTargetView[]
}

export interface CertInfo {
  status: CertStatus
  cert_source: CertSource
  not_before: string | null
  not_after: string | null
  days_left: number | null
  issuer: string | null
  serial: string | null
  san: string[]
  last_error: string | null
  last_renew_at: string | null
}

export interface DomainView {
  id: number
  domain: string
  extra_domains: string
  /** 实际写入 frpc.toml 的代理名称：自定义名称或默认 web-<id> */
  proxy_name: string
  local_addr: string
  host_header_rewrite: string
  /** 自动签发使用的 DNS 服务商：aliyun（默认）或 tencent */
  dns_provider: DnsProvider
  enabled: boolean
  created_at: string
  updated_at: string
  cert: CertInfo
}

export interface DomainPayload {
  domain: string
  extra_domains: string
  /** frpc 代理名称；留空使用默认 web-<id> */
  proxy_name?: string
  local_addr: string
  host_header_rewrite: string
  /** 自动签发使用的 DNS 服务商（省略时后端按 aliyun 处理） */
  dns_provider?: DnsProvider
  enabled: boolean
  /** 证书方式：acme（默认，自动签发）或 upload（自定义上传，仅新增/切换时使用） */
  cert_source?: CertSource
  /** 自定义上传的证书链 PEM（仅新增且 cert_source=upload） */
  cert_pem?: string
  /** 自定义上传的私钥 PEM（仅新增且 cert_source=upload） */
  key_pem?: string
}

export interface SettingsView {
  frps: {
    server_addr: string
    server_port: number
    auth_token_set: boolean
    login_fail_exit: boolean
  }
  acme: {
    email: string
    staging: boolean
  }
  renew: {
    days_before: number
    /** 后台证书检查间隔（秒）；保存后立即生效 */
    check_interval_secs: number
  }
  /** 通知与事件日志：Webhook 地址只写不读，只返回是否已配置 */
  notify: {
    /** 是否已配置 Webhook 通知地址 */
    webhook_set: boolean
    /** 事件日志保留天数（超过后由后台自动清理） */
    retention_days: number
  }
  /** 启动配置与凭证生效状态（只读）；密钥只给「是否已配置」与来源，不含值 */
  env: {
    listen_addr: string
    /** 访问路径前缀（BASE_PATH）：默认 `/frpcert`，空串表示显式挂到根路径（`BASE_PATH=/`） */
    base_path: string
    data_dir: string
    admin_user: string
    ali_key_set: boolean
    ali_secret_set: boolean
    /** 阿里云凭证来源：settings（系统设置）/ none（未配置） */
    ali_source: 'settings' | 'none'
    /** 腾讯云 SecretId / SecretKey 是否已设置 */
    tencent_secret_id_set: boolean
    tencent_secret_key_set: boolean
    /** 腾讯云凭证来源：settings（系统设置）/ none（未配置） */
    tencent_source: 'settings' | 'none'
    /** 腾讯云凭证是否齐全 */
    tencent_ready: boolean
    /** 已具备凭证的自动签发 DNS 服务商（aliyun / tencent） */
    dns_providers: string[]
    /** 证书签发是否可用（任一 DNS 服务商凭证齐全且客户端初始化成功） */
    cert_provider_ready: boolean
    /** 证书检查间隔（秒），来自系统设置 */
    check_interval_secs: number
  }
  frpc: {
    /** 托管版本号 x.y.z；未安装的版本也可以先选中，应用/重启时自动下载安装 */
    version: string
    /** frpc.toml 的 user（空表示不设置） */
    user: string
    transport: {
      protocol: string
      pool_count: number
      tcp_mux: boolean
      heartbeat_interval: number
      heartbeat_timeout: number
      tls_enable: boolean
    }
    log: {
      level: string
      /** 日志文件路径；空表示输出到控制台 */
      to: string
      max_days: number
      disable_print_color: boolean
    }
    /** 版本下载源 / 版本列表源（有序列表，前一个失败自动换下一个） */
    download: {
      bases: string[]
      releases_apis: string[]
      /** 环境变量 / 内置默认源（「恢复默认」用） */
      default_base: string
      default_releases_api: string
      /** 生效列表是否与默认不同 */
      customized: boolean
    }
  }
}

/** 自定义代理（frpc.toml 里的一个 [[proxies]] 块） */
export interface CustomProxyView {
  id: number
  name: string
  proxy_type: string
  enabled: boolean
  summary: string
  local_target: string
  domains: string[]
  remote_port: number | null
  content: string
  created_at: string
  updated_at: string
}

export interface CustomProxySyncSummary {
  added: number
  updated: number
  removed: number
  total: number
  disabled_present: string[]
}

export interface EventRow {
  id: number
  domain_id: number | null
  level: string
  message: string
  /** 英文文案；旧事件为空串时前端回退中文 message */
  message_en: string
  created_at: string
}

export interface ApplyResult {
  ok: boolean
  at: string
  message: string
}

export interface ExitInfo {
  code: number | null
  at: string
}

export interface FrpcStatus {
  installed: boolean
  running: boolean
  pid: number | null
  version: string | null
  /** 实际使用的 frpc 可执行文件 */
  bin: string
  /** 设置里选中的托管版本 x.y.z */
  selected_version: string
  config_path: string
  last_apply: ApplyResult | null
  last_exit: ExitInfo | null
  restarts: number
  message: string
}

export interface FrpcVersionEntry {
  /** 托管版本号 x.y.z */
  version: string
  path: string
  installed: boolean
  detected: string | null
  active: boolean
}

export interface FrpcVersionsView {
  active: string
  versions: FrpcVersionEntry[]
  known_versions: string[]
  platform: string
  /** 生效的第一个下载源（兼容字段；完整列表见 download_bases） */
  download_base: string
  /** 生效的下载源（按顺序尝试） */
  download_bases: string[]
  download_supported: boolean
}

export interface ManagedProxyView {
  domain_id: number
  /** 实际写入 frpc.toml 的代理名（默认 web-<id> 或自定义名） */
  name: string
  domain: string
  custom_domains: string[]
  local_addr: string
  host_header_rewrite: string
  /** 是否经由内置 nginx 转发（启用 Nginx 且该域名有启用的 HTTP 站点） */
  via_nginx: boolean
  enabled: boolean
  /** 启用且证书文件存在，已写入 frpc.toml */
  in_config: boolean
  /** active 已写入配置；disabled 域名已停用；missing_cert 证书文件缺失 */
  status: 'active' | 'disabled' | 'missing_cert'
  cert_source: string
}

export interface FrpcConfigView {
  path: string
  exists: boolean
  /** `file` = 磁盘上的 frpc.toml；`preview` = 按当前设置与域名渲染的预览 */
  source: 'file' | 'preview'
  /** auth.token 已脱敏为 <redacted> */
  content: string
  token_redacted: boolean
  bytes: number
  modified_at: string | null
  backup_exists: boolean
  backup_modified_at: string | null
  /** 由域名管理自动生成的受管代理（只读展示） */
  managed_proxies: ManagedProxyView[]
}

export interface FrpcConfigParseSummary {
  /** 有变动的 settings 键（不含任何值） */
  changed: string[]
  warnings: string[]
  /** 按域名管理重新生成后的受管代理数量（不含自定义代理） */
  proxy_count: number
  token_updated: boolean
  /** 从 [[proxies]] 同步自定义代理的结果 */
  custom_proxies: CustomProxySyncSummary
}

export interface FrpcConfigUpdateResponse {
  applied: boolean
  parsed: FrpcConfigParseSummary
  settings: SettingsView
  proxies: CustomProxyView[]
}

export interface AvailableVersions {
  versions: string[]
  source: string
  /** true：来自 GitHub；false：回退内置常用版本 */
  live: boolean
  message: string | null
}

export interface NginxVersionEntry {
  version: string
  path: string
  installed: boolean
  detected: string | null
  active: boolean
}

export interface NginxVersionsView {
  /** 当前选中的托管版本；空字符串表示使用系统自带 nginx */
  active: string
  effective_bin: string
  effective_version: string | null
  system_bin: string
  system_installed: boolean
  system_version: string | null
  versions: NginxVersionEntry[]
  known_versions: string[]
  platform: string
  download_base: string
  download_bases: string[]
  default_download_base: string
  download_supported: boolean
}

export interface AvailableNginxVersions {
  versions: string[]
  source: string
  /** true：来自 nginx.org 下载源实时索引；false：回退内置常用版本 */
  live: boolean
  message: string | null
}

// ── 内置 Nginx（HTTP 站点按域名 / 路径反代 + TCP 端口代理）────────────

export interface NginxRoute {
  /** 路径前缀，如 `/` 或 `/music`（保存时规范化，不带结尾斜杠） */
  path: string
  /** 后端地址：http://host:port 或 https://host:port（不带路径） */
  upstream: string
  /** 转发时去掉路径前缀（/music/a → /a） */
  strip_prefix: boolean
  /** 是否转发 WebSocket 升级头（默认开启） */
  websocket: boolean
  /** 可选的 Host 头覆写（留空表示原样传递 $host） */
  host_header: string
}

export interface NginxSiteView {
  id: number
  domain: string
  enabled: boolean
  routes: NginxRoute[]
  created_at: string
  updated_at: string
}

export interface NginxSitePayload {
  domain: string
  enabled: boolean
  routes: NginxRoute[]
}

export interface NginxStreamView {
  id: number
  name: string
  enabled: boolean
  listen_addr: string
  listen_port: number
  upstream: string
  created_at: string
  updated_at: string
}

export interface NginxStreamPayload {
  name: string
  enabled: boolean
  listen_addr: string
  listen_port: number
  upstream: string
}

export interface NginxStatus {
  installed: boolean
  running: boolean
  pid: number | null
  version: string | null
  bin: string
  /** 是否开启内置 nginx（系统设置 nginx.enabled） */
  enabled: boolean
  http_port: number
  /** 实际 HTTP 监听地址，例如 127.0.0.1:18080 */
  http_listen: string
  config_path: string
  last_apply: ApplyResult | null
  last_exit: ExitInfo | null
  restarts: number
  message: string
}

export interface NginxConfigView {
  path: string
  exists: boolean
  /** 磁盘上的 nginx.conf 是否与按当前配置生成的一致 */
  applied: boolean
  content: string
  bytes: number
  modified_at: string | null
  backup_exists: boolean
  backup_modified_at: string | null
  warnings: string[]
}

export interface NginxLogView {
  kind: string
  path: string
  exists: boolean
  content: string
  bytes: number
  modified_at: string | null
}
