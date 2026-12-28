<script setup lang="ts">
import { computed, onMounted, onUnmounted, reactive, ref } from 'vue'
import {
  NAlert,
  NButton,
  NCard,
  NCheckbox,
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
  DomainView,
  NginxConfigView,
  NginxLogView,
  NginxRoute,
  NginxSitePayload,
  NginxSiteView,
  NginxStatus,
  NginxStreamPayload,
  NginxStreamView,
} from '../api/types'
import InfoTip from '../components/InfoTip.vue'
import NginxVersionSelect from '../components/NginxVersionSelect.vue'

interface EditableRoute {
  path: string
  upstream: string
  strip_prefix: boolean
  websocket: boolean
  host_header: string
}

const message = useMessage()
const dialog = useDialog()

const loading = ref(true)
const loadError = ref('')
const busyAction = ref('')

const status = ref<NginxStatus | null>(null)
const sites = ref<NginxSiteView[]>([])
const streams = ref<NginxStreamView[]>([])
const domains = ref<DomainView[]>([])
const configView = ref<NginxConfigView | null>(null)

const httpPortDraft = ref<number | null>(null)

const logKind = ref<'error' | 'access' | 'stream'>('error')
const logLines = ref(100)
const logView = ref<NginxLogView | null>(null)
const logLoading = ref(false)

const configModalOpen = ref(false)
const configLoading = ref(false)

const logKindOptions = [
  { label: '错误日志（error）', value: 'error' },
  { label: '访问日志（access）', value: 'access' },
  { label: 'TCP 代理日志（stream）', value: 'stream' },
]

const logLineOptions = [50, 100, 200, 500].map((n) => ({ label: `${n} 行`, value: n }))

