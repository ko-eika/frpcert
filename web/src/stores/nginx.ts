import { ref } from 'vue'
import { errorMessage, http } from '../api/http'
import type {
  DomainView,
  NginxConfigView,
  NginxSiteView,
  NginxStatus,
  NginxStreamView,
} from '../api/types'

/**
 * Nginx 页共享状态：状态卡、站点卡、TCP 代理卡与配置预览弹窗共用。
 * 变更类操作统一通过 busyAction 互斥，避免并发写入 nginx 配置。
 */

const loading = ref(true)
const loadError = ref('')
const busyAction = ref('')

const status = ref<NginxStatus | null>(null)
const sites = ref<NginxSiteView[]>([])
const streams = ref<NginxStreamView[]>([])
const domains = ref<DomainView[]>([])
const configView = ref<NginxConfigView | null>(null)
const httpPortDraft = ref<number | null>(null)

/** 配置 / 站点 / 代理变化后递增，日志卡监听后刷新日志。 */
const logReloadTick = ref(0)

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
    logReloadTick.value += 1
  } catch (error) {
    loadError.value = errorMessage(error, '加载 Nginx 状态失败')
  } finally {
    loading.value = false
    if (busyAction.value === 'refresh') busyAction.value = ''
  }
}

function reloadAfterConfigChange() {
  // 配置或站点变化后刷新预览与日志（失败不影响主流程）
  void Promise.allSettled([loadConfig()])
  logReloadTick.value += 1
}

export function useNginxStore() {
  return {
    loading,
    loadError,
    busyAction,
    status,
    sites,
    streams,
    domains,
    configView,
    httpPortDraft,
    logReloadTick,
    fetchStatus,
    loadStatusSilently,
    loadConfig,
    refreshAll,
    reloadAfterConfigChange,
  }
}
