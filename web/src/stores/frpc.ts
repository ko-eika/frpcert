import { ref } from 'vue'
import { errorMessage, http } from '../api/http'
import type { CustomProxyView, FrpcConfigView } from '../api/types'

/**
 * Frpc 页内的共享状态：frpc.toml 视图与自定义代理列表。
 * 运行状态卡、客户端配置卡、代理卡与 frpc.toml 弹窗共用同一份数据，避免多层 props/emits 传递。
 */

const configView = ref<FrpcConfigView | null>(null)
const configLoading = ref(false)
const configError = ref('')

const proxies = ref<CustomProxyView[]>([])
const proxiesLoading = ref(false)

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

export function useFrpcConfig() {
  return { configView, configLoading, configError, loadConfig }
}

export function useFrpcProxies() {
  return { proxies, proxiesLoading }
}

export { configView, configLoading, configError, loadConfig, proxies, proxiesLoading }