const listenAddrOptions = [
  { label: '127.0.0.1（仅本机；由 frpc 转发访问）', value: '127.0.0.1' },
  { label: '0.0.0.0（所有网卡；局域网 / 公网直连）', value: '0.0.0.0' },
]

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

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / 1024 / 1024).toFixed(2)} MB`
}

async function fetchStatus() {
  const { data } = await http.get<NginxStatus>('/nginx/status')
  const previousPort = status.value?.http_port
  status.value = data
  if (httpPortDraft.value === null || httpPortDraft.value === previousPort) {
    httpPortDraft.value = data.http_port
  }
}

async function loadStatusSilently() {
  try {
    await fetchStatus()
  } catch {
    // 后台轮询失败不打扰
  }
}

async function loadConfig() {
  const { data } = await http.get<NginxConfigView>('/nginx/config')
  configView.value = data
}

async function openConfigModal() {
  configModalOpen.value = true
  configLoading.value = true
  try {
    await loadConfig()
  } catch (error) {
    message.error(errorMessage(error, '加载 nginx.conf 失败'))
  } finally {
    configLoading.value = false
  }
}

async function reloadConfigInModal() {
  if (configLoading.value) return
  configLoading.value = true
  try {
    await loadConfig()
  } catch (error) {
    message.error(errorMessage(error, '刷新 nginx.conf 失败'))
  } finally {
    configLoading.value = false
  }
}

async function loadLogs() {
  logLoading.value = true
  try {
    const { data } = await http.get<NginxLogView>('/nginx/logs', {
      params: { kind: logKind.value, lines: logLines.value },
    })
    logView.value = data
  } catch (error) {
    logView.value = null
    message.error(errorMessage(error, '读取 nginx 日志失败'))
  } finally {
    logLoading.value = false
  }
}

async function refreshAll() {
  if (busyAction.value === 'refresh') return
  busyAction.value = 'refresh'
  try {
    const [statusRes, sitesRes, streamsRes, domainsRes, configRes] = await Promise.all([
      http.get<NginxStatus>('/nginx/status'),
      http.get<NginxSiteView[]>('/nginx/sites'),
      http.get<NginxStreamView[]>('/nginx/streams'),
      http.get<DomainView[]>('/domains'),
      http.get<NginxConfigView>('/nginx/config'),
    ])
    const previousPort = status.value?.http_port
    status.value = statusRes.data
    if (httpPortDraft.value === null || httpPortDraft.value === previousPort) {
      httpPortDraft.value = statusRes.data.http_port
    }
    sites.value = sitesRes.data
    streams.value = streamsRes.data
    domains.value = domainsRes.data
    configView.value = configRes.data
    loadError.value = ''
    await loadLogs()
  } catch (error) {
    loadError.value = errorMessage(error, '加载 Nginx 状态失败')
  } finally {
    loading.value = false
    if (busyAction.value === 'refresh') busyAction.value = ''
  }
}

function reloadAfterConfigChange() {
  // 配置或站点变化后刷新预览与日志（失败不影响主流程）
  void Promise.allSettled([loadConfig(), loadLogs()])
}

async function toggleEnabled(value: boolean) {
  if (busyAction.value || !status.value) return
  busyAction.value = 'enable'
  try {
    const { data } = await http.put<NginxStatus>('/nginx/enabled', { enabled: value })
    status.value = data
    httpPortDraft.value = data.http_port
    message.success(
      value ? `已启用内置 nginx（HTTP 监听 ${data.http_listen}）` : '已停用内置 nginx 并停止进程',
    )
    reloadAfterConfigChange()
  } catch (error) {
    message.error(errorMessage(error, value ? '启用 nginx 失败' : '停用 nginx 失败'))
    await loadStatusSilently()
  } finally {
    busyAction.value = ''
    await loadStatusSilently()
  }
}

async function applyConfig() {
  if (busyAction.value) return
  busyAction.value = 'apply'
  try {
    const { data } = await http.post<NginxStatus>('/nginx/apply')
    status.value = data
    message.success(data.last_apply?.message || 'nginx 配置已应用')
    reloadAfterConfigChange()
  } catch (error) {
    message.error(errorMessage(error, '应用 nginx 配置失败'))
    await loadStatusSilently()
    reloadAfterConfigChange()
  } finally {
    busyAction.value = ''
  }
}

async function restartNginx() {
  if (busyAction.value) return
  busyAction.value = 'restart'
  try {
    const { data } = await http.post<NginxStatus>('/nginx/restart')
    status.value = data
    message.success('已重启 nginx 进程')
  } catch (error) {
    message.error(errorMessage(error, '重启 nginx 失败'))
  } finally {
    busyAction.value = ''
    await loadStatusSilently()
  }
}

async function saveHttpPort() {
  if (busyAction.value) return
  const port = httpPortDraft.value
  if (port === null || !Number.isInteger(port)) {
    message.warning('请填写 HTTP 监听端口（1024–65535）')
    return
  }
  if (port < 1024 || port > 65535) {
    message.warning('HTTP 监听端口必须在 1024–65535 之间')
    return
  }
  busyAction.value = 'port'
  try {
    const { data } = await http.put<NginxStatus>('/nginx/http-port', { http_port: port })
    status.value = data
    httpPortDraft.value = data.http_port
    message.success(`HTTP 监听端口已改为 ${data.http_port}`)
    reloadAfterConfigChange()
  } catch (error) {
    message.error(errorMessage(error, '修改 HTTP 端口失败'))
    await loadStatusSilently()
  } finally {
    busyAction.value = ''
    await loadStatusSilently()
  }
}

// ── HTTP 站点 ────────────────────────────────────────────────────────

const siteModalOpen = ref(false)
const siteForm = reactive<{
  id: number | null
  domain: string
  enabled: boolean
  routes: EditableRoute[]
}>({
  id: null,
  domain: '',
  enabled: true,
  routes: [],
})

const domainOptions = computed(() =>
  domains.value
    .filter((domain) => !sites.value.some((site) => site.domain === domain.domain && site.id !== siteForm.id))
    .map((domain) => ({
      label: `${domain.domain}（默认后端 ${domain.local_addr}）`,
      value: domain.domain,
    })),
)

const siteModalTitle = computed(() => (siteForm.id === null ? '新增 HTTP 站点' : '编辑 HTTP 站点'))

function emptyRoute(): EditableRoute {
  return { path: '', upstream: '', strip_prefix: false, websocket: true, host_header: '' }
}

function toEditableRoute(route: NginxRoute): EditableRoute {
  return {
    path: route.path ?? '',
    upstream: route.upstream ?? '',
    strip_prefix: Boolean(route.strip_prefix),
    websocket: route.websocket !== false,
    host_header: route.host_header ?? '',
  }
}

function openCreateSite() {
  siteForm.id = null
  siteForm.domain = ''
  siteForm.enabled = true
  siteForm.routes = [
    { path: '/', upstream: 'http://127.0.0.1:80', strip_prefix: false, websocket: true, host_header: '' },
  ]
  siteModalOpen.value = true
}

function openEditSite(site: NginxSiteView) {
  siteForm.id = site.id
  siteForm.domain = site.domain
  siteForm.enabled = site.enabled
  siteForm.routes = site.routes.map(toEditableRoute)
  siteModalOpen.value = true
}

function addRouteRow() {
  siteForm.routes.push(emptyRoute())
}

function removeRouteRow(index: number) {
  siteForm.routes.splice(index, 1)
}

async function submitSite() {
  if (busyAction.value === 'site-save') return
  const domain = siteForm.domain.trim()
  if (!domain) {
    message.warning('请选择站点域名（必须是「域名管理」里已有的域名）')
    return
  }
  if (siteForm.routes.length === 0) {
    message.warning('至少需要配置一条路径路由')
    return
  }
  const routes: NginxRoute[] = []
  for (const [index, route] of siteForm.routes.entries()) {
    const path = route.path.trim()
    const upstream = route.upstream.trim()
    const hostHeader = route.host_header.trim()
    if (!path.startsWith('/')) {
      message.warning(`第 ${index + 1} 条路由的路径必须以 / 开头（例如 / 或 /music）`)
      return
    }
    if (!/^https?:\/\//i.test(upstream)) {
      message.warning(`第 ${index + 1} 条路由的后端地址必须以 http:// 或 https:// 开头`)
      return
    }
    routes.push({
      path,
      upstream,
      strip_prefix: route.strip_prefix,
      websocket: route.websocket,
      host_header: hostHeader,
    })
  }
  const payload: NginxSitePayload = { domain, enabled: siteForm.enabled, routes }
  busyAction.value = 'site-save'
  try {
    if (siteForm.id === null) {
      await http.post<NginxSiteView>('/nginx/sites', payload)
      message.success(`已新增站点 ${domain}（${routes.length} 条路径）`)
    } else {
      await http.put<NginxSiteView>(`/nginx/sites/${siteForm.id}`, payload)
      message.success(`已保存站点 ${domain}`)
    }
    siteModalOpen.value = false
    const { data } = await http.get<NginxSiteView[]>('/nginx/sites')
    sites.value = data
    reloadAfterConfigChange()
  } catch (error) {
    message.error(errorMessage(error, '保存站点失败'))
  } finally {
    busyAction.value = ''
    await loadStatusSilently()
  }
}

async function toggleSite(site: NginxSiteView, value: boolean) {
  if (busyAction.value) return
  busyAction.value = `site-toggle-${site.id}`
  try {
    const { data } = await http.put<NginxSiteView>(`/nginx/sites/${site.id}/enabled`, {
      enabled: value,
    })
    sites.value = sites.value.map((item) => (item.id === data.id ? data : item))
    message.success(`${value ? '已启用' : '已停用'}站点 ${site.domain}`)
    reloadAfterConfigChange()
  } catch (error) {
    message.error(errorMessage(error, '切换站点状态失败'))
  } finally {
    busyAction.value = ''
    await loadStatusSilently()
  }
}

function confirmDeleteSite(site: NginxSiteView) {
  dialog.warning({
    title: '删除 HTTP 站点',
    content: `确定删除站点「${site.domain}」及其 ${site.routes.length} 条路径路由？删除后该域名会恢复为 frpc 直连原后端。`,
    positiveText: '删除',
    negativeText: '取消',
    onPositiveClick: async () => {
      busyAction.value = `site-delete-${site.id}`
      try {
        await http.delete(`/nginx/sites/${site.id}`)
        sites.value = sites.value.filter((item) => item.id !== site.id)
        message.success(`已删除站点 ${site.domain}`)
        reloadAfterConfigChange()
      } catch (error) {
        message.error(errorMessage(error, '删除站点失败'))
      } finally {
        busyAction.value = ''
        await loadStatusSilently()
      }
    },
  })
}

