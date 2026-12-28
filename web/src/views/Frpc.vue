<script setup lang="ts">
import { computed, onMounted, onUnmounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import {
  NAlert,
  NButton,
  NCard,
  NEl,
  NForm,
  NFormItem,
  NInput,
  NInputNumber,
  NModal,
  NSelect,
  NSwitch,
  NTag,
  NText,
  useDialog,
  useMessage,
} from 'naive-ui'
import { errorMessage, http } from '../api/http'
import type {
  CustomProxyView,
  FrpcConfigUpdateResponse,
  FrpcConfigView,
  FrpcStatus,
  ManagedProxyView,
  SettingsView,
} from '../api/types'
import FrpcVersionSelect from '../components/FrpcVersionSelect.vue'
import InfoTip from '../components/InfoTip.vue'

const message = useMessage()
const dialog = useDialog()

// ── frpc 客户端配置（frps 连接 + 传输 / 日志）─────────────────────

const settingsLoading = ref(true)
const saving = ref(false)
const loadError = ref('')
const showAdvanced = ref(true)
const form = reactive({
  server_addr: '',
  server_port: 7000 as number | null,
  auth_token: '',
  auth_token_set: false,
  login_fail_exit: false,
  user: '',
  protocol: 'tcp',
  pool_count: 0 as number | null,
  tcp_mux: true,
  heartbeat_interval: 30 as number | null,
  heartbeat_timeout: 90 as number | null,
  tls_enable: true,
  log_level: 'info',
  log_to: '',
  log_max_days: 3 as number | null,
  log_disable_print_color: false,
})

const protocolOptions = [
  { label: 'TCP（默认）', value: 'tcp' },
  { label: 'KCP', value: 'kcp' },
  { label: 'QUIC', value: 'quic' },
  { label: 'WebSocket', value: 'websocket' },
  { label: 'WSS', value: 'wss' },
]

const logLevelOptions = [
  { label: 'trace', value: 'trace' },
  { label: 'debug', value: 'debug' },
  { label: 'info（默认）', value: 'info' },
  { label: 'warn', value: 'warn' },
  { label: 'error', value: 'error' },
]

function fillForm(data: SettingsView) {
  form.server_addr = data.frps.server_addr
  form.server_port = data.frps.server_port
  form.auth_token = ''
  form.auth_token_set = data.frps.auth_token_set
  form.login_fail_exit = data.frps.login_fail_exit
  form.user = data.frpc.user
  form.protocol = data.frpc.transport.protocol
  form.pool_count = data.frpc.transport.pool_count
  form.tcp_mux = data.frpc.transport.tcp_mux
  form.heartbeat_interval = data.frpc.transport.heartbeat_interval
  form.heartbeat_timeout = data.frpc.transport.heartbeat_timeout
  form.tls_enable = data.frpc.transport.tls_enable
  form.log_level = data.frpc.log.level
  form.log_to = data.frpc.log.to
  form.log_max_days = data.frpc.log.max_days
  form.log_disable_print_color = data.frpc.log.disable_print_color
}

async function loadSettings(showSpinner = true) {
  if (showSpinner) settingsLoading.value = true
  try {
    const { data } = await http.get<SettingsView>('/settings')
    fillForm(data)
    loadError.value = ''
  } catch (error) {
    loadError.value = errorMessage(error, '加载设置失败')
  } finally {
    if (showSpinner) settingsLoading.value = false
  }
}

let refreshTimers: number[] = []

function scheduleRefresh(delays: number[]) {
  for (const handle of refreshTimers) window.clearTimeout(handle)
  refreshTimers = delays.map((delay) =>
    window.setTimeout(() => {
      void loadStatus(false)
      void loadConfig(false)
    }, delay),
  )
}

async function saveConfig() {
  if (saving.value) return
  if (form.server_port === null) {
    message.warning('请填写 frps 控制端口')
    return
  }
  if (
    form.pool_count === null ||
    form.heartbeat_interval === null ||
    form.heartbeat_timeout === null
  ) {
    message.warning('请填写完整的传输配置（连接池大小 / 心跳间隔 / 心跳超时）')
    return
  }
  if (form.log_max_days === null) {
    message.warning('请填写日志保留天数')
    return
  }
  saving.value = true
  try {
    const { data } = await http.put<SettingsView>('/settings', {
      frps: {
        server_addr: form.server_addr,
        server_port: form.server_port,
        auth_token: form.auth_token,
        login_fail_exit: form.login_fail_exit,
      },
      frpc: {
        user: form.user,
        transport: {
          protocol: form.protocol,
          pool_count: form.pool_count,
          tcp_mux: form.tcp_mux,
          heartbeat_interval: form.heartbeat_interval,
          heartbeat_timeout: form.heartbeat_timeout,
          tls_enable: form.tls_enable,
        },
        log: {
          level: form.log_level,
          to: form.log_to,
          max_days: form.log_max_days,
          disable_print_color: form.log_disable_print_color,
        },
      },
    })
    fillForm(data)
    message.success('客户端配置已保存，正在应用配置')
    scheduleRefresh([900, 2600, 5000])
  } catch (error) {
    message.error(errorMessage(error, '保存客户端配置失败'))
  } finally {
    saving.value = false
  }
}

// ── 自定义代理 ───────────────────────────────────────────────────

const proxies = ref<CustomProxyView[]>([])
const proxiesLoading = ref(false)
const proxyModalOpen = ref(false)
const proxyEditing = ref<CustomProxyView | null>(null)
const proxyDraft = ref('')
const proxyEnabled = ref(true)
const proxySaving = ref(false)
const proxyError = ref('')
const proxyToggling = ref<number | null>(null)
const proxyDeleting = ref<number | null>(null)

const proxyTemplates = [
  {
    label: 'TCP 端口转发',
    content:
      '[[proxies]]\n' +
      'name = "tcp-example"\n' +
      'type = "tcp"\n' +
      'localIP = "127.0.0.1"\n' +
      'localPort = 8080\n' +
      'remotePort = 18080',
  },
  {
    label: 'UDP 端口转发',
    content:
      '[[proxies]]\n' +
      'name = "udp-example"\n' +
      'type = "udp"\n' +
      'localIP = "127.0.0.1"\n' +
      'localPort = 5353\n' +
      'remotePort = 15353',
  },
  {
    label: 'HTTPS（自有证书）',
    content:
      '[[proxies]]\n' +
      'name = "https-example"\n' +
      'type = "https"\n' +
      'customDomains = ["app.example.com"]\n' +
      '\n' +
      '[proxies.plugin]\n' +
      'type = "https2http"\n' +
      'localAddr = "127.0.0.1:80"\n' +
      'crtPath = "/data/certs/app.example.com/fullchain.pem"\n' +
      'keyPath = "/data/certs/app.example.com/privkey.pem"\n' +
      'hostHeaderRewrite = "127.0.0.1"',
  },
  {
    label: 'TCPMUX',
    content:
      '[[proxies]]\n' +
      'name = "ssh-example"\n' +
      'type = "tcpmux"\n' +
      'multiplexer = "httpconnect"\n' +
      'customDomains = ["ssh.example.com"]\n' +
      'localIP = "127.0.0.1"\n' +
      'localPort = 22',
  },
]

/** frpc.toml 所在目录即数据目录，用于提示证书路径。 */
const dataDirHint = computed(() => {
  const path = configView.value?.path ?? ''
  return path.endsWith('/frpc.toml') ? path.slice(0, -'/frpc.toml'.length) : '/data'
})

async function loadProxies(showSpinner = true) {
  if (showSpinner) proxiesLoading.value = true
  try {
    const { data } = await http.get<CustomProxyView[]>('/frpc/proxies')
    proxies.value = data
  } catch (error) {
    message.error(errorMessage(error, '加载自定义代理失败'))
  } finally {
    if (showSpinner) proxiesLoading.value = false
  }
}

function openNewProxy() {
  proxyEditing.value = null
  proxyDraft.value = ''
  proxyEnabled.value = true
  proxyError.value = ''
  proxyModalOpen.value = true
}

function openEditProxy(item: CustomProxyView) {
  proxyEditing.value = item
  proxyDraft.value = item.content
  proxyEnabled.value = item.enabled
  proxyError.value = ''
  proxyModalOpen.value = true
}

async function saveProxy() {
  if (proxySaving.value) return
  if (!proxyDraft.value.trim()) {
    message.warning('请填写代理配置')
    return
  }
  proxySaving.value = true
  proxyError.value = ''
  try {
    if (proxyEditing.value) {
      const { data } = await http.put<CustomProxyView[]>(
        `/frpc/proxies/${proxyEditing.value.id}`,
        { content: proxyDraft.value, enabled: proxyEnabled.value },
      )
      proxies.value = data
      message.success(`已保存自定义代理「${proxyEditing.value.name}」，正在应用`)
    } else {
      const { data } = await http.post<CustomProxyView[]>('/frpc/proxies', {
        content: proxyDraft.value,
        enabled: proxyEnabled.value,
      })
      proxies.value = data
      message.success('已新增自定义代理，正在应用')
    }
    proxyModalOpen.value = false
    scheduleRefresh([900, 2600, 5000])
  } catch (error) {
    proxyError.value = errorMessage(error, '保存自定义代理失败')
  } finally {
    proxySaving.value = false
  }
}

async function toggleProxy(item: CustomProxyView, enabled: boolean) {
  if (proxyToggling.value !== null) return
  proxyToggling.value = item.id
  try {
    const { data } = await http.put<CustomProxyView[]>(`/frpc/proxies/${item.id}`, {
      enabled,
    })
    proxies.value = data
    message.success(
      enabled
        ? `已启用自定义代理「${item.name}」，正在应用`
        : `已停用自定义代理「${item.name}」，正在应用`,
    )
    scheduleRefresh([900, 2600, 5000])
  } catch (error) {
    message.error(errorMessage(error, '切换启用状态失败'))
  } finally {
    proxyToggling.value = null
  }
}

function removeProxy(item: CustomProxyView) {
  dialog.warning({
    title: '删除自定义代理',
    content: `确定删除「${item.name}」？删除后会重新生成 frpc.toml 并应用。`,
    positiveText: '删除',
    negativeText: '取消',
    onPositiveClick: async () => {
      proxyDeleting.value = item.id
      try {
        const { data } = await http.delete<CustomProxyView[]>(`/frpc/proxies/${item.id}`)
        proxies.value = data
        message.success(`已删除自定义代理「${item.name}」，正在应用`)
        scheduleRefresh([900, 2600, 5000])
      } catch (error) {
        message.error(errorMessage(error, '删除自定义代理失败'))
      } finally {
        proxyDeleting.value = null
      }
    },
  })
}

// ── frpc 进程状态与控制 ──────────────────────────────────────────

const frpc = ref<FrpcStatus | null>(null)
const frpcBusy = ref(false)
const frpcLoading = ref(true)

async function loadStatus(showSpinner = true) {
  if (showSpinner) frpcLoading.value = true
  try {
    const { data } = await http.get<FrpcStatus>('/frpc/status')
    frpc.value = data
  } catch {
    // 状态仅用于展示，失败时保留上一次结果
  } finally {
    if (showSpinner) frpcLoading.value = false
  }
}

async function refreshProcess() {
  await Promise.all([loadStatus(), loadConfig()])
}

async function frpcAction(kind: 'apply' | 'restart') {
  if (frpcBusy.value) return
  frpcBusy.value = true
  try {
    const { data } = await http.post<FrpcStatus>(
      kind === 'apply' ? '/frpc/apply' : '/frpc/restart',
      null,
      { timeout: 600000 },
    )
    frpc.value = data
    message.success(data.last_apply?.message ?? (kind === 'apply' ? '已应用配置' : '已重启 frpc'))
    if (kind === 'apply') {
      await Promise.all([loadConfig(), loadStatus(false)])
    }
  } catch (error) {
    message.error(errorMessage(error, '操作失败'))
    await Promise.all([loadStatus(false), loadConfig()])
  } finally {
    frpcBusy.value = false
  }
}

function onVersionChanged() {
  void loadStatus(false)
  void loadConfig()
}

const statusTitle = computed(() => {
  if (!frpc.value) return '加载中'
  if (frpc.value.running) return '运行中'
  if (!frpc.value.installed) return 'frpc 未安装'
  return '未运行'
})

const dotClass = computed(() => {
  if (!frpc.value) return 'muted'
  if (frpc.value.running) return 'ok'
  if (!frpc.value.installed) return 'warn'
  return 'off'
})

const heroSub = computed(() => {
  const status = frpc.value
  if (!status) return ''
  if (status.running) {
    const applied = status.last_apply ? ` · 最近应用 ${formatTime(status.last_apply.at)}` : ''
    return `frpc ${status.version ?? '版本未知'} · PID ${status.pid ?? '—'}${applied}`
  }
  if (!status.installed) {
    return status.selected_version
      ? `frpc ${status.selected_version} 尚未安装`
      : '尚未选择 frpc 版本'
  }
  return status.message
})

const missingHint = computed(() => {
  const status = frpc.value
  if (!status || status.installed) return ''
  if (!status.selected_version) {
    return '尚未选择 frpc 版本：点击右上角「使用版本」下拉，挑选合适的版本并点「安装并使用」即可下载、校验并安装。'
  }
  return `frpc ${status.selected_version} 尚未安装（${status.bin}）。点击「应用并重启」或「重启 frpc」时会自动下载、校验并安装；也可在右上角版本下拉里点「安装并应用」。`
})

const exitText = computed(() => {
  const exit = frpc.value?.last_exit
  if (!exit) return '—'
  return `${formatTime(exit.at)} · 退出码 ${exit.code ?? '未知'}`
})

// ── frpc.toml：弹窗查看 / 编辑 / 反向解析 ─────────────────────────

const router = useRouter()

const configView = ref<FrpcConfigView | null>(null)
const configLoading = ref(false)
const configError = ref('')
const configModalOpen = ref(false)
const configDraft = ref('')
const configSaving = ref(false)
const configActionError = ref('')
const configNotice = ref('')

async function loadConfig(showSpinner = true) {
  if (showSpinner) configLoading.value = true
  try {
    const { data } = await http.get<FrpcConfigView>('/frpc/config')
    configView.value = data
    configError.value = ''
  } catch (error) {
    configError.value = errorMessage(error, '加载 frpc 配置失败')
  } finally {
    if (showSpinner) configLoading.value = false
  }
}

const configSourceLabel = computed(() =>
  configView.value?.source === 'file' ? '当前磁盘文件' : '预览（尚未生成）',
)

const configContent = computed(() => configView.value?.content ?? '')

const proxyCount = computed(() => (configContent.value.match(/^\[\[proxies\]\]/gm) ?? []).length)

/** 由「域名管理」自动生成的受管代理（只读；启停与域名记录同步）。 */
const managedProxies = computed<ManagedProxyView[]>(() => configView.value?.managed_proxies ?? [])
const managedToggling = ref<number | null>(null)

function managedStatusLabel(status: ManagedProxyView['status']): string {
  if (status === 'disabled') return '已停用'
  if (status === 'missing_cert') return '证书缺失'
  return ''
}

/** 自动生成代理的启用 / 停用：直接改域名记录的 enabled，并重新应用配置。 */
async function toggleManagedProxy(item: ManagedProxyView, enabled: boolean) {
  if (managedToggling.value !== null) return
  managedToggling.value = item.domain_id
  try {
    await http.put(`/domains/${item.domain_id}/enabled`, { enabled })
    message.success(
      enabled
        ? `已启用「${item.name}」（域名 ${item.domain}），正在应用`
        : `已停用「${item.name}」（域名 ${item.domain}），正在应用`,
    )
    await loadConfig(false)
    scheduleRefresh([900, 2600, 5000])
  } catch (error) {
    message.error(errorMessage(error, '切换域名代理状态失败'))
  } finally {
    managedToggling.value = null
  }
}

async function refreshProxies() {
  await Promise.all([loadConfig(), loadProxies()])
}

function managedProxySummary(item: ManagedProxyView): string {
  const domains = item.custom_domains.join(', ')
  const host = item.host_header_rewrite ? ` · Host 改写 ${item.host_header_rewrite}` : ''
  return `${domains} → ${item.local_addr}${host}`
}

function goDomains() {
  void router.push('/domains')
}

async function openConfigModal() {
  configActionError.value = ''
  configNotice.value = ''
  await loadConfig(false)
  configDraft.value = configContent.value
  configModalOpen.value = true
}

async function reloadConfigDraft() {
  configActionError.value = ''
  configNotice.value = ''
  await loadConfig(false)
  if (configView.value) configDraft.value = configContent.value
}

async function copyConfigDraft() {
  const content = configDraft.value
  if (!content) return
  try {
    await navigator.clipboard.writeText(content)
    message.success('配置已复制到剪贴板')
  } catch {
    message.error('复制失败，请手动选中文本复制')
  }
}

function describeSync(data: FrpcConfigUpdateResponse): string {
  const parsed = data.parsed
  const parts: string[] = []
  if (parsed.changed.length) {
    parts.push(`更新设置：${parsed.changed.join(', ')}`)
  } else if (parsed.token_updated) {
    parts.push('已更新 auth.token')
  }
  const cp = parsed.custom_proxies
  if (cp.added || cp.updated || cp.removed) {
    parts.push(`同步自定义代理 +${cp.added} ~${cp.updated} -${cp.removed}`)
  }
  return parts.length ? parts.join('；') : '配置与当前设置一致，没有设置变更'
}

async function submitConfig(apply: boolean) {
  if (configSaving.value) return
  if (!configDraft.value.trim()) {
    message.warning('frpc.toml 内容不能为空')
    return
  }
  configSaving.value = true
  configActionError.value = ''
  configNotice.value = ''
  try {
    const { data } = await http.put<FrpcConfigUpdateResponse>('/frpc/config', {
      content: configDraft.value,
      apply,
    })
    fillForm(data.settings)
    proxies.value = data.proxies
    const summary = describeSync(data)
    const warnings = data.parsed.warnings
    if (apply) {
      configModalOpen.value = false
      message.success(`已解析 frpc.toml 并应用：${summary}`)
      scheduleRefresh([900, 2600, 5000])
      await loadConfig(false)
      if (warnings.length) message.warning(warnings.join('；'), { duration: 8000 })
    } else {
      await loadConfig(false)
      configNotice.value = warnings.length
        ? `${summary}。提示：${warnings.join('；')}`
        : `${summary}。修改已解析回界面设置，尚未应用，点「应用并重启」生效。`
      message.success('已解析到界面（尚未应用）')
    }
  } catch (error) {
    configActionError.value = errorMessage(error, '解析 frpc.toml 失败')
  } finally {
    configSaving.value = false
  }
}

// ── 工具 ──────────────────────────────────────────────────────────

function formatTime(iso: string | null | undefined): string {
  if (!iso) return '—'
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return iso
  const pad = (value: number) => String(value).padStart(2, '0')
  return (
    `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ` +
    `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`
  )
}

onMounted(() => {
  void loadSettings()
  void loadProxies()
  void loadStatus()
  void loadConfig()
})

onUnmounted(() => {
  for (const handle of refreshTimers) window.clearTimeout(handle)
  refreshTimers = []
})
</script>

<template>
  <n-el class="page">
    <n-alert v-if="loadError" type="error" :title="loadError" />

    <n-card :loading="frpcLoading && !frpc">
      <template #header>
        <n-el tag="span" class="card-title">
          frpc 进程
          <InfoTip
            text="FrpCert 会守护 frpc：意外退出时按退避策略自动重启。&#10;「应用并重启」= 用当前设置重新生成 frpc.toml → frpc verify → 备份 frpc.toml.bak → 原子替换 → 仅代理变化时用 frpc reload 热重载（不重启进程），否则重启 frpc；失败自动回滚。"
          />
        </n-el>
      </template>
      <template #header-extra>
        <n-el class="card-actions">
          <n-button quaternary size="small" :loading="frpcLoading" @click="refreshProcess">
            刷新
          </n-button>
          <n-button
            size="small"
            :loading="frpcBusy"
            :disabled="frpcBusy"
            @click="frpcAction('restart')"
          >
            重启 frpc
          </n-button>
          <n-button
            size="small"
            type="primary"
            :loading="frpcBusy"
            :disabled="frpcBusy"
            @click="frpcAction('apply')"
          >
            应用并重启
          </n-button>
        </n-el>
      </template>

      <template v-if="frpc">
        <n-el class="hero">
          <n-el class="hero-status">
            <n-el tag="span" class="status-dot" :class="dotClass"></n-el>
            <n-el class="hero-status-text">
              <n-el class="hero-title">
                {{ statusTitle }}
                <n-tag v-if="frpc.version" size="small" :bordered="false" type="success">
                  frpc {{ frpc.version }}
                </n-tag>
                <n-tag v-else size="small" :bordered="false" type="warning">未探测到版本</n-tag>
              </n-el>
              <n-el class="hero-sub" :title="heroSub">{{ heroSub }}</n-el>
              <n-el class="hero-bin">
                <n-el tag="span" class="hero-bin-label">可执行文件</n-el>
                <n-text code class="hero-bin-path" :title="frpc.bin">{{ frpc.bin }}</n-text>
              </n-el>
            </n-el>
          </n-el>
          <n-el class="hero-version">
            <n-el class="hero-version-label">使用版本</n-el>
            <FrpcVersionSelect @changed="onVersionChanged" />
          </n-el>
        </n-el>

        <n-alert
          v-if="!frpc.installed"
          type="warning"
          :bordered="false"
          class="hero-alert"
          :title="missingHint"
        />

        <n-el class="kv-grid">
          <n-el class="kv">
            <n-el class="kv-label">PID</n-el>
            <n-el class="kv-value">{{ frpc.pid ?? '—' }}</n-el>
          </n-el>
          <n-el class="kv">
            <n-el class="kv-label">意外退出重启</n-el>
            <n-el class="kv-value">{{ frpc.restarts }} 次</n-el>
          </n-el>
          <n-el class="kv">
            <n-el class="kv-label">上次退出</n-el>
            <n-el class="kv-value">{{ exitText }}</n-el>
          </n-el>
          <n-el class="kv">
            <n-el class="kv-label">最近应用</n-el>
            <n-el class="kv-value">
              {{ frpc.last_apply ? formatTime(frpc.last_apply.at) : '尚未应用' }}
            </n-el>
          </n-el>
        </n-el>

        <n-el
          class="apply-strip"
          :class="frpc.last_apply ? (frpc.last_apply.ok ? 'ok' : 'error') : 'idle'"
        >
          <template v-if="frpc.last_apply">
            <n-tag size="small" :type="frpc.last_apply.ok ? 'success' : 'error'" :bordered="false">
              {{ frpc.last_apply.ok ? '应用成功' : '应用失败' }}
            </n-tag>
            <n-el tag="span" class="apply-text">{{ frpc.last_apply.message }}</n-el>
          </template>
          <template v-else>
            <n-tag size="small" :bordered="false">尚未应用</n-tag>
            <n-el tag="span" class="apply-text">保存配置或点「应用并重启」后生效（先 verify 再原子替换）。</n-el>
          </template>
        </n-el>

      </template>
    </n-card>

    <n-card :loading="settingsLoading">
      <template #header>
        <n-el tag="span" class="card-title">
          frpc 客户端配置
          <InfoTip
            text="对应 frpc.toml 的全局配置：frps 连接、认证、传输与日志。&#10;保存后自动执行 frpc verify → 备份 frpc.toml.bak → 原子替换；若同时只改了代理会热重载，否则重启 frpc。&#10;也可以点右上角「frpc.toml」直接查看 / 编辑整份配置并解析回此表单。"
          />
        </n-el>
      </template>
      <template #header-extra>
        <n-el class="card-actions">
          <n-button
            quaternary
            size="small"
            :loading="configLoading"
            title="查看 / 编辑 frpc.toml"
            @click="openConfigModal"
          >
            frpc.toml
          </n-button>
          <n-button quaternary size="small" :loading="configLoading" @click="loadConfig()">
            刷新
          </n-button>
        </n-el>
      </template>

      <n-form label-placement="top" @submit.prevent="saveConfig">
        <n-el class="section">
          <n-el class="section-title">
            连接 frps
            <InfoTip
              text="serverPort 是 frpc → frps 的控制端口；HTTPS 访问端口由 frps 服务端的 vhostHTTPSPort（通常 443）决定。&#10;每个域名的后端地址请到「域名管理」填写 localAddr。"
            />
          </n-el>
          <n-el class="form-grid">
            <n-form-item>
              <template #label>
                服务器地址（serverAddr）
                <InfoTip text="frps 的域名或 IP，不带协议和端口" />
              </template>
              <n-input v-model:value="form.server_addr" placeholder="frps.example.com 或 IP" />
            </n-form-item>
            <n-form-item>
              <template #label>
                控制端口（serverPort）
                <InfoTip text="frps 的 bindPort，默认 7000" />
              </template>
              <n-input-number
                v-model:value="form.server_port"
                :min="1"
                :max="65535"
                :show-button="false"
                style="width: 100%"
              />
            </n-form-item>
          </n-el>
          <n-el class="form-grid two">
            <n-form-item>
              <template #label>
                认证 token（auth.token）
                <InfoTip text="token 只写不读；配置展示与复制里会脱敏为 &lt;redacted&gt;" />
              </template>
              <n-input
                v-model:value="form.auth_token"
                type="password"
                show-password-on="click"
                :placeholder="form.auth_token_set ? '已设置，留空表示不修改' : '未设置'"
                autocomplete="new-password"
              />
            </n-form-item>
            <n-form-item>
              <template #label>
                用户名（user，可选）
                <InfoTip text="设置后代理名会变为 {user}.web-&lt;id&gt;，多客户端共用 frps 时便于区分" />
              </template>
              <n-input v-model:value="form.user" placeholder="例如 team-a，留空表示不设置" />
            </n-form-item>
          </n-el>

          <n-el class="option-row">
            <n-el class="option-main">
              <n-el class="option-title">
                连接 frps 失败时退出 <n-text code>loginFailExit</n-text>
                <InfoTip
                  text="关闭（推荐）：首次连接失败后 frpc 会持续重试，由 FrpCert 守护进程管理。&#10;开启：首次连接失败即退出，守护进程会按退避策略重启。"
                />
              </n-el>
            </n-el>
            <n-switch v-model:value="form.login_fail_exit" />
          </n-el>
        </n-el>

        <n-el class="section-divider"></n-el>

        <n-el class="section">
          <n-el class="section-head">
            <n-el class="section-title">
              传输与日志（高级）
              <InfoTip text="对应 frpc.toml 的 transport.* 与 log.*；只有非默认值才会写入配置文件。" />
            </n-el>
            <n-button quaternary size="tiny" @click="showAdvanced = !showAdvanced">
              {{ showAdvanced ? '收起' : '展开' }}
            </n-button>
          </n-el>

          <template v-if="showAdvanced">
            <n-el class="form-grid two even">
              <n-form-item>
                <template #label>
                  传输协议（transport.protocol）
                  <InfoTip text="需与 frps 的 transport.protocol 一致；默认 tcp" />
                </template>
                <n-select v-model:value="form.protocol" :options="protocolOptions" />
              </n-form-item>
              <n-form-item>
                <template #label>
                  连接池大小（transport.poolCount）
                  <InfoTip text="默认 0（不启用连接池）" />
                </template>
                <n-input-number
                  v-model:value="form.pool_count"
                  :min="0"
                  :max="1000"
                  :show-button="false"
                  style="width: 100%"
                />
              </n-form-item>
            </n-el>
            <n-el class="form-grid two even">
              <n-form-item>
                <template #label>
                  心跳间隔（transport.heartbeatInterval）
                  <InfoTip text="单位秒，默认 30；-1 表示禁用（启用 tcpMux 时可按官方建议关闭）" />
                </template>
                <n-input-number
                  v-model:value="form.heartbeat_interval"
                  :min="-1"
                  :max="3600"
                  :show-button="false"
                  style="width: 100%"
                />
              </n-form-item>
              <n-form-item>
                <template #label>
                  心跳超时（transport.heartbeatTimeout）
                  <InfoTip text="单位秒，默认 90" />
                </template>
                <n-input-number
                  v-model:value="form.heartbeat_timeout"
                  :min="1"
                  :max="3600"
                  :show-button="false"
                  style="width: 100%"
                />
              </n-form-item>
            </n-el>

            <n-el class="option-grid">
              <n-el class="option-row compact">
                <n-el class="option-main">
                  <n-el class="option-title">
                    启用 TLS <n-text code>transport.tls.enable</n-text>
                    <InfoTip text="默认开启；关闭后 frpc 与 frps 之间不启用 TLS（仅建议内网调试时使用）。" />
                  </n-el>
                </n-el>
                <n-switch v-model:value="form.tls_enable" />
              </n-el>
              <n-el class="option-row compact">
                <n-el class="option-main">
                  <n-el class="option-title">
                    TCP 多路复用 <n-text code>transport.tcpMux</n-text>
                    <InfoTip text="默认开启；关闭后每个代理使用独立的 TCP 连接。" />
                  </n-el>
                </n-el>
                <n-switch v-model:value="form.tcp_mux" />
              </n-el>
            </n-el>

            <n-el class="form-grid two even">
              <n-form-item>
                <template #label>
                  日志级别（log.level）
                  <InfoTip text="默认 info；写入 frpc.toml 后重启 frpc 生效" />
                </template>
                <n-select v-model:value="form.log_level" :options="logLevelOptions" />
              </n-form-item>
              <n-form-item>
                <template #label>
                  日志保留天数（log.maxDays）
                  <InfoTip text="默认 3 天，只影响写入文件的日志" />
                </template>
                <n-input-number
                  v-model:value="form.log_max_days"
                  :min="1"
                  :max="365"
                  :show-button="false"
                  style="width: 100%"
                />
              </n-form-item>
            </n-el>
            <n-form-item>
              <template #label>
                日志文件（log.to，可选）
                <InfoTip
                  text="留空输出到控制台。&#10;相对路径相对 FrpCert 进程的工作目录；容器内建议写到数据目录下的绝对路径（如 /data/logs/frpc.log），并确保目录存在。"
                />
              </template>
              <n-input
                v-model:value="form.log_to"
                placeholder="留空输出到控制台；例如 log/frpc.log 或 /data/logs/frpc.log"
              />
            </n-form-item>
            <n-el class="option-row compact">
              <n-el class="option-main">
                <n-el class="option-title">
                  禁用日志颜色 <n-text code>log.disablePrintColor</n-text>
                  <InfoTip text="默认关闭；开启后日志不输出 ANSI 颜色（写入 log.disablePrintColor = true）。" />
                </n-el>
              </n-el>
              <n-switch v-model:value="form.log_disable_print_color" />
            </n-el>
          </template>
          <n-el v-else class="advanced-summary">
            当前：协议 {{ form.protocol }} · 连接池 {{ form.pool_count ?? 0 }} ·
            {{ form.tls_enable ? 'TLS 开' : 'TLS 关' }} ·
            {{ form.tcp_mux ? 'tcpMux 开' : 'TCP 多路复用关' }} · 日志 {{ form.log_level
            }}{{ form.log_to ? ` → ${form.log_to}` : '' }}
          </n-el>
        </n-el>
      </n-form>

      <n-el class="card-footer">
        <n-el class="footer-actions">
          <n-button :disabled="settingsLoading" @click="loadSettings()">重新加载</n-button>
          <n-button type="primary" :loading="saving" :disabled="settingsLoading" @click="saveConfig">
            保存并应用
          </n-button>
        </n-el>
      </n-el>
    </n-card>

    <n-card :loading="configLoading && !configView">
      <template #header>
        <n-el tag="span" class="card-title">
          代理配置
          <InfoTip
            text="写入 frpc.toml 的全部 [[proxies]] 都列在同一张列表里，用「自动生成」「自定义」标签区分：&#10;· 自动生成：由「域名管理」里启用且证书文件存在的域名生成（https + https2http），代理名、后端地址、SAN、Host 改写与证书请到「域名管理」维护；这里的启用 / 停用会同步修改域名记录。&#10;· 自定义：用于 TCP / UDP 端口映射、tcpmux、使用自有证书的 https2http、stcp / xtcp 等，可新增 / 编辑 / 启停 / 删除。&#10;每次变更会重新生成 frpc.toml：仅代理变化时用 frpc reload 热重载（不中断连接），通用配置或证书变化时重启 frpc；也可以在右上角 frpc.toml 弹窗里编辑并解析。"
          />
        </n-el>
      </template>
      <template #header-extra>
        <n-el class="card-actions">
          <n-button
            quaternary
            size="small"
            :loading="configLoading || proxiesLoading"
            @click="refreshProxies"
          >
            刷新
          </n-button>
          <n-button size="small" @click="goDomains">去域名管理</n-button>
          <n-button size="small" type="primary" @click="openNewProxy()">新增自定义代理</n-button>
        </n-el>
      </template>

      <n-alert
        v-if="configError"
        type="error"
        :bordered="false"
        class="cfg-modal-note"
        :title="configError"
      />

      <n-el v-if="!managedProxies.length && !proxies.length" class="proxy-empty">
        还没有代理。到「域名管理」添加域名并配置好证书后会自动生成 HTTPS 代理；点右上角「新增自定义代理」可录入
        TCP / UDP / tcpmux 等完整 <n-text code>[[proxies]]</n-text> 块。
      </n-el>
      <n-el v-else class="proxy-list">
        <n-el
          v-for="item in managedProxies"
          :key="`managed-${item.domain_id}`"
          class="proxy-row"
          :class="{ disabled: !item.in_config }"
        >
          <n-el class="proxy-main">
            <n-el class="proxy-title">
              <n-text code>{{ item.name }}</n-text>
              <n-tag size="tiny" type="info" :bordered="false">自动生成</n-tag>
              <n-tag size="tiny" :bordered="false">https</n-tag>
              <n-tag size="tiny" :bordered="false">https2http</n-tag>
              <n-tag v-if="!item.in_config" size="tiny" type="warning" :bordered="false">
                {{ managedStatusLabel(item.status) || '未写入配置' }}
                <template v-if="managedStatusLabel(item.status)"> · 未写入配置</template>
              </n-tag>
            </n-el>
            <n-el class="proxy-sub" :title="managedProxySummary(item)">
              {{ managedProxySummary(item) }}
            </n-el>
          </n-el>
          <n-el class="proxy-actions">
            <n-button
              quaternary
              size="tiny"
              class="proxy-toggle-btn"
              :type="item.enabled ? 'default' : 'primary'"
              :loading="managedToggling === item.domain_id"
              :disabled="managedToggling !== null"
              @click="toggleManagedProxy(item, !item.enabled)"
            >
              {{ item.enabled ? '停用' : '启用' }}
            </n-button>
            <n-button quaternary size="tiny" @click="goDomains">编辑</n-button>
          </n-el>
        </n-el>

        <n-el
          v-for="item in proxies"
          :key="item.id"
          class="proxy-row"
          :class="{ disabled: !item.enabled }"
        >
          <n-el class="proxy-main">
            <n-el class="proxy-title">
              <n-text code>{{ item.name }}</n-text>
              <n-tag size="tiny" type="warning" :bordered="false">自定义</n-tag>
              <n-tag size="tiny" :bordered="false">{{ item.proxy_type }}</n-tag>
              <n-tag v-if="!item.enabled" size="tiny" type="warning" :bordered="false">
                已停用
              </n-tag>
            </n-el>
            <n-el class="proxy-sub" :title="item.summary">{{ item.summary }}</n-el>
          </n-el>
          <n-el class="proxy-actions">
            <n-button
              quaternary
              size="tiny"
              class="proxy-toggle-btn"
              :type="item.enabled ? 'default' : 'primary'"
              :loading="proxyToggling === item.id"
              :disabled="proxyToggling !== null || proxyDeleting === item.id"
              @click="toggleProxy(item, !item.enabled)"
            >
              {{ item.enabled ? '停用' : '启用' }}
            </n-button>
            <n-button
              quaternary
              size="tiny"
              :disabled="proxyDeleting === item.id"
              @click="openEditProxy(item)"
            >
              编辑
            </n-button>
            <n-button
              quaternary
              size="tiny"
              type="error"
              :loading="proxyDeleting === item.id"
              :disabled="proxyToggling !== null"
              @click="removeProxy(item)"
            >
              删除
            </n-button>
          </n-el>
        </n-el>
      </n-el>
    </n-card>

    <n-modal
      v-model:show="configModalOpen"
      preset="card"
      class="config-modal"
      :style="{ width: '920px', maxWidth: '94vw' }"
      :bordered="false"
    >
      <template #header>
        <n-el tag="span" class="card-title">
          frpc.toml
          <InfoTip
            text="直接编辑自动生成的 frpc.toml：auth.token 与 webServer.password 已脱敏为 &lt;redacted&gt;，保持 &lt;redacted&gt; 或留空表示不修改已有密钥。webServer 由系统自动生成（仅 127.0.0.1，供热重载用），手动修改不会保留。&#10;「解析到界面」只把配置解析回设置与自定义代理（不立即应用）；「解析并应用」会解析后校验并按需热重载 / 重启 frpc。&#10;配置里非受管的 [[proxies]] 会同步为自定义代理；受管代理（域名管理生成，名称 web-&lt;数字&gt; 或域名里的自定义名称）由域名管理维护，只提示差异不回写。"
          />
        </n-el>
      </template>

      <n-alert
        v-if="configActionError"
        type="error"
        :bordered="false"
        class="cfg-modal-note"
        :title="configActionError"
      />
      <n-alert
        v-if="configNotice"
        type="success"
        :bordered="false"
        class="cfg-modal-note"
        :title="configNotice"
      />

      <n-el v-if="configView" class="cfg-modal-toolbar">
        <n-el class="cfg-modal-meta">
          <n-tag
            size="small"
            :type="configView.source === 'file' ? 'success' : 'warning'"
            :bordered="false"
          >
            {{ configSourceLabel }}
          </n-tag>
          <n-el tag="span" class="cfg-path" :title="configView.path">{{ configView.path }}</n-el>
          <n-el tag="span" class="meta-item">{{ proxyCount }} 个代理</n-el>
          <n-el tag="span" class="meta-item">
            {{ configView.backup_exists ? '已有备份 frpc.toml.bak' : '尚无备份' }}
          </n-el>
          <n-el tag="span" v-if="configView.modified_at" class="meta-item">
            修改于 {{ formatTime(configView.modified_at) }}
          </n-el>
        </n-el>
        <n-el class="cfg-modal-actions">
          <n-button quaternary size="small" :loading="configLoading" @click="reloadConfigDraft">
            重新加载
          </n-button>
          <n-button quaternary size="small" :disabled="!configDraft" @click="copyConfigDraft">
            复制
          </n-button>
        </n-el>
      </n-el>

      <n-input
        v-model:value="configDraft"
        type="textarea"
        class="config-editor"
        :autosize="{ minRows: 16, maxRows: 28 }"
        :disabled="configSaving"
        spellcheck="false"
        placeholder="frpc.toml 内容"
      />

      <template #footer>
        <n-el class="modal-footer">
          <n-el tag="span" class="cfg-modal-hint">
            受管代理由「域名管理」维护；这里改非受管 [[proxies]] 会同步为自定义代理。
          </n-el>
          <n-el class="modal-foot-actions">
            <n-button :disabled="configSaving" @click="configModalOpen = false">取消</n-button>
            <n-button :loading="configSaving" :disabled="configSaving" @click="submitConfig(false)">
              解析到界面
            </n-button>
            <n-button
              type="primary"
              :loading="configSaving"
              :disabled="configSaving"
              @click="submitConfig(true)"
            >
              解析并应用
            </n-button>
          </n-el>
        </n-el>
      </template>
    </n-modal>

    <n-modal
      v-model:show="proxyModalOpen"
      preset="card"
      class="proxy-modal"
      :style="{ width: '880px', maxWidth: '94vw' }"
      :bordered="false"
    >
      <template #header>
        <n-el tag="span" class="card-title">
          {{ proxyEditing ? `编辑自定义代理 · ${proxyEditing.name}` : '新增自定义代理' }}
          <InfoTip
            :text="`保存一个 [[proxies]] 块（也可只写字段，保存时会自动补全块头）。&#10;名称不能是 web-数字；customDomains 不能与「域名管理」中的域名重复；remotePort 在 tcp / udp 中不能重复。&#10;FrpCert 签发的证书位于 ${dataDirHint}/certs/<域名>/fullchain.pem 与 privkey.pem；自定义代理使用自有证书时 FrpCert 不负责签发和续期。&#10;保存后会校验 TOML 与冲突，再重新生成配置并应用（先执行 frpc verify）。`"
          />
        </n-el>
      </template>
      <n-el class="proxy-template-row">
        <n-el tag="span" class="proxy-template-label">快速模板</n-el>
        <n-button
          v-for="tpl in proxyTemplates"
          :key="tpl.label"
          size="tiny"
          secondary
          @click="proxyDraft = tpl.content"
        >
          {{ tpl.label }}
        </n-button>
      </n-el>
      <n-alert
        v-if="proxyError"
        type="error"
        :bordered="false"
        class="cfg-modal-note"
        :title="proxyError"
      />
      <n-input
        v-model:value="proxyDraft"
        type="textarea"
        class="config-editor"
        :autosize="{ minRows: 12, maxRows: 22 }"
        :input-props="{ spellcheck: false }"
        placeholder="[[proxies]]
name = &quot;example&quot;
type = &quot;tcp&quot;
localIP = &quot;127.0.0.1&quot;
localPort = 8080
remotePort = 18080"
      />
      <n-el class="option-row compact proxy-enabled-row">
        <n-el class="option-main">
          <n-el class="option-title">
            启用该代理
            <InfoTip text="停用后不会写入 frpc.toml，但配置会保留，可随时再启用。" />
          </n-el>
        </n-el>
        <n-switch v-model:value="proxyEnabled" />
      </n-el>
      <template #footer>
        <n-el class="modal-footer">
          <n-el class="modal-foot-actions">
            <n-button :disabled="proxySaving" @click="proxyModalOpen = false">取消</n-button>
            <n-button
              type="primary"
              :loading="proxySaving"
              :disabled="proxySaving"
              @click="saveProxy"
            >
              保存并应用
            </n-button>
          </n-el>
        </n-el>
      </template>
    </n-modal>
  </n-el>
</template>

<style scoped>
.card-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  justify-content: flex-end;
}

