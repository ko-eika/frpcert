import type { GlobalThemeOverrides } from 'naive-ui'

/**
 * 主题系统（唯一来源）
 *
 * 与 EikaBill 对齐：支持 8 组预设主题色 + 自定义十六进制色，支持「跟随系统 / 浅色 / 深色」，
 * 颜色分两层：
 * - 品牌色：每组按浅 / 深模式分别推导（浅色用原色，深色向白色混合提亮，保证深色表面上可读）；
 * - 中性色：背景 / 表面 / 浮层 / 边框 / 文字 / 语义状态色，浅深各一套。
 *
 * 消费方式：
 * 1. Naive UI 组件：themeOverridesFor(color, isDark) 覆盖 common，注入 NConfigProvider；
 * 2. 手写 CSS：cssVarsFor(color, isDark) 写入 --fc-* 变量（浅 / 深各一套）；
 * 3. style.css 的 :root / [data-theme='dark'] 保留默认值，供首屏 JS 执行前使用。
 */

export interface ThemePalette {
  primary: string
  hover: string
  pressed: string
  deep: string
  soft: string
}

function hexToRgb(hex: string): [number, number, number] {
  const value = hex.slice(1)
  const full =
    value.length === 3
      ? value
          .split('')
          .map((c) => c + c)
          .join('')
      : value
  return [
    parseInt(full.slice(0, 2), 16),
    parseInt(full.slice(2, 4), 16),
    parseInt(full.slice(4, 6), 16),
  ]
}

function mixHex(from: string, to: string, ratio: number): string {
  const a = hexToRgb(from)
  const b = hexToRgb(to)
  const mixed = a.map((value, index) => Math.round(value * (1 - ratio) + b[index]! * ratio))
  return `#${mixed.map((v) => v.toString(16).padStart(2, '0')).join('')}`
}

function withAlpha(hex: string, alpha: number): string {
  const [r, g, b] = hexToRgb(hex)
  return `rgba(${r}, ${g}, ${b}, ${alpha})`
}

/** 规范化十六进制颜色：支持 #rgb / #rrggbb（可省略 #）；非法返回 null */
export function normalizeHexColor(value: string | null | undefined): string | null {
  if (!value) return null
  const match = /^#?([0-9a-f]{3}|[0-9a-f]{6})$/i.exec(value.trim())
  if (!match) return null
  let hex = match[1]!.toLowerCase()
  if (hex.length === 3) {
    hex = hex
      .split('')
      .map((c) => c + c)
      .join('')
  }
  return `#${hex}`
}