// ── TCP 端口代理 ─────────────────────────────────────────────────────

const streamModalOpen = ref(false)
const streamForm = reactive<{
  id: number | null
  name: string
  enabled: boolean
  listen_addr: string
  listen_port: number | null
  upstream: string
}>({
  id: null,
  name: '',
  enabled: true,
  listen_addr: '127.0.0.1',
  listen_port: null,
  upstream: '',
})

const streamModalTitle = computed(() => (streamForm.id === null ? '新增 TCP 端口代理' : '编辑 TCP 端口代理'))

function openCreateStream() {
  streamForm.id = null
  streamForm.name = ''
  streamForm.enabled = true
  streamForm.listen_addr = '127.0.0.1'
  streamForm.listen_port = null
  streamForm.upstream = ''
  streamModalOpen.value = true
}

function openEditStream(stream: NginxStreamView) {
  streamForm.id = stream.id
  streamForm.name = stream.name
  streamForm.enabled = stream.enabled
  streamForm.listen_addr = stream.listen_addr
  streamForm.listen_port = stream.listen_port
  streamForm.upstream = stream.upstream
  streamModalOpen.value = true
}

async function submitStream() {
  if (busyAction.value === 'stream-save') return
  const port = streamForm.listen_port
  if (port === null || !Number.isInteger(port) || port < 1 || port > 65535) {
    message.warning('请填写监听端口（1–65535）')
    return
  }
  const upstream = streamForm.upstream.trim()
  if (!upstream) {
    message.warning('请填写后端地址（host:port，例如 192.168.1.5:3389）')
    return
  }
  const payload: NginxStreamPayload = {
    name: streamForm.name.trim(),
    enabled: streamForm.enabled,
    listen_addr: streamForm.listen_addr,
    listen_port: port,
    upstream,
  }
  busyAction.value = 'stream-save'
  try {
    if (streamForm.id === null) {
      await http.post<NginxStreamView>('/nginx/streams', payload)
      message.success(`已新增 TCP 代理 ${payload.listen_addr}:${port} → ${upstream}`)
    } else {
      await http.put<NginxStreamView>(`/nginx/streams/${streamForm.id}`, payload)
      message.success('已保存 TCP 代理')
    }
    streamModalOpen.value = false
    const { data } = await http.get<NginxStreamView[]>('/nginx/streams')
    streams.value = data
    reloadAfterConfigChange()
  } catch (error) {
    message.error(errorMessage(error, '保存 TCP 代理失败'))
  } finally {
    busyAction.value = ''
    await loadStatusSilently()
  }
}

