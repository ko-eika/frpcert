import { createI18n } from 'vue-i18n'
import en from './en'
import zhCN from './zh-CN'

export type AppLocale = 'zh-CN' | 'en'

/**
 * 语言优先级：用户显式选择（localStorage）> 系统语言 > 简体中文。
 * 系统语言以 en 开头用英文，其余未适配语言回退中文。
 */
export function detectLocale(): AppLocale {
  try {
    const saved = localStorage.getItem('fc-locale')
    if (saved === 'zh-CN' || saved === 'en') {
      return saved
    }
  } catch {
    // 隐私模式等场景 localStorage 不可用，直接走系统语言
  }
  const tag = (typeof navigator !== 'undefined' ? navigator.language : '') ?? ''
  return tag.toLowerCase().startsWith('en') ? 'en' : 'zh-CN'
}

/**
 * 文案即键：`t('中文原文')`。
 * - 简体中文为默认语言，未在 zh-CN 中登记的中文键原样返回（missing 兜底）；
 * - 英文在 en.ts 中按同一中文键提供译文，未翻译时回退显示中文原文；
 * - messageResolver 关闭路径解析，允许键里出现标点（如「frpc.toml」）。
 */
export const i18n = createI18n({
  legacy: false,
  locale: detectLocale(),
  fallbackLocale: 'zh-CN',
  messages: {
    'zh-CN': zhCN,
    en,
  },
  missing: (locale, key) => (locale === 'zh-CN' ? key : undefined),
  messageResolver: (obj, path) =>
    obj && typeof obj === 'object' && path in obj
      ? (obj as Record<string, string>)[path]!
      : null,
  missingWarn: false,
  fallbackWarn: false,
})

export default i18n