.hero {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 20px;
  flex-wrap: wrap;
  padding: 14px 16px;
  border: 1px solid #eef0f3;
  border-radius: 10px;
  background: #fafbfc;
}

.hero-status {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  min-width: 0;
  flex: 1;
}

.status-dot {
  width: 10px;
  height: 10px;
  margin-top: 7px;
  flex-shrink: 0;
  border-radius: 50%;
  background: #a8b0ba;
}

.status-dot.ok {
  background: #18a058;
  box-shadow: 0 0 0 4px rgba(24, 160, 88, 0.16);
}

.status-dot.warn {
  background: #f0a020;
  box-shadow: 0 0 0 4px rgba(240, 160, 32, 0.16);
}

.status-dot.off {
  background: #d03050;
  box-shadow: 0 0 0 4px rgba(208, 48, 80, 0.14);
}

.hero-status-text {
  min-width: 0;
}

.hero-title {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  font-size: 18px;
  font-weight: 600;
  line-height: 1.3;
  color: #1f2329;
}

.hero-sub {
  margin-top: 4px;
  font-size: 12.5px;
  color: #6b7280;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 560px;
}

.hero-version {
  display: flex;
  flex-direction: column;
  gap: 5px;
  min-width: 0;
}

.hero-version-label {
  font-size: 12px;
  color: #86909c;
}