async function toggleStream(stream: NginxStreamView, value: boolean) {
  if (busyAction.value) return
  busyAction.value = `stream-toggle-${stream.id}`
  try {
    const { data } = await http.put<NginxStreamView>(`/nginx/streams/${stream.id}/enabled`, {
      enabled: value,
    })
    streams.value = streams.value.map((item) => (item.id === data.id ? data : item))
    message.success(`${value ? '已启用' : '已停用'} TCP 代理 ${stream.name || `#${stream.id}`}`)
    reloadAfterConfigChange()
  } catch (error) {
    message.error(errorMessage(error, '切换 TCP 代理状态失败'))
  } finally {
    busyAction.value = ''
    await loadStatusSilently()
  }
}

function confirmDeleteStream(stream: NginxStreamView) {
  const label = stream.name || `#${stream.id}`
  dialog.warning({
    title: '删除 TCP 端口代理',
    content: `确定删除 TCP 代理「${label}」（${stream.listen_addr}:${stream.listen_port} → ${stream.upstream}）？`,
    positiveText: '删除',
    negativeText: '取消',
    onPositiveClick: async () => {
      busyAction.value = `stream-delete-${stream.id}`
      try {
        await http.delete(`/nginx/streams/${stream.id}`)
        streams.value = streams.value.filter((item) => item.id !== stream.id)
        message.success(`已删除 TCP 代理 ${label}`)
        reloadAfterConfigChange()
      } catch (error) {
        message.error(errorMessage(error, '删除 TCP 代理失败'))
      } finally {
        busyAction.value = ''
        await loadStatusSilently()
      }
    },
  })
}

async function copyConfig() {
  const text = configView.value?.content ?? ''
  if (!text) return
  try {
    await navigator.clipboard.writeText(text)
    message.success('已复制 nginx.conf 内容')
  } catch {
    message.warning('复制失败，请手动选择文本复制')
  }
}

function onLogKindChange(kind: 'error' | 'access' | 'stream') {
  if (logKind.value === kind && logView.value) return
  logKind.value = kind
  void loadLogs()
}

let pollTimer: number | undefined
let versionRefreshTimers: number[] = []

function onVersionChanged() {
  // 切换 nginx 版本会重启进程（若当前经内置 nginx 访问，请求可能短暂中断），稍后多次刷新状态
  for (const handle of versionRefreshTimers) window.clearTimeout(handle)
  versionRefreshTimers = [700, 1800, 3500].map((delay) =>
    window.setTimeout(() => {
      void loadStatusSilently()
      void Promise.allSettled([loadConfig(), loadLogs()])
    }, delay),
  )
}

onMounted(() => {
  void refreshAll()
  pollTimer = window.setInterval(() => {
    void loadStatusSilently()
  }, 5000)
})

onUnmounted(() => {
  if (pollTimer !== undefined) window.clearInterval(pollTimer)
  for (const handle of versionRefreshTimers) window.clearTimeout(handle)
})
</script>

<template>
  <n-el class="page">
    <n-alert v-if="loadError" type="error" :title="loadError" class="page-alert" />

    <!-- 内置 Nginx：开关、状态与全局操作 -->
    <n-card :loading="loading && !status" class="nginx-card">
        <template #header>
          <n-el class="card-head">
            <n-el tag="span" class="card-title">
              内置 Nginx
              <InfoTip
                text="内置 nginx 为可选项，默认关闭。开启后：① 在下方添加的 HTTP 站点域名，frpc 会把其 https2http 后端改为 127.0.0.1:HTTP端口，TLS 仍由 frpc 终止，nginx 只做 HTTP 路由（不接触证书私钥）；② TCP 端口代理由 nginx 的 stream 模块按 监听地址:端口 转发到内网主机端口。未添加站点的域名仍直连原后端。"
              />
            </n-el>
            <n-el class="card-head-right">
              <n-tag
                v-if="configView"
                size="small"
                :bordered="false"
                :type="configView.applied ? 'success' : 'warning'"
                :title="configView.applied ? '磁盘上的 nginx.conf 与当前配置一致' : '数据库配置已变更，尚未应用'"
              >
                {{ configView.applied ? '配置已应用' : '配置未应用' }}
              </n-tag>
              <n-button
                quaternary
                size="small"
                :loading="configLoading"
                title="查看 nginx.conf 预览（只读）"
                @click="openConfigModal"
              >
                nginx.conf
              </n-button>
              <n-text depth="3" class="enable-label">启用内置 Nginx</n-text>
              <n-switch
                :value="status?.enabled ?? false"
                :loading="busyAction === 'enable'"
                :disabled="busyAction !== '' && busyAction !== 'enable'"
                @update:value="(value: boolean | string | number) => toggleEnabled(Boolean(value))"
              />
            </n-el>
          </n-el>
        </template>

        <n-alert
          v-if="status && !status.installed"
          type="warning"
          :bordered="false"
          class="card-alert"
          title="当前环境未检测到 nginx 可执行文件"
        >
          可在下方「使用的 Nginx」下拉里从 nginx.org 下载托管版本；或确认运行镜像已安装 nginx 与
          libnginx-mod-stream（仓库 Dockerfile 已包含）。未安装时无法启用内置 nginx，域名仍由 frpc 直连后端。
        </n-alert>

        <n-alert
          v-if="status && status.installed && !status.enabled"
          type="info"
          :bordered="false"
          class="card-alert"
        >
          内置 nginx 当前未启用（已有服务继续由 frpc 直连后端）。打开右上角开关即可启用；启用后可在下面配置 HTTP
          站点与 TCP 端口代理。
        </n-alert>

        <n-el class="version-row">
          <n-el class="version-info">
            <n-el class="version-title">使用的 Nginx</n-el>
            <n-el class="version-hint">
              默认使用系统自带 nginx；可从 nginx.org 下载其他版本到托管目录并随时切换，切换会重启 nginx。
            </n-el>
          </n-el>
          <NginxVersionSelect @changed="onVersionChanged" />
        </n-el>

        <n-el class="stat-grid">
          <n-el class="stat-item">
            <n-el class="stat-label">运行状态</n-el>
            <n-el class="stat-value">
              <n-tag size="small" :bordered="false" :type="status?.running ? 'success' : 'default'">
                {{ status?.running ? '运行中' : '未运行' }}
              </n-tag>
              <n-text depth="3" class="stat-hint">{{ status?.message || '—' }}</n-text>
            </n-el>
          </n-el>
          <n-el class="stat-item">
            <n-el class="stat-label">版本 / 进程</n-el>
            <n-el class="stat-value mono">
              {{ status?.version || '—' }}
              <n-text v-if="status?.pid" depth="3" class="stat-hint">PID {{ status.pid }}</n-text>
            </n-el>
          </n-el>
          <n-el class="stat-item">
            <n-el class="stat-label">HTTP 监听地址</n-el>
            <n-el class="stat-value mono">{{ status?.http_listen || '—' }}</n-el>
          </n-el>
          <n-el class="stat-item">
            <n-el class="stat-label">重启次数</n-el>
            <n-el class="stat-value mono">{{ status?.restarts ?? 0 }}</n-el>
          </n-el>
          <n-el class="stat-item stat-wide">
            <n-el class="stat-label">可执行文件</n-el>
            <n-el class="stat-value mono" :title="status?.bin">{{ status?.bin || '—' }}</n-el>
          </n-el>
          <n-el class="stat-item stat-wide">
            <n-el class="stat-label">配置文件</n-el>
            <n-el class="stat-value mono" :title="status?.config_path">
              {{ status?.config_path || '—' }}
            </n-el>
          </n-el>
        </n-el>

        <n-alert
          v-if="status?.last_apply"
          :type="status.last_apply.ok ? 'success' : 'error'"
          :bordered="false"
          class="card-alert apply-alert"
          :title="`最近一次应用${status.last_apply.ok ? '成功' : '失败'}（${formatTime(status.last_apply.at)}）`"
        >
          {{ status.last_apply.message }}
        </n-alert>
        <n-alert
          v-if="status?.last_exit"
          type="warning"
          :bordered="false"
          class="card-alert"
          :title="`最近一次进程退出（${formatTime(status.last_exit.at)}）`"
        >
          退出码：{{ status.last_exit.code ?? '未知' }}（守护会在启用状态下按指数退避自动重启）
        </n-alert>

        <n-el class="control-row">
          <n-el class="port-control">
            <n-text class="control-label">HTTP 监听端口（仅绑定 127.0.0.1）</n-text>
            <n-el class="port-inputs">
              <n-input-number
                v-model:value="httpPortDraft"
                :min="1024"
                :max="65535"
                :show-button="false"
                placeholder="18080"
                class="port-input"
              />
              <n-button
                :loading="busyAction === 'port'"
                :disabled="
                  busyAction !== '' ||
                  httpPortDraft === null ||
                  httpPortDraft === status?.http_port
                "
                @click="saveHttpPort"
              >
                保存端口
              </n-button>
            </n-el>
          </n-el>
          <n-el class="control-buttons">
            <n-button
              type="primary"
              :loading="busyAction === 'apply'"
              :disabled="busyAction !== '' || !status?.enabled"
              @click="applyConfig"
            >
              应用配置
            </n-button>
            <n-button
              :loading="busyAction === 'restart'"
              :disabled="busyAction !== '' || !status?.enabled"
              @click="restartNginx"
            >
              重启 Nginx
            </n-button>
            <n-button
              quaternary
              :loading="busyAction === 'refresh'"
              :disabled="busyAction !== '' && busyAction !== 'refresh'"
              @click="refreshAll"
            >
              刷新
            </n-button>
          </n-el>
        </n-el>

        <n-text depth="3" class="hint-line">
          修改 HTTP 端口或启用 / 停用会同时重新生成 frpc.toml；应用配置时先 `nginx -t` 校验，失败自动保留旧配置。
        </n-text>
      </n-card>

      <!-- HTTP 站点 -->
      <n-card class="nginx-card">
        <template #header>
          <n-el class="card-head">
            <n-el tag="span" class="card-title">
              HTTP 站点（按域名与路径反代）
              <InfoTip
                text="站点域名必须已在「域名管理」中添加（这样才有证书与 frpc 入口）。每个路径前缀转发到一个后端：路径 / 表示该域名下所有请求；非根路径 /music 会同时生成精确匹配与 /music/ 前缀匹配。示例：app.koeika.cn 的 / → http://127.0.0.1:80，/music → http://192.168.1.20:4533（去掉前缀并转发 WebSocket）。"
              />
            </n-el>
            <n-button
              type="primary"
              size="small"
              :disabled="busyAction !== '' || !status?.enabled"
              @click="openCreateSite"
            >
              新增站点
            </n-button>
          </n-el>
        </template>

        <n-alert v-if="!status?.enabled" type="info" :bordered="false" class="card-alert">
          启用内置 nginx 后才能新增站点；现在只能查看已有配置。
        </n-alert>
        <n-el v-if="sites.length === 0" class="empty-hint">
          <n-text depth="3">
            还没有 HTTP 站点。启用内置 nginx 后点击「新增站点」：例如域名选择 app.koeika.cn，路径 / 转发到
            http://127.0.0.1:80，再按需添加 /music、/photos 等路径到局域网内其他服务。
          </n-text>
        </n-el>
        <n-el v-else class="site-list">
          <n-el
            v-for="site in sites"
            :key="site.id"
            class="site-item"
            :class="{ 'is-disabled': !site.enabled }"
          >
            <n-el class="site-head">
              <n-el class="site-title">
                <n-text strong class="site-domain">{{ site.domain }}</n-text>
                <n-tag size="small" :bordered="false" :type="site.enabled ? 'success' : 'default'">
                  {{ site.enabled ? '启用' : '停用' }}
                </n-tag>
                <n-tag
                  v-if="site.enabled && status?.enabled"
                  size="small"
                  :bordered="false"
                  type="info"
                >
                  frpc → 127.0.0.1:{{ status?.http_port }}
                </n-tag>
              </n-el>
              <n-el class="site-actions">
                <n-switch
                  size="small"
                  :value="site.enabled"
                  :loading="busyAction === `site-toggle-${site.id}`"
                  :disabled="busyAction !== '' && busyAction !== `site-toggle-${site.id}`"
                  @update:value="(value: boolean | string | number) => toggleSite(site, Boolean(value))"
                />
                <n-button
                  size="small"
                  :disabled="busyAction !== '' || !status?.enabled"
                  @click="openEditSite(site)"
                >
                  编辑
                </n-button>
                <n-button
                  size="small"
                  type="error"
                  ghost
                  :loading="busyAction === `site-delete-${site.id}`"
                  :disabled="busyAction !== '' && busyAction !== `site-delete-${site.id}`"
                  @click="confirmDeleteSite(site)"
                >
                  删除
                </n-button>
              </n-el>
            </n-el>
            <n-el class="route-list">
              <n-el v-for="(route, index) in site.routes" :key="index" class="route-row">
                <n-text code class="route-path">{{ route.path }}</n-text>
                <n-el tag="span" class="route-arrow">→</n-el>
                <n-text code class="route-upstream">{{ route.upstream }}</n-text>
                <n-el class="route-tags">
                  <n-tag v-if="route.strip_prefix" size="small" :bordered="false" type="warning">
                    去前缀
                  </n-tag>
                  <n-tag
                    size="small"
                    :bordered="false"
                    :type="route.websocket !== false ? 'success' : 'default'"
                  >
                    {{ route.websocket !== false ? 'WebSocket' : '无 WebSocket' }}
                  </n-tag>
                  <n-tag v-if="route.host_header" size="small" :bordered="false">
                    Host: {{ route.host_header }}
                  </n-tag>
                </n-el>
              </n-el>
            </n-el>
          </n-el>
        </n-el>
      </n-card>

      <!-- TCP 端口代理 -->
      <n-card class="nginx-card">
        <template #header>
          <n-el class="card-head">
            <n-el tag="span" class="card-title">
              TCP 端口代理（stream）
              <InfoTip
                text="直接把一个端口的 TCP 流量转发到内网主机端口（如 0.0.0.0:8443 → 192.168.1.5:3389 远程桌面）。监听 0.0.0.0 会暴露在所有网卡上（需自行注意防火墙 / 安全组与 frpc 的 tcp 代理配合）；监听 127.0.0.1 只能由本机进程（例如 frpc 的自定义 tcp 代理）访问。系统 apt 版需要 nginx stream 动态模块（镜像已安装 libnginx-mod-stream）；从 nginx.org 下载的官方版本内建 stream 模块。"
              />
            </n-el>
            <n-button
              type="primary"
              size="small"
              :disabled="busyAction !== '' || !status?.enabled"
              @click="openCreateStream"
            >
              新增 TCP 代理
            </n-button>
          </n-el>
        </template>

        <n-alert v-if="!status?.enabled" type="info" :bordered="false" class="card-alert">
          启用内置 nginx 后才能新增 TCP 端口代理。
        </n-alert>
        <n-el v-if="streams.length === 0" class="empty-hint">
          <n-text depth="3">
            还没有 TCP 端口代理。例如：监听 0.0.0.0:8443 → 192.168.1.5:3389（对应 frpc 自定义代理 evo.sni 的
            127.0.0.1:8443）。同一端口在 0.0.0.0 与 127.0.0.1 之间会视为冲突。
          </n-text>
        </n-el>
        <n-el v-else class="stream-list">
          <n-el
            v-for="stream in streams"
            :key="stream.id"
            class="stream-item"
            :class="{ 'is-disabled': !stream.enabled }"
          >
            <n-el class="stream-main">
              <n-text strong class="stream-name">{{ stream.name || `TCP #${stream.id}` }}</n-text>
              <n-text code class="stream-endpoint">{{ stream.listen_addr }}:{{ stream.listen_port }}</n-text>
              <n-el tag="span" class="route-arrow">→</n-el>
              <n-text code class="stream-endpoint">{{ stream.upstream }}</n-text>
            </n-el>
            <n-el class="stream-actions">
              <n-switch
                size="small"
                :value="stream.enabled"
                :loading="busyAction === `stream-toggle-${stream.id}`"
                :disabled="busyAction !== '' && busyAction !== `stream-toggle-${stream.id}`"
                @update:value="(value: boolean | string | number) => toggleStream(stream, Boolean(value))"
              />
              <n-button
                size="small"
                :disabled="busyAction !== '' || !status?.enabled"
                @click="openEditStream(stream)"
              >
                编辑
              </n-button>
              <n-button
                size="small"
                type="error"
                ghost
                :loading="busyAction === `stream-delete-${stream.id}`"
                :disabled="busyAction !== '' && busyAction !== `stream-delete-${stream.id}`"
                @click="confirmDeleteStream(stream)"
              >
                删除
              </n-button>
            </n-el>
          </n-el>
        </n-el>
      </n-card>

      <!-- 日志 -->
      <n-card class="nginx-card">
        <template #header>
          <n-el class="card-head">
            <n-el tag="span" class="card-title">运行日志</n-el>
            <n-el class="head-actions">
              <n-button
                v-for="option in logKindOptions"
                :key="option.value"
                size="small"
                :type="logKind === option.value ? 'primary' : 'default'"
                :secondary="logKind !== option.value"
                @click="onLogKindChange(option.value as 'error' | 'access' | 'stream')"
              >
                {{ option.label }}
              </n-button>
              <n-select
                v-model:value="logLines"
                :options="logLineOptions"
                size="small"
                class="log-lines"
                @update:value="loadLogs"
              />
              <n-button size="small" quaternary :loading="logLoading" @click="loadLogs">刷新</n-button>
            </n-el>
          </n-el>
        </template>

        <n-el v-if="logView" class="cfg-meta">
          <n-el tag="span" class="meta-path" :title="logView.path">{{ logView.path }}</n-el>
          <n-tag size="small" :bordered="false" :type="logView.exists ? 'success' : 'default'">
            {{ logView.exists ? formatBytes(logView.bytes) : '日志文件尚未生成' }}
          </n-tag>
          <n-el tag="span" v-if="logView.modified_at" class="meta-item">
            修改于 {{ formatTime(logView.modified_at) }}
          </n-el>
        </n-el>
        <n-el tag="pre" class="code-block log-block">{{
          logView?.exists ? logView.content || '（日志为空）' : '（尚未生成日志文件；启用并运行 nginx 后产生）'
        }}</n-el>
      </n-card>

    <!-- nginx.conf 预览弹窗 -->
    <n-modal
      v-model:show="configModalOpen"
      preset="card"
      :style="{ width: '960px', maxWidth: '94vw' }"
      :bordered="false"
    >
      <template #header>
        <n-el tag="span" class="card-title">
          nginx.conf 预览（只读）
          <InfoTip
            text="配置完全由页面上的结构化字段生成，不接受直接编辑原始 nginx.conf。这里展示的是按当前数据库内容渲染的配置；「已应用」表示磁盘上的 nginx.conf 与当前内容一致。"
          />
        </n-el>
      </template>

      <n-el class="modal-body">
        <n-el v-if="configView" class="cfg-meta">
          <n-tag size="small" :bordered="false" :type="configView.applied ? 'success' : 'warning'">
            {{ configView.applied ? '已应用' : '未应用' }}
          </n-tag>
          <n-el tag="span" class="meta-path" :title="configView.path">{{ configView.path }}</n-el>
          <n-tag size="small" :bordered="false" :type="configView.exists ? 'success' : 'default'">
            {{ configView.exists ? '磁盘文件存在' : '尚未生成文件' }}
          </n-tag>
          <n-el tag="span" class="meta-item">{{ formatBytes(configView.bytes) }}</n-el>
          <n-el tag="span" v-if="configView.modified_at" class="meta-item">
            修改于 {{ formatTime(configView.modified_at) }}
          </n-el>
          <n-el tag="span" class="meta-item">
            {{
              configView.backup_exists
                ? `已有备份 nginx.conf.bak（${formatTime(configView.backup_modified_at)}）`
                : '尚无备份'
            }}
          </n-el>
        </n-el>

        <n-alert
          v-for="(warning, index) in configView?.warnings ?? []"
          :key="index"
          type="warning"
          :bordered="false"
          class="card-alert"
          :title="warning"
        />

        <n-el tag="pre" class="code-block modal-code">{{ configView?.content || '（暂无配置）' }}</n-el>
      </n-el>

      <template #footer>
        <n-el class="modal-footer">
          <n-text depth="3" class="modal-hint">
            预览内容由站点 / TCP 代理与全局设置实时生成；保存站点或修改端口后点「应用配置」才会写入磁盘。
          </n-text>
          <n-el class="modal-foot-actions">
            <n-button :loading="configLoading" @click="reloadConfigInModal">刷新</n-button>
            <n-button quaternary :disabled="!configView?.content" @click="copyConfig">复制</n-button>
            <n-button type="primary" @click="configModalOpen = false">关闭</n-button>
          </n-el>
        </n-el>
      </template>
    </n-modal>

    <!-- 站点编辑弹窗 -->
    <n-modal
      v-model:show="siteModalOpen"
      preset="card"
      :style="{ width: '880px', maxWidth: '94vw' }"
      :bordered="false"
      :title="siteModalTitle"
    >
      <n-el class="modal-body">
        <n-form label-placement="top" :show-feedback="false" class="modal-form">
          <n-el class="modal-grid">
            <n-form-item label="站点域名">
              <n-select
                v-model:value="siteForm.domain"
                :options="domainOptions"
                filterable
                placeholder="选择「域名管理」里已有的域名"
              />
            </n-form-item>
            <n-form-item label="启用站点">
              <n-switch v-model:value="siteForm.enabled" />
            </n-form-item>
          </n-el>
        </n-form>
        <n-text depth="3" class="hint-line">
          该域名在启用内置 nginx 且此站点启用时，frpc 会将其 https2http 后端改为 127.0.0.1:{{
            status?.http_port ?? 18080
          }}；路径匹配顺序由 nginx 按最长前缀决定（/ 兜底）。
        </n-text>

        <n-el class="route-editor-head">
          <n-text strong>路径路由（{{ siteForm.routes.length }}）</n-text>
          <n-button size="small" :disabled="siteForm.routes.length >= 64" @click="addRouteRow">
            添加路径
          </n-button>
        </n-el>
        <n-el v-if="siteForm.routes.length === 0" class="empty-hint">
          <n-text depth="3">至少添加一条路径路由，例如路径 / 转发到 http://127.0.0.1:80。</n-text>
        </n-el>
        <n-el class="route-editor-list">
          <n-el v-for="(route, index) in siteForm.routes" :key="index" class="route-editor-item">
            <n-el class="route-editor-line">
              <n-input
                v-model:value="route.path"
                placeholder="/ 或 /music"
                class="route-input-path"
                :disabled="busyAction === 'site-save'"
              />
              <n-el tag="span" class="route-arrow">→</n-el>
              <n-input
                v-model:value="route.upstream"
                placeholder="http://127.0.0.1:8080 或 https://host:port"
                class="route-input-upstream"
                :disabled="busyAction === 'site-save'"
              />
              <n-button
                size="small"
                type="error"
                ghost
                :disabled="busyAction === 'site-save'"
                @click="removeRouteRow(index)"
              >
                删除
              </n-button>
            </n-el>
            <n-el class="route-editor-flags">
              <n-checkbox v-model:checked="route.strip_prefix" :disabled="busyAction === 'site-save'">
                去掉路径前缀（/music/a → 后端收到 /a）
              </n-checkbox>
              <n-checkbox v-model:checked="route.websocket" :disabled="busyAction === 'site-save'">
                转发 WebSocket
              </n-checkbox>
              <n-input
                v-model:value="route.host_header"
                placeholder="Host 头覆写（可选，留空原样传递）"
                size="small"
                class="route-input-host"
                :disabled="busyAction === 'site-save'"
              />
            </n-el>
          </n-el>
        </n-el>
      </n-el>

      <template #footer>
        <n-el class="modal-footer">
          <n-text depth="3" class="modal-hint">
            保存后会立即校验并应用 nginx 配置；失败会回滚，不保存本次修改。
          </n-text>
          <n-el class="modal-foot-actions">
            <n-button :disabled="busyAction === 'site-save'" @click="siteModalOpen = false">取消</n-button>
            <n-button type="primary" :loading="busyAction === 'site-save'" @click="submitSite">
              保存并应用
            </n-button>
          </n-el>
        </n-el>
      </template>
    </n-modal>

    <!-- TCP 代理编辑弹窗 -->
    <n-modal
      v-model:show="streamModalOpen"
      preset="card"
      :style="{ width: '620px', maxWidth: '94vw' }"
      :bordered="false"
      :title="streamModalTitle"
    >
      <n-el class="modal-body">
        <n-form label-placement="top" :show-feedback="false" class="modal-form">
          <n-el class="modal-grid">
            <n-form-item label="名称（可选）">
              <n-input
                v-model:value="streamForm.name"
                placeholder="例如 rdp / vnc"
                :disabled="busyAction === 'stream-save'"
              />
            </n-form-item>
            <n-form-item label="启用">
              <n-switch v-model:value="streamForm.enabled" />
            </n-form-item>
            <n-form-item label="监听地址">
              <n-select
                v-model:value="streamForm.listen_addr"
                :options="listenAddrOptions"
                :disabled="busyAction === 'stream-save'"
              />
            </n-form-item>
            <n-form-item label="监听端口">
              <n-input-number
                v-model:value="streamForm.listen_port"
                :min="1"
                :max="65535"
                :show-button="false"
                placeholder="8443"
                style="width: 100%"
                :disabled="busyAction === 'stream-save'"
              />
            </n-form-item>
            <n-form-item label="后端地址（host:port）" class="modal-span">
              <n-input
                v-model:value="streamForm.upstream"
                placeholder="例如 192.168.1.5:3389"
                :disabled="busyAction === 'stream-save'"
              />
            </n-form-item>
          </n-el>
        </n-form>
        <n-text depth="3" class="hint-line">
          监听 0.0.0.0 会暴露在所有网卡（注意防火墙与云安全组）；监听 127.0.0.1 仅本机可访问（适合配合 frpc
          自定义 tcp 代理转发）。端口不能与面板端口、frpc 管理端口、HTTP 端口或已启用的其他 TCP 代理冲突。
        </n-text>
      </n-el>

      <template #footer>
        <n-el class="modal-footer">
          <n-text depth="3" class="modal-hint">
            保存后会立即校验并应用 nginx 配置；失败会回滚，不保存本次修改。
          </n-text>
          <n-el class="modal-foot-actions">
            <n-button :disabled="busyAction === 'stream-save'" @click="streamModalOpen = false">取消</n-button>
            <n-button type="primary" :loading="busyAction === 'stream-save'" @click="submitStream">
              保存并应用
            </n-button>
          </n-el>
        </n-el>
      </template>
    </n-modal>
  </n-el>
</template>

<style scoped>
/* Naive UI 卡片内容区类名是 .n-card-content（不是 .n-card__content） */
.nginx-card :deep(.n-card-content) {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
}

.nginx-card :deep(.n-card-content) > * {
  margin: 0;
}

.card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  width: 100%;
}

