<script setup lang="ts">
import { computed, onMounted, onUnmounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import { useI18n } from 'vue-i18n'
import {
  NAlert,
  NButton,
  NCard,
  NEl,
  NEmpty,
  NInput,
  NTag,
  NText,
} from 'naive-ui'
import { http } from '../api/http'
import type { SettingsView } from '../api/types'
import InfoTip from '../components/InfoTip.vue'

interface TocItem {
  id: string
  title: string
}

interface FaqItem {
  key: string
  q: string
  a: string[]
}

interface EnvRow {
  name: string
  def: string
  desc: string
}

interface OverviewLite {
  version: string
  frpc: {
    installed: boolean
    running: boolean
    version: string | null
    selected_version: string
    message: string
  }
  domains: { total: number; enabled: number; expiring: number; expired: number; error: number }
}

type StepState = 'done' | 'warn' | 'todo'

interface GuideStep {
  key: string
  title: string
  desc: string
  state: StepState
  stateText: string
  action?: { label: string; to: string }
}

const router = useRouter()
const { t } = useI18n()

const toc = computed<TocItem[]>(() => [
  { id: 'intro', title: t('这是什么') },
  { id: 'quickstart', title: t('五步上手') },
  { id: 'guide', title: t('配置引导') },
  { id: 'pages', title: t('页面导览') },
  { id: 'certs', title: t('证书管理') },
  { id: 'frpc', title: t('frpc 与代理') },
  { id: 'nginx', title: t('Nginx 与 TCP 代理') },
  { id: 'env', title: t('环境变量速查') },
  { id: 'deploy', title: t('部署与备份') },
  { id: 'faq', title: t('常见问题') },
  { id: 'security', title: t('安全须知') },
  { id: 'limits', title: t('当前限制') },
])

const quickSteps = computed(() => [
  {
    title: t('部署并登录'),
    desc: t('写好 .env（会话密钥、管理员密码等启动参数）后启动容器，用 ADMIN_USER + 密码登录管理页，再到「系统设置」填写云平台 API 凭证。'),
    to: '',
    action: '',
  },
  {
    title: t('看一遍配置引导'),
    desc: t('本页「配置引导」会实时告诉你哪一步还没配好，并给出跳转按钮。'),
    to: '',
    action: '',
  },
  {
    title: t('连接 frps 并确认 frpc'),
    desc: t('在「穿透服务」填写 frps 地址、控制端口与认证 token，确认 frpc 版本后点「应用并重启」。'),
    to: '/frpc',
    action: t('去穿透服务'),
  },
  {
    title: t('添加域名'),
    desc: t('在「域名管理」填主域名、附加域名、后端地址（如 127.0.0.1:8080），选择「自动签发」或「自定义上传」。'),
    to: '/domains',
    action: t('去域名管理'),
  },
  {
    title: t('验证 HTTPS'),
    desc: t('域名状态变为「有效」后，FrpCert 已把证书写进 frpc.toml 并重启 frpc，访问 https://你的域名 即可。'),
    to: '/events',
    action: t('看日志列表'),
  },
])

const pageRows = computed(() => [
  {
    name: t('首页'),
    desc: t('frpc 进程、已启用域名、即将过期、异常证书 4 个统计卡 + 最近事件；每 10 秒自动刷新。'),
    to: '/',
  },
  {
    name: t('穿透服务'),
    desc: t('frpc 进程状态与控制、frps 连接与传输/日志配置、代理配置（自动生成 + 自定义代理）、frpc.toml 查看与编辑、frpc 版本与下载源。'),
    to: '/frpc',
  },
  {
    name: t('域名管理'),
    desc: t('域名列表（证书状态、剩余天数、启用开关），行内可续签 / 上传证书 / 详情 / 编辑 / 删除；每 15 秒刷新。'),
    to: '/domains',
  },
  {
    name: t('反代服务'),
    desc: t('可选开启的内置 nginx：HTTP 站点（按域名与路径反代到本机 / 局域网服务）、TCP 端口代理（stream）、nginx 版本与下载源（nginx.org 官方包）、运行状态、nginx.conf 只读预览与日志。'),
    to: '/nginx',
  },
  {
    name: t('系统设置'),
    desc: t('云平台 API 凭证（阿里云 / 腾讯云）、ACME 邮箱与 staging 开关、续签天数与检查间隔、只读启动配置；配置引导与说明在「帮助」页。'),
    to: '/settings',
  },
  {
    name: t('日志列表'),
    desc: t('配置应用、证书签发、frpc 运行等事件；可按级别（信息 / 警告 / 错误）和域名筛选，每 15 秒刷新。'),
    to: '/events',
  },
])

const certStatusRows = computed(() => [
  { label: t('未签发'), desc: t('还没有证书：域名未启用、未配置签发凭证，或签发还没开始。') },
  { label: t('签发中'), desc: t('正在向 Let\'s Encrypt 申请（DNS-01 验证 + 传播检查），期间不要重复点续签。') },
  { label: t('有效'), desc: t('证书在有效期内，且 SAN 覆盖当前配置的域名。') },
  { label: t('即将过期'), desc: t('剩余天数 ≤ 系统设置里的「提前续签天数」，后台会自动续签。') },
  { label: t('已过期'), desc: t('证书已过期；自动签发的域名会立即触发重签，失败会显示错误。') },
  { label: t('错误'), desc: t('最近一次签发失败；旧证书仍然保留，鼠标悬浮可看最后错误，详情见日志列表。') },
])

// 顺序与 .env.example 一致：只保留启动前必须确定的项；其余配置全部在「系统设置」里改
const envRows = computed<EnvRow[]>(() => [
  { name: 'ADMIN_USER', def: 'admin', desc: t('管理员用户名') },
  { name: 'ADMIN_PASSWORD', def: '—', desc: t('管理员密码，支持编码前缀（风格同 Spring Security）：{argon2}$argon2id$...（argon2 哈希，推荐，用 frpcert hash-password 生成）、{noop}明文，或直接写明文（启动时现场哈希）') },
  { name: 'SESSION_SECRET', def: '—', desc: t('≥32 字节随机串（如 openssl rand -hex 32），用于签名会话 Cookie') },
  { name: 'LISTEN_ADDR', def: '0.0.0.0:8100', desc: t('管理页 / API 监听地址') },
  { name: 'DATA_DIR', def: '/data', desc: t('SQLite、证书、frpc.toml、托管 frpc 版本的根目录') },
  { name: 'BASE_PATH', def: '/frpcert', desc: t('访问路径前缀，默认挂在 /frpcert 下；设成 / 可挂到根路径') },
  { name: 'TZ', def: 'Asia/Shanghai', desc: t('容器内时区（主要影响 frpc 日志时间）') },
])

const faqs = computed<FaqItem[]>(() => [
  {
    key: 'ali',
    q: t('点「续签」提示未配置 DNS API 凭证'),
    a: [
      t('自动签发需要所选 DNS 服务商的凭证：阿里云 RAM AK/SK（DNS 权限：DescribeDomainRecords、AddDomainRecord、DeleteDomainRecord）或腾讯云 API 密钥（DNSPod 权限）。'),
      t('到「系统设置 → 云平台 API 凭证」填写并保存即可，立即生效、无需重启。凭证只存在系统设置里，没有环境变量兜底。域名里选择的「DNS 服务商」要和已配置的凭证对应。'),
      t('没有凭证也不影响使用「自定义上传」证书。'),
    ],
  },
  {
    key: 'issue-fail',
    q: t('签发失败，域名状态显示「错误」'),
    a: [
      t('先看域名「详情」里的最后错误，以及「日志列表」里的 error 行；旧证书会被保留，不影响当前服务。'),
      t('常见原因：域名没有接入所选 DNS 服务商（阿里云云解析 / 腾讯云 DNSPod）、API 权限不足、_acme-challenge 的 TXT 记录被占用、Let\'s Encrypt 频率限制。'),
    ],
  },
  {
    key: 'not-issued',
    q: t('证书状态一直是「未签发」'),
    a: [
      t('确认域名已打开「启用」开关，并且已配置签发凭证；域名列表每 15 秒自动刷新一次。'),
      t('如果签发还在进行，状态会显示「签发中」；也可以到「日志列表」看是否有「证书签发成功 / 失败」记录。'),
    ],
  },
  {
    key: 'upload-error',
    q: t('上传自定义证书报错'),
    a: [
      t('错误信息会说明具体原因：不是 PEM / base64 非法、证书已过期、证书 SAN 未覆盖某个域名、证书与私钥不匹配。'),
      t('证书链的第一张必须是叶子证书；SAN 需要覆盖主域名与所有附加域名（支持 *.example.com）。'),
      t('私钥支持 PKCS#8、PKCS#1（RSA PRIVATE KEY）、SEC1（EC PRIVATE KEY）；SEC1 缺公钥字段时可用 openssl pkcs8 -topk8 -nocrypt 转成 PKCS#8。'),
      t('校验失败不会改动已有证书。'),
    ],
  },
  {
    key: 'upload-renew',
    q: t('自定义上传的域名没有「续签」按钮'),
    a: [
      t('这是预期行为：自定义上传的证书不参与自动签发与续签，到期前请在列表行内点「上传」重新上传。'),
      t('想改回自动签发：点「编辑」，勾选「保存时改为自动签发」后保存。'),
    ],
  },
  {
    key: 'base-path',
    q: t('怎么把管理页放到子路径（比如 https://panel.example.com/frpcert/）'),
    a: [
      t('面板默认就挂在 /frpcert（BASE_PATH 默认值）；想放到别的子路径就在 .env 里改 BASE_PATH 并重启，想挂到根路径设 BASE_PATH=/。nginx 的 location /frpcert/ 里用 proxy_pass http://127.0.0.1:8100;（结尾不要加斜杠）。'),
      t('不要用「剥掉前缀」的写法（proxy_pass 结尾带 /）：前端资源是相对路径，剥掉前缀后页面会去找站点根目录下的 /assets。'),
      t('完整示例见本页「部署、备份与迁移 → 子路径部署」。'),
    ],
  },
  {
    key: 'frpc-missing',
    q: t('「frpc 进程」显示未安装 / 未选择版本'),
    a: [
      t('首次使用不会自动下载任何版本：请在「穿透服务」右上角的版本下拉里挑选合适的版本，点「安装并使用」，系统会下载并做 SHA-256 校验与 frpc -v 核对后安装到托管目录 <DATA_DIR>/frpc/versions/<版本>/frpc。'),
      t('之后切换到未安装的版本会自动下载安装；切换到已安装的版本会立即应用并重启。'),
    ],
  },
  {
    key: 'download-slow',
    q: t('下载 frpc 很慢或失败（超时、tunnel error）'),
    a: [
      t('在版本下拉页脚打开「配置下载源」，添加 gh-proxy 加速等镜像源并上移为首选，或恢复默认 GitHub 官方源。'),
      t('如果部署环境有代理，确认 HTTP_PROXY / HTTPS_PROXY / NO_PROXY 正确（出站请求会遵循它们）。'),
      t('「最近应用」和日志里会写明是哪个源、校验文件还是压缩包失败。'),
    ],
  },
  {
    key: 'source-not-github',
    q: t('下载源显示的不是 GitHub（例如本地地址）'),
    a: [
      t('检查是否之前在下拉页脚「配置下载源」里保存过自定义源。'),
      t('打开弹窗点「恢复默认」即可回到内置的 GitHub 官方源。'),
    ],
  },
  {
    key: 'frpc-not-updated',
    q: t('改了域名或设置后 frpc 没有更新'),
    a: [
      t('看「穿透服务」的「最近应用」消息：frpc verify 失败时不会替换现有配置；没有证书的启用域名会被跳过并在消息里列出。'),
      t('也可以点「应用并重启」手动触发一次：生成 frpc.toml → verify → 备份 .bak → 原子替换 → 重启。'),
    ],
  },
  {
    key: 'proxy-conflict',
    q: t('自定义代理保存后没出现在 frpc.toml，或提示冲突'),
    a: [
      t('确认该代理已启用（停用的不会渲染进配置）。'),
      t('名称不能是 web-<数字>（保留给域名管理）；tcpmux 需要 multiplexer = "httpconnect"；https2http 插件需要 crtPath 与 keyPath。'),
      t('域名不能与「域名管理」重复，启用中的自定义代理之间域名 / 端口不能重复，冲突会返回 400/409 并说明被谁占用。'),
    ],
  },
  {
    key: 'login-429',
    q: t('登录返回 429'),
    a: [
      t('5 分钟内失败 5 次会锁定，按提示的 Retry-After 秒数等待即可；重启服务会清空进程内计数。'),
    ],
  },
  {
    key: 'untrusted',
    q: t('浏览器提示证书不受信任'),
    a: [
      t('多半是还在 staging 环境签的证书。到「系统设置」关闭「使用 staging 测试环境」，再到「域名管理」对域名点「续签」强制重签。'),
    ],
  },
  {
    key: 'cloud-sync',
    q: t('证书续签后会自动同步到阿里云 CDN / SLB 或腾讯云 CDN / CLB 吗？'),
    a: [
      t('会——只要在「域名管理」对应域名行内点「同步」添加并启用了同步目标。证书签发、续签或上传成功后会自动把最新证书（证书链 + 私钥）上传并绑定到这些目标；也可以点「立即同步」手动触发。'),
      t('同步目标支持：阿里云 CDN（SetCdnDomainSSLCertificate）、阿里云 SLB（UploadServerCertificate + SetListenerAttribute）、腾讯云 CDN（UpdateCertificate）、腾讯云 CLB（UploadCertificate + ModifyListener）。'),
      t('在「系统设置 → 云平台 API 凭证」里填写对应云平台的密钥并保存（立即生效，凭证只存系统设置）；私钥不会出现在日志、事件或接口返回里。'),
      t('不推送到云厂商的「证书中心 / 证书管理」托管列表，也不支持其他云平台；同步失败会在目标状态和事件日志里显示原因，不影响本地证书与 frpc。'),
    ],
  },
  {
    key: 'logs',
    q: t('需要看更详细的日志'),
    a: [
      t('容器部署：docker logs -f frpcert。frpc 的输出会以 target=frpc 转发，其中的 token 会被替换为 <redacted>。'),
    ],
  },
])

// ── 配置在哪改（速查）──────────────────────────────────────────────

const whereRows = computed(() => [
  { label: t('frps 连接、token、传输与日志'), where: t('穿透服务'), to: '/frpc' },
  { label: t('frpc 版本、下载源、自定义代理'), where: t('穿透服务'), to: '/frpc' },
  { label: t('nginx 版本、下载源'), where: t('反代服务'), to: '/nginx' },
  { label: t('域名、后端地址、DNS 服务商、证书上传'), where: t('域名管理'), to: '/domains' },
  { label: t('证书同步目标（阿里云 / 腾讯云 CDN、SLB、CLB）'), where: t('域名管理 → 行内「同步」'), to: '/domains' },
  { label: t('云平台 API 凭证、ACME、续签、检查间隔、通知与日志保留'), where: t('系统设置'), to: '/settings' },
  { label: t('监听地址、访问路径、数据目录、管理员账号'), where: t('.env（改完重启）'), to: '' },
])

// ── 配置引导（实时状态）────────────────────────────────────────────

const guideLoading = ref(true)
const guideError = ref('')
const guideSettings = ref<SettingsView | null>(null)
const guideOverview = ref<OverviewLite | null>(null)

function dnsProviderName(id: string): string {
  return id === 'tencent' ? t('腾讯云 DNSPod') : t('阿里云云解析')
}

const guideSteps = computed<GuideStep[]>(() => {
  const data = guideSettings.value
  const frpc = guideOverview.value?.frpc
  const domains = guideOverview.value?.domains
  const providerReady = data?.env.cert_provider_ready ?? false
  const dnsProviders = (data?.env.dns_providers ?? []).map(dnsProviderName)

  const frpsDone = Boolean(data && data.frps.server_addr && data.frps.auth_token_set)
  const frpsPartial = Boolean(data && data.frps.server_addr && !data.frps.auth_token_set)
  const frpcRunning = Boolean(frpc?.running)
  const domainTotal = domains?.total ?? 0
  const renewDays = data?.renew.days_before ?? 30

  return [
    {
      key: 'env',
      title: t('部署环境与管理员'),
      desc: t('管理员账号密码、会话密钥、监听地址、数据目录与访问路径在 .env 里设置，改完需要重启；其余配置都在「系统设置」里改。'),
      state: 'done',
      stateText: t('已就绪'),
    },
    {
      key: 'frps',
      title: t('连接 frps 服务器'),
      desc: frpsDone
        ? t('已配置 {0}，认证 token 已设置。', [
            `${data?.frps.server_addr}:${data?.frps.server_port}`,
          ])
        : frpsPartial
          ? t('已填服务器地址 {0}，但还没设置认证 token。', [
              String(data?.frps.server_addr ?? ''),
            ])
          : t('在「穿透服务」填写 frps 地址、控制端口与认证 token。'),
      state: frpsDone ? 'done' : frpsPartial ? 'warn' : 'todo',
      stateText: frpsDone ? t('已完成') : frpsPartial ? t('缺少 token') : t('待配置'),
      action: { label: t('去穿透服务'), to: '/frpc' },
    },
    {
      key: 'frpc',
      title: t('frpc 版本与进程'),
      desc: frpcRunning
        ? t('frpc {0} 正在运行。', [frpc?.version ?? t('版本未知')])
        : frpc?.installed
          ? t('frpc {0} 已安装但未运行，点「应用并重启」启动。', [frpc.selected_version])
          : frpc?.selected_version
            ? t('frpc {0} 尚未安装，应用或重启时会自动下载安装。', [frpc.selected_version])
            : t('尚未选择 frpc 版本：到「穿透服务」页从版本下拉里挑选并下载合适的版本。'),
      state: frpcRunning ? 'done' : 'todo',
      stateText: frpcRunning
        ? t('运行中')
        : frpc?.installed
          ? t('未运行')
          : frpc?.selected_version
            ? t('未安装')
            : t('未选择版本'),
      action: { label: t('去穿透服务'), to: '/frpc' },
    },
    {
      key: 'domains',
      title: t('添加域名'),
      desc:
        domainTotal > 0
          ? t('共 {0} 个域名，已启用 {1} 个{2}。', [
              domainTotal,
              domains?.enabled ?? 0,
              (domains?.error ?? 0) + (domains?.expired ?? 0) > 0
                ? t('，其中 {0} 个证书异常', [
                    (domains?.error ?? 0) + (domains?.expired ?? 0),
                  ])
                : '',
            ])
          : t('在「域名管理」添加要反代的域名与后端地址；也可以先添加自定义代理。'),
      state:
        domainTotal === 0
          ? 'todo'
          : (domains?.error ?? 0) + (domains?.expired ?? 0) > 0
            ? 'warn'
            : 'done',
      stateText:
        domainTotal === 0
          ? t('待添加')
          : (domains?.error ?? 0) + (domains?.expired ?? 0) > 0
            ? t('有异常')
            : t('已完成'),
      action: { label: t('去域名管理'), to: '/domains' },
    },
    {
      key: 'dns-provider',
      title: t('证书签发凭证（云平台 API）'),
      desc: providerReady
        ? t('已配置 {0}，自动签发与续签可用（域名里需选择对应的 DNS 服务商）。', [
            dnsProviders.join('、') || t('签发凭证'),
          ])
        : t('在「系统设置 → 云平台 API 凭证」填写阿里云 AK/SK（阿里云云解析）和/或腾讯云 SecretId/SecretKey（腾讯云 DNSPod）并保存，立即生效；未配置时自动签发不可用，自定义上传证书不受影响。'),
      state: providerReady ? 'done' : 'todo',
      stateText: providerReady ? t('已配置') : t('未配置'),
      action: { label: t('去系统设置'), to: '/settings' },
    },
    {
      key: 'acme',
      title: t('签发环境与续签策略'),
      desc: data?.acme.staging
        ? t('当前是 staging 测试环境（证书不受浏览器信任）；确认链路可用后在「系统设置」关闭。')
        : t('正式环境签发；证书剩余天数 ≤ {0} 天时自动续签。', [renewDays]),
      state: data?.acme.staging ? 'warn' : 'done',
      stateText: data?.acme.staging ? t('staging 中') : t('已配置'),
      action: { label: t('去系统设置'), to: '/settings' },
    },
  ]
})

const doneCount = computed(() => guideSteps.value.filter((step) => step.state === 'done').length)

function stepTagType(state: StepState): 'success' | 'warning' | 'default' {
  if (state === 'done') return 'success'
  if (state === 'warn') return 'warning'
  return 'default'
}

async function loadGuide() {
  guideLoading.value = true
  try {
    const [settingsRes, overviewRes] = await Promise.all([
      http.get<SettingsView>('/settings'),
      http.get<OverviewLite>('/overview').catch(() => null),
    ])
    guideSettings.value = settingsRes.data
    guideOverview.value = overviewRes?.data ?? null
    guideError.value = ''
  } catch {
    guideError.value = t('引导状态加载失败，可刷新页面重试。')
  } finally {
    guideLoading.value = false
  }
}

const query = ref('')
const expanded = reactive<Record<string, boolean>>({ 'ali': true, 'issue-fail': true })

const filteredFaqs = computed(() => {
  const keyword = query.value.trim().toLowerCase()
  if (!keyword) return faqs.value
  return faqs.value.filter((item) => {
    const text = `${item.q} ${item.a.join(' ')}`.toLowerCase()
    return text.includes(keyword)
  })
})

function isOpen(key: string): boolean {
  if (query.value.trim()) return true
  return Boolean(expanded[key])
}

function toggle(key: string) {
  expanded[key] = !expanded[key]
}

// ── 目录高亮 ───────────────────────────────────────────────────────

const activeId = ref('intro')
let observer: IntersectionObserver | null = null

function scrollToSection(id: string) {
  activeId.value = id
  const el = document.getElementById(id)
  if (!el) return
  el.scrollIntoView({ behavior: 'smooth', block: 'start' })
}

onMounted(() => {
  void loadGuide()
  if (typeof IntersectionObserver === 'undefined') return
  observer = new IntersectionObserver(
    (entries) => {
      const visible = entries
        .filter((entry) => entry.isIntersecting)
        .sort((a, b) => a.boundingClientRect.top - b.boundingClientRect.top)
      if (visible.length > 0) activeId.value = visible[0].target.id
    },
    { rootMargin: '-8% 0px -70% 0px', threshold: 0 },
  )
  for (const item of toc.value) {
    const el = document.getElementById(item.id)
    if (el) observer.observe(el)
  }
})

onUnmounted(() => {
  observer?.disconnect()
  observer = null
})
</script>

<template>
  <n-el class="page">
    <!-- 顶部简介 -->
    <n-card class="hero">
      <n-el class="hero-main">
        <n-el class="hero-title">{{ $t('FrpCert 使用帮助') }}</n-el>
        <n-el tag="p" class="hero-desc">
          {{ $t('FrpCert 是给 frpc 用的域名、证书与 HTTPS 代理管理面板：在页面上添加域名和后端地址， 自动申请 / 续签 Let\'s Encrypt 证书（DNS-01，阿里云云解析 / 腾讯云 DNSPod），可把证书 自动同步到阿里云 / 腾讯云 CDN、SLB、CLB，并自动生成') }}
          <n-text code>frpc.toml</n-text> {{ $t('守护 frpc 进程。') }}
        </n-el>
        <n-el class="hero-tags">
          <n-tag size="small" :bordered="false" type="success">{{ $t('自动签发 / 续签') }}</n-tag>
          <n-tag size="small" :bordered="false" type="info">{{ $t('自定义上传证书') }}</n-tag>
          <n-tag size="small" :bordered="false">{{ $t('frpc 版本管理') }}</n-tag>
          <n-tag size="small" :bordered="false">{{ $t('自定义代理') }}</n-tag>
        </n-el>
      </n-el>
      <n-el class="hero-actions">
        <n-button type="primary" @click="scrollToSection('guide')">{{ $t('查看配置引导') }}</n-button>
        <n-button @click="router.push('/domains')">{{ $t('添加域名') }}</n-button>
      </n-el>
    </n-card>

    <n-el class="help-grid">
      <!-- 目录 -->
      <n-el tag="nav" class="toc" :aria-label="$t('帮助目录')">
        <n-el class="toc-title">{{ $t('目录') }}</n-el>
        <n-el tag="button"
          v-for="item in toc"
          :key="item.id"
          type="button"
          class="toc-item"
          :class="{ active: activeId === item.id }"
          @click="scrollToSection(item.id)"
        >
          {{ item.title }}
        </n-el>
      </n-el>

      <!-- 正文 -->
      <n-el class="content">
        <n-el tag="section" id="intro" class="section">
          <n-el tag="h2" class="section-title">
            {{ $t('这是什么') }}
            <InfoTip :text="$t('先弄清楚它管什么、不管什么，再动手配置。\n更完整的说明见仓库 README.md 与 docs/PROGRESS.md。')" />
          </n-el>
          <n-card>
            <n-el class="two-col">
              <n-el>
                <n-el class="col-title">{{ $t('它会替你做') }}</n-el>
                <n-el tag="ul" class="list">
                  <n-el tag="li">{{ $t('为每个域名生成一个 frpc 的 HTTPS 代理（名称默认') }} <n-text code>web-&lt;id&gt;</n-text>{{ $t('，可在域名里自定义），把 frps 收到的 HTTPS 流量转发到你填的后端地址。') }}</n-el>
                  <n-el tag="li">{{ $t('用 Let\'s Encrypt + DNS-01（阿里云云解析 / 腾讯云 DNSPod）自动申请证书，剩余天数低于阈值时自动续签。') }}</n-el>
                  <n-el tag="li">{{ $t('按域名的「同步目标」把证书自动上传并绑定到阿里云 CDN / SLB、腾讯云 CDN / CLB。') }}</n-el>
                  <n-el tag="li">{{ $t('接受你自己上传的证书链与私钥（校验通过后原子落盘）。') }}</n-el>
                  <n-el tag="li">{{ $t('按数据库生成') }} <n-text code>frpc.toml</n-text> → <n-text code>frpc verify</n-text> {{ $t('→ 备份 → 原子替换 → 仅代理变化时') }} <n-text code>frpc reload</n-text> {{ $t('热重载，通用配置或证书变化时重启 frpc，失败自动回滚。') }}</n-el>
                  <n-el tag="li">{{ $t('守护 frpc 进程：意外退出时按退避策略自动重启。') }}</n-el>
                  <n-el tag="li">{{ $t('下载、校验、安装、切换 frpc 版本。') }}</n-el>
                </n-el>
              </n-el>
              <n-el>
                <n-el class="col-title">{{ $t('它不会做') }}</n-el>
                <n-el tag="ul" class="list">
                  <n-el tag="li">{{ $t('不管理 frps（frps 仍需你自己部署，例如在阿里云 ECS 上）。') }}</n-el>
                  <n-el tag="li">{{ $t('不把控件的证书同步到云厂商「证书中心 / 证书管理」托管列表或其他云平台（仅支持阿里云 CDN / SLB、腾讯云 CDN / CLB）。') }}</n-el>
                  <n-el tag="li">{{ $t('DNS 服务商仅支持阿里云云解析与腾讯云 DNSPod，不支持其他服务商。') }}</n-el>
                  <n-el tag="li">{{ $t('不替自定义代理里的自有证书签发或续期。') }}</n-el>
                  <n-el tag="li">{{ $t('不支持多管理员 / 多用户。') }}</n-el>
                </n-el>
              </n-el>
            </n-el>
          </n-card>
        </n-el>

        <n-el tag="section" id="quickstart" class="section">
          <n-el tag="h2" class="section-title">{{ $t('五步上手') }}</n-el>
          <n-card>
            <n-el class="steps">
              <n-el v-for="(step, index) in quickSteps" :key="step.title" class="step">
                <n-el class="step-index">{{ index + 1 }}</n-el>
                <n-el class="step-body">
                  <n-el class="step-title">{{ step.title }}</n-el>
                  <n-el class="step-desc">{{ step.desc }}</n-el>
                </n-el>
                <n-button
                  v-if="step.to"
                  size="small"
                  quaternary
                  class="step-action"
                  @click="router.push(step.to)"
                >
                  {{ step.action }} →
                </n-button>
              </n-el>
            </n-el>
            <n-alert type="info" :bordered="false" class="section-alert">
              <template #header>{{ $t('建议先在 staging 环境验证') }}</template>
              {{ $t('首次接入时在「系统设置」里打开 staging（') }}<n-text code>acme.staging</n-text>{{ $t('），确认签发链路通了再切正式环境； staging 证书不受浏览器信任，属正常现象。') }}
            </n-alert>
          </n-card>
        </n-el>

        <n-el tag="section" id="guide" class="section">
          <n-el tag="h2" class="section-title">
            {{ $t('配置引导') }}
            <InfoTip :text="$t('按顺序完成下面 6 步即可跑通「域名 → 自动签发证书 → frpc 反代」。\n灰色项可以稍后再配；带「去…」的步骤在别的页面完成。')" />
          </n-el>
          <n-card>
            <n-empty v-if="guideError" :description="guideError" />
            <template v-else>
              <n-el class="guide-head">
                <n-el tag="span" class="guide-summary">
                  {{ $t('按顺序完成下面步骤即可跑通「域名 → 自动签发证书 → frpc 反代」；灰色项可以稍后再配，带「去…」的步骤在别的页面完成。') }}
                </n-el>
                <n-tag
                  v-if="!guideLoading && guideSettings"
                  size="small"
                  :bordered="false"
                  :type="doneCount === guideSteps.length ? 'success' : 'info'"
                >
                  {{ $t('已完成') }} {{ doneCount }} / {{ guideSteps.length }}
                </n-tag>
              </n-el>
              <n-el class="guide">
                <n-el
                  v-for="(step, index) in guideSteps"
                  :key="step.key"
                  class="guide-step"
                  :class="step.state"
                >
                  <n-el class="guide-index">{{ index + 1 }}</n-el>
                  <n-el class="guide-body">
                    <n-el class="guide-title">
                      {{ step.title }}
                      <n-tag size="small" :bordered="false" :type="stepTagType(step.state)">
                        {{ step.stateText }}
                      </n-tag>
                    </n-el>
                    <n-el class="guide-desc">{{ step.desc }}</n-el>
                  </n-el>
                  <n-button
                    v-if="step.action"
                    size="small"
                    quaternary
                    class="guide-action"
                    @click="router.push(step.action.to)"
                  >
                    {{ step.action.label }} →
                  </n-button>
                </n-el>
              </n-el>

              <n-el class="sub-title">{{ $t('配置在哪改') }}</n-el>
              <n-el class="where-list">
                <n-el v-for="row in whereRows" :key="row.label" class="where-row">
                  <n-el tag="span" class="where-label">{{ row.label }}</n-el>
                  <n-button
                    v-if="row.to"
                    text
                    type="primary"
                    size="small"
                    @click="router.push(row.to)"
                  >
                    {{ row.where }} →
                  </n-button>
                  <n-el tag="span" v-else class="where-static">{{ row.where }}</n-el>
                </n-el>
              </n-el>

              <n-el class="sub-title">{{ $t('系统设置项说明') }}</n-el>
              <n-el class="table-wrap">
                <n-el tag="table" class="table">
                  <n-el tag="thead">
                    <n-el tag="tr">
                      <n-el tag="th" style="width: 180px">{{ $t('设置项') }}</n-el>
                      <n-el tag="th">{{ $t('说明') }}</n-el>
                    </n-el>
                  </n-el>
                  <n-el tag="tbody">
                    <n-el tag="tr">
                      <n-el tag="td">{{ $t('云平台 API 凭证') }}</n-el>
                      <n-el tag="td">
                        {{ $t('用于 Let\'s Encrypt 的 DNS-01 解析（阿里云云解析 / 腾讯云 DNSPod）以及把证书同步到阿里云 CDN/SLB、腾讯云 CDN/CLB。保存后立即生效，无需重启；密钥只写不读，页面不会回显已保存的值。') }}
                        <n-el tag="br" />
                        {{ $t('阿里云云解析需要') }} <n-text code>DescribeDomainRecords</n-text> / <n-text code>AddDomainRecord</n-text> / <n-text code>DeleteDomainRecord</n-text>{{ $t('（有') }} <n-text code>GetMainDomainName</n-text> {{ $t('更好），CDN 证书同步用') }} <n-text code>cdn:SetCdnDomainSSLCertificate</n-text>{{ $t('、SLB 证书同步用') }} <n-text code>UploadServerCertificate</n-text> / <n-text code>SetListenerAttribute</n-text>{{ $t('（按需授权）。') }}
                        <n-el tag="br" />
                        {{ $t('腾讯云 DNSPod 需要') }} <n-text code>DescribeDomain</n-text> / <n-text code>DescribeRecordList</n-text> / <n-text code>CreateRecord</n-text> / <n-text code>DeleteRecord</n-text>{{ $t('，CDN / CLB 证书同步按需授权。填写完整的一家即可自动签发，不用两家都配。') }}
                      </n-el>
                    </n-el>
                    <n-el tag="tr">
                      <n-el tag="td">{{ $t('账户邮箱（选填）') }}</n-el>
                      <n-el tag="td">
                        {{ $t('用于 Let\'s Encrypt 账户注册与到期提醒；留空也能签发，只是收不到到期通知。首次签发时自动创建 ACME 账户（存放在') }} <n-text code>data/acme/</n-text>{{ $t('），无需手动注册。') }}
                      </n-el>
                    </n-el>
                    <n-el tag="tr">
                      <n-el tag="td">{{ $t('使用 staging 测试环境') }}</n-el>
                      <n-el tag="td">
                        {{ $t('staging 证书不受浏览器信任，仅用于调试签发链路，不占用正式环境配额。切换 staging / 正式环境后，需要到「域名管理」对域名点「续签」强制重新签发，才会换成新环境的证书。') }}
                      </n-el>
                    </n-el>
                    <n-el tag="tr">
                      <n-el tag="td">{{ $t('提前续签天数') }}</n-el>
                      <n-el tag="td">
                        {{ $t('证书剩余天数 ≤ 该值时自动续签；默认 30 天，可在 1–365 之间调整。仅对「自动签发」的域名生效，自定义上传的证书不会自动续签，到期前需重新上传。Let\'s Encrypt 证书有效期 90 天，建议不要小于 7 天。') }}
                      </n-el>
                    </n-el>
                    <n-el tag="tr">
                      <n-el tag="td">{{ $t('检查间隔') }}</n-el>
                      <n-el tag="td">
                        {{ $t('后台调度器按该间隔检查所有启用的域名（缺证书 / 即将过期 / 上次失败 / SAN 变化时自动签发）。保存后立即生效，调度器会按新间隔重新计时，无需重启。') }}
                      </n-el>
                    </n-el>
                    <n-el tag="tr">
                      <n-el tag="td">{{ $t('Webhook 通知地址') }}</n-el>
                      <n-el tag="td">
                        {{ $t('填写群机器人地址即可在关键事件发生时收到推送：') }}<n-text strong>{{ $t('所有错误事件') }}</n-text>{{ $t('（证书签发 / 续签失败、云平台同步失败、frpc 应用或重启失败等）、') }}<n-text strong>{{ $t('证书签发成功') }}</n-text>{{ $t('、') }}<n-text strong>{{ $t('证书到期提醒') }}</n-text>{{ $t('（到期前 7 天内每天一条，含已过期；自定义上传证书也会提醒）。') }}
                        <n-el tag="br" />
                        {{ $t('支持企业微信、钉钉、飞书群机器人（按地址自动识别消息格式，钉钉机器人若启用关键词校验请把') }} <n-text code>FrpCert</n-text> {{ $t('设为关键词）与通用 JSON Webhook（POST') }} <n-text code>{"source":"frpcert","level":"error","title":"...","message":"...","text":"...","timestamp":"..."}</n-text>{{ $t('）。地址只写不读，保存后页面不回显；可用「发送测试通知」验证配置。通知发送失败只记一条 warn 日志，不会重复轰炸。') }}
                      </n-el>
                    </n-el>
                    <n-el tag="tr">
                      <n-el tag="td">{{ $t('事件日志保留天数') }}</n-el>
                      <n-el tag="td">
                        {{ $t('超过保留天数的事件日志由后台自动清理（启动时立即清理一次，之后每 6 小时检查；默认 90 天，可设 1–3650 天）。清理结果本身也会记一条日志。') }}
                      </n-el>
                    </n-el>
                    <n-el tag="tr">
                      <n-el tag="td">{{ $t('启动配置（.env）') }}</n-el>
                      <n-el tag="td">
                        {{ $t('监听地址、访问路径、数据目录、管理员账号等启动前就需要的参数来自环境变量（.env），面板只读，修改后需要重启 FrpCert。其余配置（云平台凭证、ACME、续签、检查间隔等）都在系统设置里直接修改。') }}
                      </n-el>
                    </n-el>
                  </n-el>
                </n-el>
              </n-el>
            </template>
          </n-card>
        </n-el>

        <n-el tag="section" id="pages" class="section">
          <n-el tag="h2" class="section-title">{{ $t('页面导览') }}</n-el>
          <n-card>
            <n-el class="table-wrap">
              <n-el tag="table" class="table">
              <n-el tag="thead">
                <n-el tag="tr">
                  <n-el tag="th" style="width: 120px">{{ $t('页面') }}</n-el>
                  <n-el tag="th">{{ $t('做什么') }}</n-el>
                </n-el>
              </n-el>
              <n-el tag="tbody">
                <n-el tag="tr" v-for="row in pageRows" :key="row.name">
                  <n-el tag="td">
                    <n-button text type="primary" size="small" @click="router.push(row.to)">
                      {{ row.name }}
                    </n-button>
                  </n-el>
                  <n-el tag="td">{{ row.desc }}</n-el>
                </n-el>
              </n-el>
            </n-el>
            </n-el>
            <n-el class="note">
              {{ $t('页面标题旁的「?」图标是悬浮说明，鼠标停上去可以看到该页面的详细解释。') }}
            </n-el>
          </n-card>
        </n-el>

        <n-el tag="section" id="certs" class="section">
          <n-el tag="h2" class="section-title">
            {{ $t('证书：自动签发与自定义上传') }}
            <InfoTip :text="$t('两种方式二选一，随时可以在域名列表里切换。\n自定义上传的证书不会自动续签。')" />
          </n-el>
          <n-card>
            <n-el class="table-wrap">
              <n-el tag="table" class="table">
              <n-el tag="thead">
                <n-el tag="tr">
                  <n-el tag="th" style="width: 130px">{{ $t('对比项') }}</n-el>
                  <n-el tag="th">{{ $t('自动签发（Let\'s Encrypt）') }}</n-el>
                  <n-el tag="th">{{ $t('自定义上传') }}</n-el>
                </n-el>
              </n-el>
              <n-el tag="tbody">
                <n-el tag="tr">
                  <n-el tag="td">{{ $t('前提') }}</n-el>
                  <n-el tag="td">{{ $t('在「系统设置 → 云平台 API 凭证」填写所选 DNS 服务商的凭证：阿里云 AK/SK 或腾讯云 SecretId / SecretKey') }}</n-el>
                  <n-el tag="td">{{ $t('手上有 PEM 格式的证书链与私钥') }}</n-el>
                </n-el>
                <n-el tag="tr">
                  <n-el tag="td">{{ $t('有效期') }}</n-el>
                  <n-el tag="td">{{ $t('90 天') }}</n-el>
                  <n-el tag="td">{{ $t('取决于你上传的证书') }}</n-el>
                </n-el>
                <n-el tag="tr">
                  <n-el tag="td">{{ $t('续签') }}</n-el>
                  <n-el tag="td">{{ $t('剩余天数 ≤ 阈值时后台自动续签；也可手动点「续签」') }}</n-el>
                  <n-el tag="td">{{ $t('不自动续签，到期前需重新上传') }}</n-el>
                </n-el>
                <n-el tag="tr">
                  <n-el tag="td">{{ $t('入口') }}</n-el>
                  <n-el tag="td">{{ $t('新增域名时选「自动签发」') }}</n-el>
                  <n-el tag="td">{{ $t('新增域名时选「自定义上传」，或列表行内点「上传」替换 / 切换') }}</n-el>
                </n-el>
                <n-el tag="tr">
                  <n-el tag="td">{{ $t('切换') }}</n-el>
                  <n-el tag="td" colspan="2">{{ $t('上传证书会把该域名切到「自定义上传」；在「编辑」里勾选「保存时改为自动签发」可切回') }}</n-el>
                </n-el>
              </n-el>
            </n-el>
            </n-el>

            <n-el class="sub-title">{{ $t('上传时的校验') }}</n-el>
            <n-el tag="ul" class="list">
              <n-el tag="li">{{ $t('证书链与私钥必须是合法 PEM；证书链第一张必须是叶子证书（可含中间证书）。') }}</n-el>
              <n-el tag="li">{{ $t('证书不能在有效期内过期，且 SAN 必须覆盖主域名与全部附加域名（支持') }} <n-text code>*.example.com</n-text>{{ $t('）。') }}</n-el>
              <n-el tag="li">{{ $t('证书与私钥必须是一对：支持 PKCS#8、PKCS#1（') }}<n-text code>RSA PRIVATE KEY</n-text>{{ $t('）、') }}SEC1{{ $t('（') }}<n-text code>EC PRIVATE KEY</n-text>{{ $t('）。') }}</n-el>
              <n-el tag="li">{{ $t('通过后原子写入') }} <n-text code>&lt;DATA_DIR&gt;/certs/&lt;{{ $t('域名') }}&gt;/</n-text>{{ $t('（私钥 0600）并自动重新应用 frpc；校验失败不会改动现有证书。') }}</n-el>
            </n-el>

            <n-el class="sub-title">{{ $t('证书状态含义') }}</n-el>
            <n-el class="table-wrap">
              <n-el tag="table" class="table">
              <n-el tag="thead">
                <n-el tag="tr">
                  <n-el tag="th" style="width: 110px">{{ $t('状态') }}</n-el>
                  <n-el tag="th">{{ $t('含义') }}</n-el>
                </n-el>
              </n-el>
              <n-el tag="tbody">
                <n-el tag="tr" v-for="row in certStatusRows" :key="row.label">
                  <n-el tag="td">{{ row.label }}</n-el>
                  <n-el tag="td">{{ row.desc }}</n-el>
                </n-el>
              </n-el>
            </n-el>
            </n-el>
          </n-card>
        </n-el>

        <n-el tag="section" id="frpc" class="section">
          <n-el tag="h2" class="section-title">{{ $t('frpc：版本、下载源与自定义代理') }}</n-el>
          <n-card>
            <n-el class="sub-title">{{ $t('配置变更流程') }}</n-el>
            <n-el class="flow">
              <n-el tag="span" class="flow-item">{{ $t('按数据库生成 frpc.toml') }}</n-el>
              <n-el tag="span" class="flow-arrow">→</n-el>
              <n-el tag="span" class="flow-item">frpc verify</n-el>
              <n-el tag="span" class="flow-arrow">→</n-el>
              <n-el tag="span" class="flow-item">{{ $t('备份 frpc.toml.bak') }}</n-el>
              <n-el tag="span" class="flow-arrow">→</n-el>
              <n-el tag="span" class="flow-item">{{ $t('原子替换') }}</n-el>
              <n-el tag="span" class="flow-arrow">→</n-el>
              <n-el tag="span" class="flow-item">{{ $t('热重载 / 重启 frpc（失败回滚）') }}</n-el>
            </n-el>
            <n-el class="note">
              {{ $t('任何一步失败都不会动现有配置和进程；错误会显示在「最近应用」和日志列表里。') }}
            </n-el>

            <n-el class="sub-title">{{ $t('版本管理') }}</n-el>
            <n-el tag="ul" class="list">
              <n-el tag="li">{{ $t('所有 frpc 都从托管目录') }} <n-text code>&lt;DATA_DIR&gt;/frpc/versions/&lt;x.y.z&gt;/frpc</n-text> {{ $t('运行。') }}</n-el>
              <n-el tag="li">{{ $t('在「frpc 进程」卡片的版本下拉里可以安装、切换、卸载版本，也可以手动输入任意') }} <n-text code>x.y.z</n-text>{{ $t('。') }}</n-el>
              <n-el tag="li">{{ $t('选中未安装的版本后，点「应用并重启」会自动下载 → SHA-256 校验 → 解压 →') }} <n-text code>frpc -v</n-text> {{ $t('核对版本 → 原子安装 → 启动。') }}</n-el>
              <n-el tag="li">{{ $t('版本下拉页脚的「配置下载源」可以维护多条有序源（按顺序回退），内置 GitHub 官方与 gh-proxy 加速预设，可一键恢复默认。') }}</n-el>
              <n-el tag="li">{{ $t('只需要配「下载源」（例如') }} <n-text code>https://github.com/fatedier/frp/releases</n-text>{{ $t('），版本列表和下载地址都由它自动推导。') }}</n-el>
            </n-el>

            <n-el class="sub-title">{{ $t('自定义代理') }}</n-el>
            <n-el tag="ul" class="list">
              <n-el tag="li">{{ $t('用于「域名管理」表达不了的代理：TCP / UDP 端口映射、tcpmux、自带证书路径的 https2http 等。') }}</n-el>
              <n-el tag="li">{{ $t('每条是一个完整的') }} <n-text code>[[proxies]]</n-text> {{ $t('TOML 块，原样写入') }} <n-text code>frpc.toml</n-text>{{ $t('；名称') }} <n-text code>{{ $t('web-&lt;数字&gt;') }}</n-text> {{ $t('保留给域名管理的默认命名，自定义名称也不能与域名或其它自定义代理重名。') }}</n-el>
              <n-el tag="li">{{ $t('穿透服务页的「代理配置」卡片把写入') }} <n-text code>frpc.toml</n-text> {{ $t('的') }} <n-text code>[[proxies]]</n-text> {{ $t('列在同一张列表里，用标签区分：') }}<n-text code>{{ $t('自动生成') }}</n-text> {{ $t('由「域名管理」里启用且证书文件存在的域名生成（https + https2http），') }}<n-text code>{{ $t('自定义') }}</n-text> {{ $t('用于 TCP / UDP、tcpmux、自有证书 https2http 等。标签与类型标签（') }}<n-text code>https</n-text> / <n-text code>https2http</n-text> / <n-text code>tcpmux</n-text> {{ $t('…）排在代理名右侧一起显示。') }}</n-el>
              <n-el tag="li">{{ $t('自动生成代理可以在这里「启用 / 停用」，状态与「域名管理」里的启用记录同步；代理名称、后端地址、SAN、Host 改写与证书仍需到「域名管理」修改。自定义代理支持新增 / 编辑 / 启用停用 / 删除，操作按钮统一在每行右侧。两类代理的启停与增删改都会重新生成配置：仅代理变化时用') }} <n-text code>frpc reload</n-text> {{ $t('热重载（不重启进程、不断开已有连接），通用配置或证书变化时重启 frpc。') }}</n-el>
              <n-el tag="li">{{ $t('热重载依赖 frpc 内置的 admin API（') }}<n-text code>frpc.toml</n-text> {{ $t('里的') }} <n-text code>webServer.*</n-text>{{ $t('，由 FrpCert 自动生成、仅监听') }} <n-text code>127.0.0.1</n-text>{{ $t('，密码由') }} <n-text code>SESSION_SECRET</n-text> {{ $t('派生并在界面中脱敏为') }} <n-text code>&lt;redacted&gt;</n-text>{{ $t('）；热重载失败会自动回退为重启。') }}</n-el>
              <n-el tag="li">{{ $t('点击「frpc 客户端配置」卡片右上角的') }} <n-text code>frpc.toml</n-text> {{ $t('可打开弹窗查看 / 编辑整份配置（') }}<n-text code>auth.token</n-text> {{ $t('与') }} <n-text code>webServer.password</n-text> {{ $t('脱敏为') }} <n-text code>&lt;redacted&gt;</n-text>{{ $t('，保持脱敏或留空表示不修改）：点「解析到界面」把配置解析回上方表单与自定义代理（不立即应用），点「解析并应用」会解析后校验并按需热重载 / 重启 frpc；非受管的') }} <n-text code>[[proxies]]</n-text> {{ $t('会同步为自定义代理，受管代理由域名管理维护，只提示差异不回写。') }}</n-el>
            </n-el>
          </n-card>
        </n-el>

        <n-el tag="section" id="nginx" class="section">
          <n-el tag="h2" class="section-title">
            {{ $t('反代服务：按路径反代与 TCP 端口代理') }}
            <InfoTip :text="$t('内置 nginx 是可选功能（默认关闭）。开启后由 FrpCert 生成并守护 nginx 配置，不需要再单独部署 nginx 容器；TLS 仍由 frpc 终止，nginx 只监听本机回环的 HTTP 端口与各 TCP 代理的监听地址。')" />
          </n-el>
          <n-card>
            <n-el class="sub-title">{{ $t('工作方式') }}</n-el>
            <n-el class="flow">
              <n-el tag="span" class="flow-item">{{ $t('启用内置 nginx') }}</n-el>
              <n-el tag="span" class="flow-arrow">→</n-el>
              <n-el tag="span" class="flow-item">{{ $t('frpc.toml 中站点域名改指 127.0.0.1:18080') }}</n-el>
              <n-el tag="span" class="flow-arrow">→</n-el>
              <n-el tag="span" class="flow-item">{{ $t('nginx 按域名 + 路径转发到后端') }}</n-el>
            </n-el>
            <n-el tag="ul" class="list">
              <n-el tag="li">{{ $t('内置 nginx 在「反代服务」页右上角用开关启用 / 停用，默认关闭；停用后进程立即停止，所有域名恢复为 frpc 直连「域名管理」里的后端地址。') }}</n-el>
              <n-el tag="li">{{ $t('启用后，只要某个域名在「反代服务」里有') }}<n-text strong>{{ $t('启用中的 HTTP 站点') }}</n-text>{{ $t('，frpc 对该域名的') }} <n-text code>https2http</n-text> {{ $t('后端就改为') }} <n-text code>{{ $t('127.0.0.1:HTTP端口') }}</n-text>{{ $t('（默认 18080，只绑定回环，可在页面修改），并固定') }} <n-text code>hostHeaderRewrite</n-text> {{ $t('为该域名，保证 nginx 的') }} <n-text code>server_name</n-text> {{ $t('命中；TLS 证书仍由 frpc 加载与终止，nginx 不接触证书和私钥。') }}</n-el>
              <n-el tag="li">{{ $t('HTTP 站点的域名必须来自「域名管理」（这样才有证书与 frpc 入口）。每个站点配置若干') }}<n-text strong>{{ $t('路径路由') }}</n-text>{{ $t('：路径') }} <n-text code>/</n-text> {{ $t('转发该域名下所有请求（兜底）；非根路径') }} <n-text code>/music</n-text> {{ $t('会生成') }} <n-text code>= /music</n-text> {{ $t('与') }} <n-text code>/music/</n-text> {{ $t('两块匹配，按 nginx 最长前缀规则优先于') }} <n-text code>/</n-text>{{ $t('。') }}</n-el>
              <n-el tag="li">{{ $t('每条路径路由的后端形如') }} <n-text code>http://192.168.1.20:4533</n-text>{{ $t('（不带路径 / 查询）。可选「去掉路径前缀」把') }} <n-text code>/music/a</n-text> {{ $t('变成后端收到的') }} <n-text code>/a</n-text>{{ $t('；可选 WebSocket 升级头（默认开启）；可覆写 Host 头（留空原样传递') }} <n-text code>$host</n-text>{{ $t('）。') }}</n-el>
              <n-el tag="li">{{ $t('TCP 端口代理由 nginx 的') }} <n-text code>stream</n-text> {{ $t('模块完成，把「监听地址:端口」的 TCP 流量原样转发到「后端 host:port」（例如') }} <n-text code>0.0.0.0:8443 → 192.168.1.5:3389</n-text>{{ $t('）。监听') }} <n-text code>127.0.0.1</n-text> {{ $t('只允许本机访问（适合配合 frpc 自定义 tcp 代理将内网端口映射到公网），监听') }} <n-text code>0.0.0.0</n-text> {{ $t('会暴露在所有网卡（注意防火墙与云安全组）。') }}</n-el>
              <n-el tag="li">{{ $t('端口冲突校验：TCP 监听端口不能与面板监听端口、frpc 内置管理端口、nginx HTTP 端口冲突；同一端口在') }} <n-text code>0.0.0.0</n-text> {{ $t('与') }} <n-text code>127.0.0.1</n-text> {{ $t('之间视为冲突；已停用的代理不占用端口。') }}</n-el>
              <n-el tag="li">{{ $t('nginx 版本：默认使用系统自带 nginx；「反代服务」页右上角版本下拉可从') }} <n-text code>nginx.org</n-text> {{ $t('官方 Ubuntu 包目录（默认稳定版，可切换主线版或添加多条按顺序回退的下载源）下载其它版本，解包并核对') }} <n-text code>nginx -v</n-text> {{ $t('后安装到托管目录') }} <n-text code>&lt;DATA_DIR&gt;/nginx/versions/&lt;{{ $t('版本') }}&gt;/nginx</n-text>{{ $t('，选中后即切换使用。下载源在版本下拉页脚「配置下载源」里修改。官方包内建 stream 模块（') }}<n-text code>--with-stream</n-text>{{ $t('），不需要') }} <n-text code>load_module</n-text>{{ $t('；系统 apt 版仍按动态模块加载。') }}<n-text strong>{{ $t('切换版本会重启 nginx') }}</n-text>{{ $t('，若当前正通过内置 nginx 访问面板，连接会短暂中断后自动恢复。') }}</n-el>
            </n-el>

            <n-el class="sub-title">{{ $t('配置生成与回滚') }}</n-el>
            <n-el tag="ul" class="list">
              <n-el tag="li">{{ $t('配置完全由页面上的结构化字段生成（不接受整段原始 nginx.conf 编辑），写入') }} <n-text code>&lt;DATA_DIR&gt;/nginx/nginx.conf</n-text>{{ $t('（0600，保留') }} <n-text code>nginx.conf.bak</n-text>{{ $t('），日志在') }} <n-text code>&lt;DATA_DIR&gt;/nginx/logs/</n-text>{{ $t('。') }}</n-el>
              <n-el tag="li">{{ $t('保存站点 / 端口代理 / HTTP 端口 / 开关时：生成临时配置 →') }} <n-text code>nginx -t</n-text> {{ $t('校验 → 备份旧文件并原子替换 →') }} <n-text strong>{{ $t('对运行中的 nginx 发送 SIGHUP 平滑重载') }}</n-text>{{ $t('（只替换 worker，旧 worker 把在途请求处理完再退出，因此通过内置 nginx 打开面板时保存配置不会把这次请求切断；只有首次启动、进程已退出或重载失败时才启动新进程）；任一步失败都会回滚到上一份配置与上一个进程，接口返回错误，数据库里的本次修改也会恢复。') }}</n-el>
              <n-el tag="li">{{ $t('注意：') }}<n-text strong>{{ $t('停用内置 nginx') }}</n-text>{{ $t('、修改 HTTP 监听端口或「重启 Nginx」时仍需要切换入口 / 监听（端口变化时 frpc 会随后改指向新端口），如果当前页面正是经由被停用的 nginx 访问，保存后连接会短暂中断属于正常现象，稍候用新地址 / 8100 端口重新打开即可。') }}</n-el>
              <n-el tag="li">{{ $t('nginx 进程由守护任务看管：意外退出会按指数退避（500ms → 30s）自动重启；「应用配置」「重启 Nginx」和状态（版本、PID、最近应用、最近退出、重启次数）都在同一个卡片里。') }}</n-el>
              <n-el tag="li">{{ $t('「nginx.conf 预览」显示按当前配置生成的内容与是否已应用；「运行日志」可切换错误日志、访问日志与 TCP 代理日志（最多显示最近 500 行）。') }}</n-el>
              <n-el tag="li">{{ $t('域名改名会同步站点域名；删除域名会级联删除对应站点；修改域名或附加域名后会重新应用 nginx 配置。') }}</n-el>
            </n-el>

            <n-el class="sub-title">{{ $t('示例：把 app.koeika.cn 的不同路径分给内网服务') }}</n-el>
            <n-el tag="pre" class="code">{{ $t('站点域名：app.koeika.cn 路径 / → http://127.0.0.1:80 （主站兜底） 路径 /music → http://192.168.1.20:4533 （去前缀、WebSocket） 路径 /photos → http://192.168.1.30:2283 （去前缀） TCP 端口代理： rdp 0.0.0.0:8443 → 192.168.1.5:3389 vnc 127.0.0.1:5900 → 192.168.1.10:5900 （由 frpc tcp 代理再映射到公网端口）') }}</n-el>
            <n-el class="note">
              {{ $t('nginx 镜像要求：运行镜像需安装') }} <n-text code>nginx</n-text> {{ $t('与') }} <n-text code>libnginx-mod-stream</n-text>{{ $t('（仓库 Dockerfile 与 evo 的镜像已包含）；当前环境未安装时页面会提示，域名继续由 frpc 直连后端。') }}
            </n-el>
          </n-card>
        </n-el>

        <n-el tag="section" id="env" class="section">
          <n-el tag="h2" class="section-title">
            {{ $t('环境变量速查') }}
            <InfoTip :text="$t('这些环境变量只在启动时读取（启动参数、管理员、会话密钥），改完需要重启进程；云 API 凭证、ACME、续签与检查间隔等都可以在系统设置页直接修改、立即生效。\n系统设置页的「启动配置（.env）」可只读查看当前启动参数。')" />
          </n-el>
          <n-card>
            <n-el class="table-wrap">
              <n-el tag="table" class="table">
              <n-el tag="thead">
                <n-el tag="tr">
                  <n-el tag="th" style="width: 210px">{{ $t('变量') }}</n-el>
                  <n-el tag="th" style="width: 130px">{{ $t('默认') }}</n-el>
                  <n-el tag="th">{{ $t('说明') }}</n-el>
                </n-el>
              </n-el>
              <n-el tag="tbody">
                <n-el tag="tr" v-for="row in envRows" :key="row.name">
                  <n-el tag="td"><n-text code>{{ row.name }}</n-text></n-el>
                  <n-el tag="td" class="muted">{{ row.def }}</n-el>
                  <n-el tag="td">{{ row.desc }}</n-el>
                </n-el>
              </n-el>
            </n-el>
            </n-el>
            <n-el class="note">
              {{ $t('密钥约定：') }}<n-text code>.env</n-text> {{ $t('不进 Git；云 API 凭证只在「系统设置」里填写（存数据库，接口只返回「是否已配置」，不回显值）；frps token 存数据库但接口只返回「是否已设置」；私钥只写磁盘（0600），任何接口都不返回。除启动参数外的配置都在系统设置里，没有环境变量兜底。') }}
            </n-el>
          </n-card>
        </n-el>

        <n-el tag="section" id="deploy" class="section">
          <n-el tag="h2" class="section-title">{{ $t('部署、备份与迁移') }}</n-el>
          <n-card>
            <n-el class="sub-title">{{ $t('Docker 快速开始（直接运行镜像）') }}</n-el>
            <n-el tag="pre" class="code">cp .env.example .env &amp;&amp; chmod 600 .env
openssl rand -hex 32        # {{ $t('填到 SESSION_SECRET') }}
docker build -t frpcert:latest .
read -s "?{{ $t('管理员密码') }}: " PW; printf %s "$PW" | docker run --rm -i frpcert:latest hash-password
# {{ $t('把输出填到 ADMIN_PASSWORD（形如') }} {argon2}$argon2id$...{{ $t('）；启动后在「系统设置 → 云平台 API 凭证」填写云平台密钥') }}
./deploy.sh</n-el>
            <n-el tag="ul" class="list">
              <n-el tag="li">{{ $t('管理页默认监听') }} <n-text code>0.0.0.0:8100</n-text>{{ $t('，请用宿主机防火墙限制为内网访问，不要通过 frpc 暴露到公网。') }}</n-el>
              <n-el tag="li">{{ $t('容器使用') }} <n-text code>--network host</n-text>{{ $t('，这样 frpc 才能访问宿主机上的') }} <n-text code>{{ $t('127.0.0.1:&lt;端口&gt;') }}</n-text> {{ $t('后端服务。') }}</n-el>
              <n-el tag="li"><n-text code>deploy.sh</n-text> {{ $t('构建镜像后用') }} <n-text code>docker run --env-file</n-text> {{ $t('启动，容器内环境变量顺序与') }} <n-text code>.env</n-text> {{ $t('一致；不要用 docker compose 重建（Compose v2 会随机化环境变量顺序）。') }}</n-el>
              <n-el tag="li">{{ $t('frps 建议留在阿里云 ECS，并配置') }} <n-text code>vhostHTTPSPort = 443</n-text>{{ $t('，域名 A 记录指向 frps。') }}</n-el>
            </n-el>

            <n-el class="sub-title">{{ $t('子路径部署（同一域名下放多个应用）') }}</n-el>
            <n-el tag="ul" class="list">
              <n-el tag="li"><n-text code>BASE_PATH</n-text> {{ $t('默认就是') }} <n-text code>/frpcert</n-text>{{ $t('，所以面板默认挂在') }} <n-text code>{{ $t('http://&lt;主机&gt;:8100/frpcert/') }}</n-text>{{ $t('；可在') }} <n-text code>.env</n-text> {{ $t('改成别的子路径（可多级，如') }} <n-text code>/ops/frpcert</n-text>{{ $t('；不能以') }} <n-text code>/api</n-text> {{ $t('开头），或设成') }} <n-text code>/</n-text> {{ $t('挂到根路径，重启后生效。') }}</n-el>
              <n-el tag="li">{{ $t('nginx 用') }}<n-text strong>{{ $t('不带结尾斜杠') }}</n-text>{{ $t('的') }} <n-text code>proxy_pass</n-text>{{ $t('，把完整路径原样转给 FrpCert；前端资源是相对路径，页面里的') }} <n-text code>&lt;base href&gt;</n-text> {{ $t('会由后端自动改写成前缀。') }}</n-el>
              <n-el tag="li">{{ $t('会话 Cookie 的') }} <n-text code>Path</n-text> {{ $t('会跟着前缀走，不会发给同域名下的其他应用；根路径只保留') }} <n-text code>/api/healthz</n-text> {{ $t('供容器健康检查。') }}</n-el>
            </n-el>
            <n-el tag="pre" class="code"># .env
BASE_PATH=/frpcert

# nginx{{ $t('：同一个二级域名按路径分流') }}
location /frpcert/ {
    proxy_pass http://127.0.0.1:8100;      # {{ $t('注意：结尾不要加 /') }}
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-Proto $scheme;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
}
location /other-app/ {
    proxy_pass http://127.0.0.1:9000;
}</n-el>

            <n-el class="sub-title">{{ $t('数据目录与备份') }}</n-el>
            <n-el class="table-wrap">
              <n-el tag="table" class="table">
              <n-el tag="thead">
                <n-el tag="tr">
                  <n-el tag="th" style="width: 240px">{{ $t('路径') }}</n-el>
                  <n-el tag="th">{{ $t('内容') }}</n-el>
                </n-el>
              </n-el>
              <n-el tag="tbody">
                <n-el tag="tr">
                  <n-el tag="td"><n-text code>data/app.db</n-text></n-el>
                  <n-el tag="td">{{ $t('SQLite：设置、域名、事件、内部状态（关键数据）') }}</n-el>
                </n-el>
                <n-el tag="tr">
                  <n-el tag="td"><n-text code>{{ $t('data/certs/&lt;域名&gt;/') }}</n-text></n-el>
                  <n-el tag="td">{{ $t('证书与私钥（') }}<n-text code>privkey.pem</n-text> {{ $t('0600，关键数据）') }}</n-el>
                </n-el>
                <n-el tag="tr">
                  <n-el tag="td"><n-text code>data/acme/</n-text></n-el>
                  <n-el tag="td">{{ $t('Let\'s Encrypt 账户密钥（0600，关键数据）') }}</n-el>
                </n-el>
                <n-el tag="tr">
                  <n-el tag="td"><n-text code>data/frpc.toml</n-text> / <n-text code>.bak</n-text></n-el>
                  <n-el tag="td">{{ $t('生成的 frpc 配置与上一版备份（启动时会按数据库重新生成，可不备份）') }}</n-el>
                </n-el>
                <n-el tag="tr">
                  <n-el tag="td"><n-text code>data/frpc/versions/</n-text></n-el>
                  <n-el tag="td">{{ $t('托管的 frpc 版本（可重新下载）') }}</n-el>
                </n-el>
              </n-el>
            </n-el>
            </n-el>
            <n-el tag="pre" class="code">{{ $t('# 备份（建议先停服务） docker stop frpcert tar -czf frpcert-data-$(date +%F).tar.gz data/ docker start frpcert # 恢复 docker stop frpcert mv data data.broken.$(date +%s) tar -xzf frpcert-data-&lt;日期&gt;.tar.gz docker start frpcert') }}</n-el>
            <n-el class="note">
              <n-text code>.env</n-text> {{ $t('不在') }} <n-text code>data/</n-text> {{ $t('里（含会话密钥等启动参数），请单独用密码管理器备份；云平台 API 凭证保存在') }} <n-text code>data/</n-text> {{ $t('里的数据库中。') }}
            </n-el>

            <n-el class="sub-title">{{ $t('从现有 frpc 迁移') }}</n-el>
            <n-el tag="ul" class="list">
              <n-el tag="li">{{ $t('先备份旧部署并停掉旧 frpc，避免两个 frpc 抢同一域名 / 端口。') }}</n-el>
              <n-el tag="li">{{ $t('frps 地址 / 端口 / token 填到「穿透服务」；旧配置里的 https 域名代理逐个录入「域名管理」。') }}</n-el>
              <n-el tag="li">{{ $t('其余') }} <n-text code>[[proxies]]</n-text>{{ $t('（tcp / udp / tcpmux / 自带证书的 https2http）录到「自定义代理」。') }}</n-el>
              <n-el tag="li">{{ $t('先用 staging 验证，再切正式环境并对每个域名点一次「续签」。') }}</n-el>
            </n-el>
          </n-card>
        </n-el>

        <n-el tag="section" id="faq" class="section">
          <n-el tag="h2" class="section-title">{{ $t('常见问题') }}</n-el>
          <n-card>
            <n-el class="faq-search">
              <n-input
                v-model:value="query"
                :placeholder="$t('搜索问题或关键词，例如：续签、上传、429、下载源')"
                clearable
              />
              <n-el tag="span" v-if="query.trim()" class="faq-count">{{ $t('命中') }} {{ filteredFaqs.length }} {{ $t('条') }}</n-el>
            </n-el>

            <n-empty v-if="filteredFaqs.length === 0" :description="$t('没有匹配的问题，换个关键词试试')" />

            <n-el v-else class="faq-list">
              <n-el v-for="item in filteredFaqs" :key="item.key" class="faq-item">
                <n-el tag="button" type="button" class="faq-q" @click="toggle(item.key)">
                  <n-el tag="span" class="faq-mark">{{ isOpen(item.key) ? '−' : '+' }}</n-el>
                  <n-el tag="span">{{ item.q }}</n-el>
                </n-el>
                <n-el v-if="isOpen(item.key)" class="faq-a">
                  <n-el tag="p" v-for="(line, index) in item.a" :key="index">{{ line }}</n-el>
                </n-el>
              </n-el>
            </n-el>
          </n-card>
        </n-el>

        <n-el tag="section" id="security" class="section">
          <n-el tag="h2" class="section-title">{{ $t('安全须知') }}</n-el>
          <n-card>
            <n-el tag="ul" class="list">
              <n-el tag="li">{{ $t('管理页只在内网开放，远程访问请走 VPN；不要把管理页自己的域名录入本面板（会被生成到公网可访问的代理里）。') }}</n-el>
              <n-el tag="li"><n-text code>.env</n-text> {{ $t('权限 0600，不要提交到仓库或贴到聊天里；只有管理员账号密码、会话密钥、监听地址、数据目录、访问路径、时区这些启动参数从环境变量读取，其余配置（云凭证、ACME、续签、检查间隔、frps、frpc）都在系统设置里。') }}</n-el>
              <n-el tag="li">{{ $t('数据目录启动时收紧为 0700，私钥 / ACME 账户文件 /') }} <n-text code>frpc.toml</n-text> {{ $t('及其备份为 0600。') }}</n-el>
              <n-el tag="li">{{ $t('所有非 GET 的接口请求都要带') }} <n-text code>X-CSRF-Token</n-text>{{ $t('；会话是 HttpOnly + SameSite=Lax 的签名 Cookie。') }}</n-el>
              <n-el tag="li">{{ $t('登录失败 5 次会限速锁定 5 分钟。') }}</n-el>
              <n-el tag="li">{{ $t('frps token 只写不读；私钥不通过任何接口返回；frpc 输出里的 token 会脱敏为') }} <n-text code>&lt;redacted&gt;</n-text>{{ $t('。') }}</n-el>
              <n-el tag="li">{{ $t('配置不会未经') }} <n-text code>frpc verify</n-text> {{ $t('就替换；启动失败会自动回滚到') }} <n-text code>.bak</n-text>{{ $t('。') }}</n-el>
            </n-el>
          </n-card>
        </n-el>

        <n-el tag="section" id="limits" class="section">
          <n-el tag="h2" class="section-title">{{ $t('当前限制') }}</n-el>
          <n-card>
            <n-alert type="warning" :bordered="false" class="section-alert">
              <template #header>{{ $t('真实签发尚未实测') }}</template>
              {{ $t('签发 / 续签、DNS-01 解析与云平台证书同步已接入并通过 Mock 验证，但还没有用真实域名 + 云 API 凭证跑过完整流程（Let\'s Encrypt 正式签发、阿里云 / 腾讯云同步）。 正式使用前请先在 staging 环境完整验证一遍。') }}
            </n-alert>
            <n-el tag="ul" class="list">
              <n-el tag="li">{{ $t('不推送到云厂商「证书中心 / 证书管理」托管列表；证书同步仅支持阿里云 CDN / SLB 与腾讯云 CDN / CLB。') }}</n-el>
              <n-el tag="li">{{ $t('DNS 服务商支持阿里云云解析与腾讯云 DNSPod；自定义代理里引用的自有证书不由 FrpCert 签发或续期。') }}</n-el>
              <n-el tag="li">{{ $t('单管理员、单实例；不管理 frps，也没有流量统计。') }}</n-el>
              <n-el tag="li">{{ $t('容器验收需要在装有 Docker 的 Linux 服务器上完成。') }}</n-el>
              <n-el tag="li">{{ $t('内置 nginx 仅做 HTTP 路径反代与 TCP 端口转发：不支持在页面直接写任意 nginx 指令、自定义响应头 / 重写规则、UDP 代理，也不读取外部 nginx 配置目录。') }}</n-el>
            </n-el>
          </n-card>
        </n-el>
      </n-el>
    </n-el>
  </n-el>
</template>

<style scoped>
.hero {
  margin-bottom: 16px;
}

.hero-main {
  min-width: 0;
}

.hero-title {
  font-size: 18px;
  font-weight: 700;
  color: var(--fc-text);
}

.hero-desc {
  margin: 8px 0 12px;
  font-size: 13.5px;
  line-height: 1.75;
  color: var(--fc-text-secondary);
}

.hero-tags {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.hero-actions {
  display: flex;
  gap: 8px;
  margin-top: 16px;
  flex-wrap: wrap;
}

code {
  padding: 1px 4px;
  border-radius: 4px;
  background: var(--fc-neutral-overlay);
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12px;
}

/* ── 布局 ─────────────────────────────────────────────────── */

.help-grid {
  display: grid;
  grid-template-columns: 190px minmax(0, 1fr);
  gap: 16px;
  align-items: start;
}

.toc {
  position: sticky;
  top: 16px;
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding: 12px 10px;
  border: 1px solid var(--fc-border-soft);
  border-radius: 10px;
  background: var(--fc-surface);
}

.toc-title {
  padding: 0 8px 6px;
  font-size: 12px;
  font-weight: 600;
  color: var(--fc-text-tertiary);
}

.toc-item {
  padding: 6px 8px;
  border: none;
  border-radius: 6px;
  background: transparent;
  font-size: 13px;
  line-height: 1.5;
  text-align: left;
  color: var(--fc-text-secondary);
  cursor: pointer;
  transition: background-color 0.15s ease, color 0.15s ease;
}

.toc-item:hover {
  background: var(--fc-surface-subtle);
}

.toc-item.active {
  background: var(--fc-primary-soft);
  color: var(--fc-primary);
  font-weight: 600;
}

.content {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
}

.section {
  scroll-margin-top: 16px;
}

.section-title {
  display: flex;
  align-items: center;
  gap: 6px;
  margin: 0 0 10px;
  font-size: 16px;
  font-weight: 600;
  color: var(--fc-text);
}

.section-alert {
  margin-top: 14px;
}

.sub-title {
  margin: 18px 0 8px;
  font-size: 13.5px;
  font-weight: 600;
  color: var(--fc-text);
}

.sub-title:first-child {
  margin-top: 0;
}

.list {
  margin: 0;
  padding-left: 18px;
  font-size: 13px;
  line-height: 1.8;
  color: var(--fc-text-secondary);
}

.list li + li {
  margin-top: 4px;
}

.note {
  margin-top: 12px;
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--fc-surface-muted);
  font-size: 12.5px;
  line-height: 1.7;
  color: var(--fc-text-secondary);
}

.two-col {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
  gap: 24px;
}

.col-title {
  margin-bottom: 8px;
  font-size: 13.5px;
  font-weight: 600;
  color: var(--fc-text);
}

/* ── 表格 ─────────────────────────────────────────────────── */

.table-wrap {
  width: 100%;
  overflow-x: auto;
  -webkit-overflow-scrolling: touch;
}

.table {
  width: 100%;
  border-collapse: collapse;
  font-size: 13px;
  line-height: 1.65;
}

.table th,
.table td {
  padding: 9px 10px;
  border-bottom: 1px solid var(--fc-divider);
  text-align: left;
  vertical-align: top;
  color: var(--fc-text-secondary);
}

.table th {
  font-size: 12px;
  font-weight: 600;
  color: var(--fc-text-tertiary);
  background: var(--fc-surface-soft);
}

.table tr:last-child td {
  border-bottom: none;
}

.muted {
  color: var(--fc-text-tertiary);
}

/* ── 步骤 ─────────────────────────────────────────────────── */

.steps {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.step {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  padding: 12px 14px;
  border: 1px solid var(--fc-border-soft);
  border-radius: 10px;
  background: var(--fc-surface-soft);
}

.step-index {
  width: 22px;
  height: 22px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  margin-top: 1px;
  border-radius: 50%;
  background: var(--fc-primary);
  color: var(--fc-surface);
  font-size: 12px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.step-body {
  min-width: 0;
  flex: 1;
}

.step-title {
  font-size: 14px;
  font-weight: 600;
  line-height: 1.4;
  color: var(--fc-text);
}

.step-desc {
  margin-top: 4px;
  font-size: 12.5px;
  line-height: 1.6;
  color: var(--fc-text-secondary);
}

.step-action {
  flex-shrink: 0;
  margin-top: 1px;
}

/* ── 配置引导 ─────────────────────────────────────────────── */

.guide-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  margin-bottom: 12px;
}

.guide-summary {
  flex: 1;
  min-width: 0;
  font-size: 12.5px;
  line-height: 1.7;
  color: var(--fc-text-secondary);
}

.guide {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.guide-step {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  padding: 12px 14px;
  border: 1px solid var(--fc-border-soft);
  border-radius: 10px;
  background: var(--fc-surface-soft);
}

.guide-step.done {
  background: var(--fc-primary-soft);
  border-color: color-mix(in srgb, var(--fc-primary) 16%, transparent);
}

.guide-step.warn {
  background: var(--fc-warning-soft);
  border-color: color-mix(in srgb, var(--fc-warning) 24%, transparent);
}

.guide-index {
  width: 22px;
  height: 22px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  margin-top: 1px;
  border-radius: 50%;
  background: var(--fc-border);
  color: var(--fc-text-secondary);
  font-size: 12px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
}

.guide-step.done .guide-index {
  background: var(--fc-primary);
  color: var(--fc-surface);
}

.guide-step.warn .guide-index {
  background: var(--fc-warning);
  color: var(--fc-surface);
}

.guide-body {
  min-width: 0;
  flex: 1;
}

.guide-title {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  font-size: 14px;
  font-weight: 600;
  line-height: 1.4;
  color: var(--fc-text);
}

.guide-desc {
  margin-top: 4px;
  font-size: 12.5px;
  line-height: 1.6;
  color: var(--fc-text-secondary);
  word-break: break-word;
}

.guide-action {
  flex-shrink: 0;
  margin-top: 1px;
}

.where-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.where-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  font-size: 13px;
}

.where-label {
  min-width: 0;
  flex: 1;
  color: var(--fc-text);
  line-height: 1.5;
}

.where-static {
  flex-shrink: 0;
  font-size: 12px;
  color: var(--fc-text-tertiary);
}

/* ── 流程 ─────────────────────────────────────────────────── */

.flow {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
}

.flow-item {
  padding: 5px 10px;
  border: 1px solid var(--fc-border-soft);
  border-radius: 999px;
  background: var(--fc-surface-soft);
  font-size: 12.5px;
  color: var(--fc-text-secondary);
}

.flow-arrow {
  font-size: 12px;
  color: var(--fc-text-placeholder);
}

/* ── 代码块 ───────────────────────────────────────────────── */

.code {
  margin: 10px 0 0;
  padding: 12px 14px;
  border-radius: 8px;
  background: var(--fc-code-bg);
  color: var(--fc-code-text);
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12px;
  line-height: 1.7;
  overflow-x: auto;
  white-space: pre;
}

/* ── 常见问题 ─────────────────────────────────────────────── */

.faq-search {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 14px;
}

.faq-count {
  flex-shrink: 0;
  font-size: 12px;
  color: var(--fc-text-tertiary);
}

.faq-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.faq-item {
  border: 1px solid var(--fc-border-soft);
  border-radius: 10px;
  background: var(--fc-surface-soft);
  overflow: hidden;
}

.faq-q {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  width: 100%;
  padding: 11px 14px;
  border: none;
  background: transparent;
  font-size: 13.5px;
  font-weight: 500;
  line-height: 1.5;
  text-align: left;
  color: var(--fc-text);
  cursor: pointer;
}

.faq-q:hover {
  background: var(--fc-surface-subtle);
}

.faq-mark {
  flex-shrink: 0;
  width: 16px;
  color: var(--fc-primary);
  font-weight: 700;
}

.faq-a {
  padding: 0 14px 12px 38px;
  font-size: 12.5px;
  line-height: 1.75;
  color: var(--fc-text-secondary);
}

.faq-a p {
  margin: 0;
}

.faq-a p + p {
  margin-top: 6px;
}

/* ── 响应式 ───────────────────────────────────────────────── */

@media (max-width: 960px) {
  .help-grid {
    grid-template-columns: minmax(0, 1fr);
  }

  .toc {
    position: static;
    flex-direction: row;
    flex-wrap: wrap;
    gap: 4px;
  }

  .toc-title {
    display: none;
  }

  .toc-item {
    padding: 4px 10px;
    border: 1px solid var(--fc-border-soft);
    border-radius: 999px;
    font-size: 12px;
  }

  .two-col {
    grid-template-columns: minmax(0, 1fr);
    gap: 16px;
  }
}

@media (max-width: 640px) {
  .step {
    flex-wrap: wrap;
  }

  .step-action {
    flex-basis: 100%;
    margin-left: 34px;
    justify-content: flex-start;
    padding-left: 0;
  }

  .table th,
  .table td {
    padding: 8px 8px;
    font-size: 12.5px;
  }

  /* 窄屏不压缩列宽，改为表格内横向滚动，避免说明列被挤成竖排单字 */
  .table {
    min-width: 560px;
  }

  .faq-a {
    padding-left: 14px;
  }
}
</style>