.hero-alert {
  margin-top: 12px;
  text-align: left;
}

.kv-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 12px;
  margin-top: 14px;
}

.kv {
  padding: 10px 12px;
  border: 1px solid #eef0f3;
  border-radius: 8px;
  background: #fff;
  min-width: 0;
}

.kv-label {
  font-size: 12px;
  color: #86909c;
}

.kv-value {
  margin-top: 4px;
  font-size: 13.5px;
  font-weight: 500;
  color: #1f2329;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.apply-strip {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  margin-top: 12px;
  padding: 10px 12px;
  border-radius: 8px;
  font-size: 13px;
  line-height: 1.55;
  border: 1px solid transparent;
}

.apply-strip.ok {
  background: #f1faf5;
  border-color: rgba(24, 160, 88, 0.22);
}

.apply-strip.error {
  background: #fff4f4;
  border-color: rgba(208, 48, 80, 0.24);
}

.apply-strip.idle {
  background: #f7f9fb;
  border-color: #eef0f3;
}

.apply-text {
  min-width: 0;
  word-break: break-word;
  color: #374151;
}

.hero-bin {
  display: flex;
  align-items: baseline;
  gap: 8px;
  margin-top: 6px;
  font-size: 12px;
  min-width: 0;
}

.hero-bin-label {
  color: #86909c;
  flex-shrink: 0;
}