function relativeLuminance(hex: string): number {
  const [r, g, b] = hexToRgb(hex).map((value) => {
    const channel = value / 255
    return channel <= 0.03928
      ? channel / 12.92
      : ((channel + 0.055) / 1.055) ** 2.4
  }) as [number, number, number]
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

export function contrastTextFor(hex: string): string {
  return relativeLuminance(hex) > 0.45 ? '#111827' : '#ffffff'
}

/** 浅色模式下 hover / pressed 向黑色混合（比主色更深，同时文字对比度更高） */
function palette(primary: string, deep: string, soft: string): ThemePalette {
  return {
    primary,
    hover: mixHex(primary, '#000000', 0.08),
    pressed: mixHex(primary, '#000000', 0.18),
    deep,
    soft,
  }
}

export const THEME_COLORS = {
  green: palette('#047857', '#064e3b', '#e8f6ee'),
  blue: palette('#2563eb', '#1e3a8a', '#e8f0ff'),
  cyan: palette('#0e7490', '#164e63', '#e6fbff'),
  amber: palette('#b45309', '#78350f', '#fdf3e3'),
  red: palette('#b91c1c', '#7f1d1d', '#fdedec'),
  violet: palette('#7c3aed', '#4c1d95', '#f3ecfe'),
  pink: palette('#be185d', '#831843', '#fdedf5'),
  slate: palette('#475569', '#0f172a', '#eef2f7'),
} satisfies Record<string, ThemePalette>

export type ThemeColorKey = keyof typeof THEME_COLORS
export const DEFAULT_THEME_COLOR: ThemeColorKey = 'green'

export function isThemeColorKey(value: string): value is ThemeColorKey {
  return Object.prototype.hasOwnProperty.call(THEME_COLORS, value)
}

/** 颜色选择值：预设 key 或自定义十六进制颜色（#rrggbb） */
export type ThemeColor = ThemeColorKey | string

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
  textStrong: string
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
  infoSoft: string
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

export const NEUTRALS: { light: NeutralTokens; dark: NeutralTokens } = {
  light: {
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
    textStrong: '#111827',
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
    infoSoft: '#e8f3ff',
    codeBg: '#1f2329',
    codeText: '#e5e6eb',
    focusOutline: '#63b3ed',
    shadow: 'rgba(15, 23, 42, 0.08)',
    shadowSoft: 'rgba(15, 23, 42, 0.03)',
    shadowStrong: 'rgba(15, 23, 42, 0.16)',
    overlay: 'rgba(15, 23, 42, 0.06)',
    backdrop: 'rgba(255, 255, 255, 0.94)',
    neutralOverlay: 'rgba(128, 128, 128, 0.12)',
  },
  dark: {
    bg: '#0f172a',
    surface: '#1e293b',
    surfaceSoft: '#27354a',
    surfaceMuted: '#243247',
    surfaceSubtle: '#2b394e',
    border: '#334155',
    borderSoft: '#2b394e',
    borderStrong: '#475569',
    divider: '#2b394e',
    text: '#e2e8f0',
    textStrong: '#f1f5f9',
    textSecondary: '#94a3b8',
    textTertiary: '#8ba0b8',
    textPlaceholder: '#94a3b8',
    textDisabled: '#64748b',
    success: '#63e2b7',
    successSoft: '#173a33',
    successText: '#7ee2c2',
    warning: '#f2c97d',
    warningDeep: '#f2c97d',
    warningSoft: '#3a2f1c',
    error: '#f87171',
    errorSoft: '#3b1f24',
    info: '#60a5fa',
    infoSoft: '#1b2c44',
    codeBg: '#0b1220',
    codeText: '#cbd5e1',
    focusOutline: '#60a5fa',
    shadow: 'rgba(0, 0, 0, 0.38)',
    shadowSoft: 'rgba(0, 0, 0, 0.22)',
    shadowStrong: 'rgba(0, 0, 0, 0.5)',
    overlay: 'rgba(255, 255, 255, 0.07)',
    backdrop: 'rgba(30, 41, 59, 0.9)',
    neutralOverlay: 'rgba(255, 255, 255, 0.1)',
  },
}

interface ResolvedTheme {
  primary: string
  hover: string
  pressed: string
  deep: string
  soft: string
  softText: string
  contrast: string
  ring: string
  brandFrom: string
  brandTo: string
}

function paletteFor(color: ThemeColor): { palette: ThemePalette; custom: boolean } {
  if (isThemeColorKey(color)) {
    return { palette: THEME_COLORS[color], custom: false }
  }
  const primary = normalizeHexColor(color) ?? THEME_COLORS[DEFAULT_THEME_COLOR].primary
  return {
    custom: true,
    palette: {
      primary,
      hover: mixHex(primary, '#000000', 0.08),
      pressed: mixHex(primary, '#000000', 0.18),
      deep: mixHex(primary, '#000000', 0.42),
      soft: mixHex(primary, '#ffffff', 0.88),
    },
  }
}

/** 获取某个主题色选择值的主色（用于菜单色块 / 预览） */
export function themeColorSwatch(color: ThemeColor): string {
  return paletteFor(color).palette.primary
}

function resolveTheme(color: ThemeColor, isDark: boolean): ResolvedTheme {
  const { palette: c, custom } = paletteFor(color)
  if (!isDark) {
    return {
      primary: c.primary,
      hover: c.hover,
      pressed: c.pressed,
      deep: c.deep,
      soft: c.soft,
      softText: c.deep,
      contrast: custom ? contrastTextFor(c.primary) : '#ffffff',
      ring: withAlpha(c.primary, 0.2),
      brandFrom: c.deep,
      brandTo: c.primary,
    }
  }
  const lightBase = custom && relativeLuminance(c.primary) > 0.55
  const primary = mixHex(c.primary, '#ffffff', lightBase ? 0.12 : 0.46)
  const hover = mixHex(c.primary, '#ffffff', lightBase ? 0.26 : 0.58)
  const pressed = mixHex(c.primary, '#ffffff', lightBase ? 0.02 : 0.4)
  const soft = mixHex(NEUTRALS.dark.surface, primary, 0.18)
  return {
    primary,
    hover,
    pressed,
    deep: mixHex(c.primary, '#ffffff', 0.18),
    soft,
    softText: custom
      ? mixHex(primary, '#ffffff', 0.18)
      : mixHex(c.primary, '#ffffff', 0.66),
    contrast: '#0b1220',
    ring: withAlpha(primary, 0.3),
    brandFrom: c.deep,
    brandTo: c.primary,
  }
}

/** 某个主题色 + 深浅模式对应的 Naive UI 全局覆盖 */
export function themeOverridesFor(
  key: ThemeColor = DEFAULT_THEME_COLOR,
  isDark = false,
): GlobalThemeOverrides {
  const p = resolveTheme(key, isDark)
  const n = NEUTRALS[isDark ? 'dark' : 'light']
  return {
    common: {
      primaryColor: p.primary,
      primaryColorHover: p.hover,
      primaryColorPressed: p.pressed,
      primaryColorSuppl: p.primary,
      baseColor: p.contrast,
      fontFamily:
        "-apple-system, BlinkMacSystemFont, 'Segoe UI', 'PingFang SC', 'Hiragino Sans GB', 'Microsoft YaHei', sans-serif",
      borderRadius: '8px',
      borderRadiusSmall: '6px',
      textColorBase: n.text,
      textColor1: isDark ? n.textStrong : n.text,
      textColor2: n.text,
      textColor3: n.textSecondary,
      textColorDisabled: n.textDisabled,
      placeholderColor: n.textPlaceholder,
      placeholderColorDisabled: n.textDisabled,
      borderColor: n.border,
      dividerColor: n.borderSoft,
      cardColor: n.surface,
      modalColor: n.surface,
      popoverColor: isDark ? n.surfaceSoft : n.surface,
      tableColor: n.surface,
      tableHeaderColor: n.surfaceSoft,
      bodyColor: n.bg,
      inputColor: isDark ? n.surfaceSubtle : n.surface,
      inputColorDisabled: n.surfaceSubtle,
      hoverColor: n.overlay,
      pressedColor: n.overlay,
      actionColor: n.overlay,
      tagColor: n.surfaceSubtle,
      railColor: n.border,
      progressRailColor: n.borderSoft,
      scrollbarColor: isDark ? 'rgba(255, 255, 255, 0.22)' : 'rgba(15, 23, 42, 0.25)',
      scrollbarColorHover: isDark ? 'rgba(255, 255, 255, 0.36)' : 'rgba(15, 23, 42, 0.4)',
    },
    Menu: {
      colorItemActive: p.soft,
      textColorActive: p.softText,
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

/** 供手写 CSS 消费的 `--fc-*` 变量（写入 `<html>`，与 style.css 的默认值一致）。 */
export function cssVarsFor(
  key: ThemeColor = DEFAULT_THEME_COLOR,
  isDark = false,
): Record<string, string> {
  const p = resolveTheme(key, isDark)
  const n = NEUTRALS[isDark ? 'dark' : 'light']
  return {
    '--fc-primary': p.primary,
    '--fc-primary-hover': p.hover,
    '--fc-primary-pressed': p.pressed,
    '--fc-primary-deep': p.deep,
    '--fc-primary-soft': p.soft,
    '--fc-primary-soft-text': p.softText,
    '--fc-primary-contrast': p.contrast,
    '--fc-primary-ring': p.ring,
    '--fc-brand-gradient': `linear-gradient(135deg, ${p.brandFrom}, ${p.brandTo})`,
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
    '--fc-text-strong': n.textStrong,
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
    '--fc-info-soft': n.infoSoft,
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
