import axios from 'axios'

export interface ApiErrorBody {
  error?: { code?: string; message?: string }
}

let csrfToken = ''
let onUnauthorized: (() => void) | null = null

/** 设置后续非 GET 请求携带的 CSRF token（来自登录接口或 /auth/me）。 */
export function setCsrfToken(token: string) {
  csrfToken = token
}

/** 注册 401 处理（清空登录态并回到登录页）。 */
export function setUnauthorizedHandler(handler: () => void) {
  onUnauthorized = handler
}

/**
 * 部署路径前缀：来自 index.html 的 `<base href>`。
 * 根路径部署时是 `""`；`BASE_PATH=/frpcert` 时后端会把它改写成 `/frpcert/`。
 */
function resolveBasePath(): string {
  const href = document.querySelector('base')?.getAttribute('href') || '/'
  return href.replace(/\/+$/, '')
}

export const basePath = resolveBasePath()

export const http = axios.create({
  baseURL: `${basePath}/api`,
  timeout: 15000,
})

http.interceptors.request.use((config) => {
  const method = (config.method ?? 'get').toUpperCase()
  if (method !== 'GET' && method !== 'HEAD' && csrfToken) {
    config.headers.set('X-CSRF-Token', csrfToken)
  }
  return config
})

http.interceptors.response.use(
  (response) => response,
  (error) => {
    if (axios.isAxiosError(error) && error.response?.status === 401) {
      const url = error.config?.url ?? ''
      // 登录接口自身的 401 是「密码错误」，不做跳转
      if (!url.includes('/auth/login')) {
        onUnauthorized?.()
      }
    }
    return Promise.reject(error)
  },
)

/** 从 axios 错误里提取后端统一错误信息。 */
export function errorMessage(error: unknown, fallback = '请求失败'): string {
  if (axios.isAxiosError(error)) {
    const body = error.response?.data as ApiErrorBody | undefined
    if (body?.error?.message) return body.error.message
    if (error.message) return error.message
  }
  if (error instanceof Error && error.message) return error.message
  return fallback
}