.hero-bin-path {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12px;
  color: #4e5969;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

/* ── 客户端配置表单 ─────────────────────────────────────────── */

.section {
  display: flex;
  flex-direction: column;
}

.section-title {
  display: flex;
  align-items: center;
  font-size: 14px;
  font-weight: 600;
  color: #1f2329;
  margin-bottom: 12px;
}

.section-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
}

.option-title code,
.cfg-modal-note code {
  padding: 1px 4px;
  border-radius: 4px;
  background: rgba(128, 128, 128, 0.12);
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12px;
}

.section-divider {
  height: 1px;
  margin: 4px 0 16px;
  background: #eef0f3;
}

.form-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 200px;
  gap: 0 16px;
}

.form-grid.two {
  grid-template-columns: minmax(0, 1.1fr) minmax(0, 1fr);
}

.form-grid.two.even {
  grid-template-columns: repeat(2, minmax(0, 1fr));
}

.form-grid.log-grid {
  grid-template-columns: minmax(0, 280px);
}

.option-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 20px;
  padding: 12px 14px;
  border: 1px solid #eef0f3;
  border-radius: 9px;
  background: #fafbfc;
  margin-top: 4px;
}

.option-row.compact {
  align-items: flex-start;
  margin-top: 0;
  padding: 12px 14px;
  height: 100%;
}