.card-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 15px;
  font-weight: 600;
  line-height: 1.4;
}

.card-head-right {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}

.enable-label {
  font-size: 12.5px;
}

.card-alert {
  margin: 0;
}

.apply-alert :deep(.n-alert-body__content) {
  word-break: break-word;
}

.hint-line {
  display: block;
  margin: 0;
  font-size: 12.5px;
  line-height: 1.6;
}

/* ── 状态网格 ─────────────────────────────────────────────── */

.stat-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(210px, 1fr));
  gap: 12px;
}

.stat-item {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  padding: 12px 14px;
  border: 1px solid var(--n-border-color, #eef0f3);
  border-radius: 9px;
  background: var(--n-body-color, #fafbfc);
}

/* 可执行文件 / 配置文件在宽屏并排各占一半，窄屏自动换行占满整行 */
.stat-wide {
  grid-column: span 2;
}

.stat-label {
  font-size: 12px;
  color: var(--n-text-color-3, #86909c);
}

.stat-value {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
  font-size: 13px;
  color: var(--n-text-color-1, #1f2329);
  word-break: break-all;
}

.stat-value.mono {
  font-family: var(--n-font-family-mono, ui-monospace, SFMono-Regular, Menlo, Consolas, monospace);
  font-size: 12.5px;
}

.stat-hint {
  font-size: 12px;
}

/* ── 控制条 ───────────────────────────────────────────────── */

.control-row {
  display: flex;
  align-items: flex-end;
  justify-content: space-between;
  gap: 16px;
  flex-wrap: wrap;
}

.version-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px 16px;
  flex-wrap: wrap;
  padding: 12px 14px;
  border: 1px solid var(--n-border-color, #eef0f3);
  border-radius: 10px;
  background: var(--n-body-color, #fafbfc);
}

.version-info {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
  flex: 1;
}

.version-title {
  font-size: 13px;
  font-weight: 600;
  color: var(--n-text-color-1, #1f2329);
}

.version-hint {
  font-size: 12px;
  line-height: 1.6;
  color: var(--n-text-color-3, #86909c);
}

.port-control {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.control-label {
  font-size: 12.5px;
}

.port-inputs {
  display: flex;
  align-items: center;
  gap: 8px;
}

.port-input {
  width: 150px;
}

.control-buttons {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

/* ── 站点 / TCP 列表 ──────────────────────────────────────── */

.site-list,
.stream-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.site-item,
.stream-item {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px 14px;
  border: 1px solid var(--n-border-color, #eef0f3);
  border-radius: 10px;
  background: var(--n-body-color, #fafbfc);
}

.stream-item {
  flex-direction: row;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  flex-wrap: wrap;
}

.site-item.is-disabled,
.stream-item.is-disabled {
  opacity: 0.62;
}

.site-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.site-title {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
}

.site-domain,
.stream-name {
  font-size: 14px;
}

.site-actions,
.stream-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.route-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.route-row {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
}

.route-path {
  font-size: 12.5px;
}

.route-upstream {
  font-size: 12.5px;
  word-break: break-all;
}

.route-arrow {
  color: var(--n-text-color-3, #86909c);
  font-size: 12.5px;
}

.route-tags {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  margin-left: auto;
}

.stream-main {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
}

.stream-endpoint {
  font-size: 12.5px;
  word-break: break-all;
}

.empty-hint {
  padding: 2px;
  font-size: 13px;
  line-height: 1.7;
}

/* ── 配置预览 / 日志 ──────────────────────────────────────── */

.head-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.log-lines {
  width: 96px;
}

.cfg-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  margin: 0;
  font-size: 12px;
  color: var(--n-text-color-3, #86909c);
}

.meta-path {
  min-width: 0;
  font-family: var(--n-font-family-mono, ui-monospace, SFMono-Regular, Menlo, Consolas, monospace);
  font-size: 12px;
  word-break: break-all;
}

.meta-item {
  font-size: 12px;
}

.code-block {
  margin: 0;
  max-height: 420px;
  overflow: auto;
  padding: 12px 14px;
  border: 1px solid var(--n-border-color, #eef0f3);
  border-radius: 9px;
  background: var(--n-code-color, #f6f8fa);
  color: var(--n-text-color-1, #1f2329);
  font-family: var(--n-font-family-mono, ui-monospace, SFMono-Regular, Menlo, Consolas, monospace);
  font-size: 12px;
  line-height: 1.6;
  white-space: pre;
  tab-size: 2;
}

.log-block {
  min-height: 120px;
  max-height: 320px;
  white-space: pre-wrap;
  word-break: break-word;
}

.modal-code {
  max-height: min(58vh, 560px);
}

/* ── 弹窗 ─────────────────────────────────────────────────── */

.modal-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

.modal-form :deep(.n-form-item-label) {
  padding-bottom: 4px;
  font-size: 12.5px;
}

.modal-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  gap: 12px 16px;
  align-items: start;
}

.modal-span {
  grid-column: 1 / -1;
}

.route-editor-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  margin: 0;
  font-size: 13.5px;
}

.route-editor-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
  max-height: 46vh;
  overflow: auto;
  padding-right: 2px;
}

.route-editor-item {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid var(--n-border-color, #eef0f3);
  border-radius: 10px;
  background: var(--n-body-color, #fafbfc);
}

.route-editor-line {
  display: flex;
  align-items: center;
  gap: 8px;
}

.route-input-path {
  width: 170px;
  flex-shrink: 0;
}

.route-input-upstream {
  flex: 1;
  min-width: 0;
}

.route-editor-flags {
  display: flex;
  align-items: center;
  gap: 8px 14px;
  flex-wrap: wrap;
}

.route-input-host {
  flex: 1;
  min-width: 200px;
}

.modal-footer {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.modal-hint {
  font-size: 12px;
}

.modal-foot-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-left: auto;
}

@media (max-width: 640px) {
  .stat-wide {
    grid-column: 1 / -1;
  }

  .route-editor-line {
    flex-wrap: wrap;
  }

  .route-input-path {
    width: 100%;
  }

  .modal-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
