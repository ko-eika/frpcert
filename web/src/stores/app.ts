import { computed, ref, watch } from 'vue'
import { defineStore } from 'pinia'
import { i18n, type AppLocale } from '../i18n'
import {
  cssVarsFor,
  DEFAULT_THEME_COLOR,
  isThemeColorKey,
  normalizeHexColor,
  type ThemeColor,
} from '../theme'

export type ThemeMode = 'auto' | 'light' | 'dark'

const MODE_KEY = 'fc-theme-mode'
const COLOR_KEY = 'fc-theme-color'
const LOCALE_KEY = 'fc-locale'
const COLLAPSED_KEY = 'fc-sidebar-collapsed'

function readMode(): ThemeMode {
  const value = localStorage.getItem(MODE_KEY)
  return value === 'light' || value === 'dark' || value === 'auto'
    ? value
    : 'auto'
}

function readColor(): ThemeColor {
  const value = localStorage.getItem(COLOR_KEY)
  if (!value) return DEFAULT_THEME_COLOR
  if (isThemeColorKey(value)) return value
  return normalizeHexColor(value) ?? DEFAULT_THEME_COLOR
}

/**
 * 外观与偏好：深浅主题（默认跟随系统）、主题色、语言。
 * - 选择持久化到 localStorage
 * - 深浅 / 主题色以 data-theme 与 CSS 变量写入 <html>，供手写 CSS 消费
 * - 语言同步到 vue-i18n 与 <html lang>
 */
export const useAppStore = defineStore('app', () => {
  const mode = ref<ThemeMode>(readMode())
  const color = ref<ThemeColor>(readColor())
  const isCustomColor = computed(() => !isThemeColorKey(color.value))
  const locale = ref<AppLocale>(i18n.global.locale.value as AppLocale)

  // 侧边栏收起状态（仅桌面，移动端改用抽屉）
  const collapsed = ref(localStorage.getItem(COLLAPSED_KEY) === '1')

  const systemDark = ref(
    window.matchMedia('(prefers-color-scheme: dark)').matches,
  )
  window
    .matchMedia('(prefers-color-scheme: dark)')
    .addEventListener('change', (event) => {
      systemDark.value = event.matches
    })

  const isDark = computed(
    () =>
      mode.value === 'dark' || (mode.value === 'auto' && systemDark.value),
  )
  const isZh = computed(() => locale.value === 'zh-CN')

  function applyToDom() {
    const root = document.documentElement
    root.dataset.theme = isDark.value ? 'dark' : 'light'
    root.style.colorScheme = isDark.value ? 'dark' : 'light'
    const vars = cssVarsFor(color.value, isDark.value)
    for (const name of Object.keys(vars)) {
      root.style.setProperty(name, vars[name])
    }
  }
  watch([isDark, color], applyToDom, { immediate: true })

  watch(mode, (value) => localStorage.setItem(MODE_KEY, value))
  watch(color, (value) => localStorage.setItem(COLOR_KEY, value))
  watch(collapsed, (value) =>
    localStorage.setItem(COLLAPSED_KEY, value ? '1' : '0'),
  )
  watch(
    locale,
    (value) => {
      i18n.global.locale.value = value
      localStorage.setItem(LOCALE_KEY, value)
      document.documentElement.lang = value
    },
    // immediate：首次加载时同步 index.html 里静态写死的 lang
    { immediate: true },
  )

  function setMode(value: ThemeMode): void {
    mode.value = value
  }
  function setColor(value: ThemeColor): void {
    if (isThemeColorKey(value)) {
      color.value = value
      return
    }
    const normalized = normalizeHexColor(value)
    if (normalized) color.value = normalized
  }
  function setLocale(value: AppLocale): void {
    locale.value = value
  }
  function setCollapsed(value: boolean): void {
    collapsed.value = value
  }

  return {
    mode,
    color,
    isCustomColor,
    locale,
    isDark,
    isZh,
    collapsed,
    setMode,
    setColor,
    setLocale,
    setCollapsed,
  }
})