.option-row.compact :deep(.n-switch) {
  margin-top: 2px;
}

.option-main {
  min-width: 0;
  flex: 1;
}

.option-title {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  font-size: 13px;
  font-weight: 500;
  color: #1f2329;
  line-height: 1.5;
}

.option-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
  margin-bottom: 16px;
}

.advanced-summary {
  padding: 10px 12px;
  border-radius: 8px;
  background: #f7f9fb;
  border: 1px solid #eef0f3;
  font-size: 12.5px;
  color: #4e5969;
  line-height: 1.6;
}

.card-footer {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 16px;
  flex-wrap: wrap;
  padding-top: 10px;
  margin-top: 4px;
  border-top: 1px solid #f0f2f5;
}

.footer-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}

/* ── frpc.toml 弹窗 ─────────────────────────────────────────── */

.cfg-modal-toolbar {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  margin-bottom: 10px;
}

.cfg-modal-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
  flex: 1;
  font-size: 12px;
  color: #86909c;
}

.cfg-path {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 11.5px;
  color: #4e5969;
  word-break: break-all;
}

.meta-item {
  white-space: nowrap;
}

.cfg-modal-actions {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-shrink: 0;
}

.cfg-modal-note {
  margin-bottom: 10px;
  text-align: left;
}

.config-editor {
  margin-top: 2px;
}

