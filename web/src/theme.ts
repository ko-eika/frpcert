import type { GlobalThemeOverrides } from 'naive-ui'

/**
 * 主题系统（唯一来源）
 *
 * FrpCert 是内部运维面板，**仅提供浅色主题**（深色主题在 docs/STANDARDS.md 豁免），
 * 但所有颜色仍统一收口到这里：
 * - 品牌色：green（沿用 Naive 默认绿 #18a058），含 hover / pressed / deep / soft；
 * - 中性色：背景 / 表面 / 浮层 / 边框 / 文字 / 语义状态色；
 * - Naive UI 组件通过 `themeOverridesFor()` 注入 `NConfigProvider`；
 * - 手写 CSS 通过 `cssVarsFor()` 输出的 `--fc-*` 变量消费（`style.css` 的 `:root` 保留同值默认）。
 */

export interface ThemePalette {
  primary: string
  hover: string
  pressed: string
  deep: string
  soft: string
  softText: string
  ring: string
}

export const THEME_COLORS = {
  green: {
    primary: '#18a058',
    hover: '#36ad6a',
    pressed: '#0c7a43',
    deep: '#16834b',
    soft: '#e8f6ee',
    softText: '#16834b',
    ring: 'rgba(24, 160, 88, 0.2)',
  },
} satisfies Record<string, ThemePalette>

export type ThemeColorKey = keyof typeof THEME_COLORS
export const DEFAULT_THEME_COLOR: ThemeColorKey = 'green'

export interface NeutralTokens {
  bg: string
  surface: string
  surfaceSoft: string
  surfaceMuted: string
  surfaceSubtle: string
  border: string
  borderSoft: string
  borderStrong: string
  divider: string
  text: string
  textSecondary: string
  textTertiary: string
  textPlaceholder: string
  textDisabled: string
  success: string
  successSoft: string
  successText: string
  warning: string
  warningDeep: string
  warningSoft: string
  error: string
  errorSoft: string
  info: string
  codeBg: string
  codeText: string
  focusOutline: string
  shadow: string
  shadowSoft: string
  shadowStrong: string
  overlay: string
  backdrop: string
  neutralOverlay: string
}

export const NEUTRALS: NeutralTokens = {
  bg: '#f4f6f9',
  surface: '#ffffff',
  surfaceSoft: '#fafbfc',
  surfaceMuted: '#f7f9fb',
  surfaceSubtle: '#f2f4f7',
  border: '#e5e8ed',
  borderSoft: '#eef0f3',
  borderStrong: '#c9cdd4',
  divider: '#f0f2f5',
  text: '#1f2329',
  textSecondary: '#4e5969',
  textTertiary: '#86909c',
  textPlaceholder: '#98a2b3',
  textDisabled: '#b0b8c4',
  success: '#18a058',
  successSoft: '#e8f6ee',
  successText: '#16834b',
  warning: '#f0a020',
  warningDeep: '#c77000',
  warningSoft: '#fffaf0',
  error: '#d03050',
  errorSoft: '#fdecec',
  info: '#2080f0',
  codeBg: '#1f2329',
  codeText: '#e5e6eb',
  focusOutline: '#63b3ed',
  shadow: 'rgba(15, 23, 42, 0.08)',
  shadowSoft: 'rgba(15, 23, 42, 0.03)',
  shadowStrong: 'rgba(15, 23, 42, 0.16)',
  overlay: 'rgba(15, 23, 42, 0.06)',
  backdrop: 'rgba(255, 255, 255, 0.94)',
  neutralOverlay: 'rgba(128, 128, 128, 0.12)',
}

/** Naive UI 全局主题覆盖：与 `--fc-*` 使用同一套表面 / 文字 / 边框 token。 */
export function themeOverridesFor(key: ThemeColorKey = DEFAULT_THEME_COLOR): GlobalThemeOverrides {
  const p = THEME_COLORS[key]
  const n = NEUTRALS
  return {
    common: {
      primaryColor: p.primary,
      primaryColorHover: p.hover,
      primaryColorPressed: p.pressed,
      primaryColorSuppl: p.hover,
      fontFamily:
        "-apple-system, BlinkMacSystemFont, 'Segoe UI', 'PingFang SC', 'Hiragino Sans GB', 'Microsoft YaHei', sans-serif",
      borderRadius: '8px',
      borderRadiusSmall: '6px',
      textColorBase: n.text,
      textColor1: n.text,
      textColor2: n.text,
      textColor3: n.textSecondary,
      textColorDisabled: n.textDisabled,
      placeholderColor: n.textPlaceholder,
      placeholderColorDisabled: n.textDisabled,
      borderColor: n.border,
      dividerColor: n.borderSoft,
      cardColor: n.surface,
      modalColor: n.surface,
      popoverColor: n.surface,
      tableColor: n.surface,
      tableHeaderColor: n.surfaceSoft,
      bodyColor: n.bg,
      inputColor: n.surface,
      inputColorDisabled: n.surfaceSubtle,
      hoverColor: n.overlay,
      pressedColor: n.overlay,
      actionColor: n.overlay,
      tagColor: n.surfaceSubtle,
      railColor: n.border,
      progressRailColor: n.borderSoft,
    },
    Card: {
      borderRadius: '10px',
    },
    Dialog: {
      borderRadius: '10px',
    },
    Popover: {
      borderRadius: '10px',
    },
  }
}

/** 供手写 CSS 消费的 `--fc-*` 变量（写入 `<html>`，与 style.css 的 :root 默认值一致）。 */
export function cssVarsFor(
  key: ThemeColorKey = DEFAULT_THEME_COLOR,
): Record<string, string> {
  const p = THEME_COLORS[key]
  const n = NEUTRALS
  return {
    '--fc-primary': p.primary,
    '--fc-primary-hover': p.hover,
    '--fc-primary-pressed': p.pressed,
    '--fc-primary-deep': p.deep,
    '--fc-primary-soft': p.soft,
    '--fc-primary-soft-text': p.softText,
    '--fc-primary-ring': p.ring,
    '--fc-bg': n.bg,
    '--fc-surface': n.surface,
    '--fc-surface-soft': n.surfaceSoft,
    '--fc-surface-muted': n.surfaceMuted,
    '--fc-surface-subtle': n.surfaceSubtle,
    '--fc-border': n.border,
    '--fc-border-soft': n.borderSoft,
    '--fc-border-strong': n.borderStrong,
    '--fc-divider': n.divider,
    '--fc-text': n.text,
    '--fc-text-secondary': n.textSecondary,
    '--fc-text-tertiary': n.textTertiary,
    '--fc-text-placeholder': n.textPlaceholder,
    '--fc-text-disabled': n.textDisabled,
    '--fc-success': n.success,
    '--fc-success-soft': n.successSoft,
    '--fc-success-text': n.successText,
    '--fc-warning': n.warning,
    '--fc-warning-deep': n.warningDeep,
    '--fc-warning-soft': n.warningSoft,
    '--fc-error': n.error,
    '--fc-error-soft': n.errorSoft,
    '--fc-info': n.info,
    '--fc-code-bg': n.codeBg,
    '--fc-code-text': n.codeText,
    '--fc-focus-outline': n.focusOutline,
    '--fc-shadow': n.shadow,
    '--fc-shadow-soft': n.shadowSoft,
    '--fc-shadow-strong': n.shadowStrong,
    '--fc-overlay': n.overlay,
    '--fc-backdrop': n.backdrop,
    '--fc-neutral-overlay': n.neutralOverlay,
  }
}