.config-editor :deep(.n-input__textarea-el) {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12.5px;
  line-height: 1.65;
  color: #1f2937;
  background: #f8fafc;
}

.modal-footer {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 16px;
  flex-wrap: wrap;
}

.cfg-modal-hint {
  flex: 1;
  min-width: 180px;
  font-size: 12px;
  line-height: 1.5;
  color: #86909c;
}

.modal-foot-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}

.cfg-readonly {
  margin: 0;
  padding: 12px 14px;
  max-height: 520px;
  overflow: auto;
  border: 1px solid #eef0f3;
  border-radius: 8px;
  background: #f8fafc;
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12.5px;
  line-height: 1.65;
  color: #1f2937;
  white-space: pre;
  tab-size: 2;
  user-select: text;
}

.cfg-readonly:focus-visible {
  outline: 2px solid #63b3ed;
  outline-offset: 1px;
}

/* ── 自定义代理列表与弹窗 ───────────────────────────────────── */

.proxy-empty {
  padding: 18px 12px;
  border: 1px dashed #e5e7eb;
  border-radius: 8px;
  font-size: 12.5px;
  line-height: 1.7;
  color: #86909c;
  text-align: center;
  background: #fafbfc;
}

.proxy-toggle-btn {
  min-width: 46px;
}

.proxy-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.proxy-row {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px 12px;
  border: 1px solid #eef0f3;
  border-radius: 8px;
  background: #fff;
  transition: background-color 0.15s ease;
}

.proxy-row.disabled {
  background: #fafbfc;
}

.proxy-row.disabled .proxy-main {
  opacity: 0.65;
}

.proxy-main {
  flex: 1;
  min-width: 0;
}

.proxy-title {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.proxy-title code {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 13px;
  font-weight: 600;
  color: #1f2329;
}

.proxy-sub {
  margin-top: 3px;
  overflow: hidden;
  font-size: 12px;
  line-height: 1.5;
  color: #6b7280;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.proxy-actions {
  display: flex;
  align-items: center;
  gap: 2px;
  flex-shrink: 0;
}

.proxy-template-row {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  margin-bottom: 10px;
}

.proxy-template-label {
  font-size: 12px;
  color: #86909c;
}

.proxy-enabled-row {
  margin-top: 10px;
}

@media (max-width: 900px) {
  .kv-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

@media (max-width: 720px) {
  .form-grid,
  .form-grid.two,
  .form-grid.two.even,
  .form-grid.log-grid,
  .option-grid {
    grid-template-columns: minmax(0, 1fr);
  }

  .hero-version {
    width: 100%;
  }

  .option-row {
    align-items: flex-start;
  }

  .proxy-row {
    align-items: flex-start;
    flex-wrap: wrap;
  }

  .proxy-actions {
    width: 100%;
    justify-content: flex-end;
  }
}

@media (max-width: 520px) {
  .kv-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
