import { h } from 'vue'
import { NIcon } from 'naive-ui'

/**
 * 手绘线性图标（24 viewBox、描边 currentColor），
 * 统一用 Naive UI 的 NIcon 包装（尺寸 / 颜色 / 与 NButton、NMenu 图标位集成）。
 * 每个图标都是一个函数式组件：`<MoonIcon :size="18" />` 或 `() => h(MoonIcon)`。
 */
export interface IconProps {
  size?: number
}

function icon(paths: string[]) {
  return (props: IconProps = {}) =>
    h(
      NIcon,
      { size: props.size ?? 18 },
      {
        default: () =>
          h(
            'svg',
            {
              viewBox: '0 0 24 24',
              fill: 'none',
              'aria-hidden': 'true',
            },
            paths.map((d) =>
              h('path', {
                d,
                stroke: 'currentColor',
                'stroke-width': 1.9,
                'stroke-linecap': 'round',
                'stroke-linejoin': 'round',
              }),
            ),
          ),
      },
    )
}

/** 导航：首页 */
export const OverviewIcon = icon([
  'M4 11.2 12 4l8 7.2M6.6 9.8V20h10.8V9.8M10 20v-5.5h4V20',
])

/** 导航：域名管理 */
export const DomainsIcon = icon([
  'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z',
  'M3 12h18',
  'M12 3c2.4 2.5 3.7 5.5 3.7 9s-1.3 6.5-3.7 9c-2.4-2.5-3.7-5.5-3.7-9S9.6 5.5 12 3z',
])

/** 导航：穿透服务 */
export const FrpcIcon = icon([
  'M4 5h16v6H4z',
  'M4 13h16v6H4z',
  'M7.5 8h.01',
  'M7.5 16h.01',
  'M11 8h6',
  'M11 16h6',
])

/** 导航：反代服务 */
export const NginxIcon = icon([
  'M4 5h16v14H4z',
  'M4 9.5h16',
  'M8 7.3h.01',
  'M10.4 7.3h.01',
  'M9 13.2l2 1.4-2 1.4',
  'M12.6 15.6h2.4',
])

/** 导航：系统设置 */
export const SettingsIcon = icon([
  'M4 7h9M17 7h3M4 17h3M11 17h9M15 4.8v4.4M9 14.8v4.4',
])

/** 导航：日志列表 */
export const EventsIcon = icon([
  'M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01',
])

/** 导航：使用帮助 */
export const HelpIcon = icon([
  'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18z',
  'M9.6 9.4a2.5 2.5 0 1 1 3.4 2.3c-.7.3-1 .8-1 1.6M12 16.6h.01',
])

/** 移动端菜单 */
export const MenuIcon = icon(['M4 6h16', 'M4 12h16', 'M4 18h16'])

/** 界面语言：地球 */
export const GlobeIcon = icon([
  'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z',
  'M3 12h18',
  'M12 3a14.5 14.5 0 0 1 0 18 14.5 14.5 0 0 1 0-18z',
])

/** 外观：月亮 */
export const MoonIcon = icon(['M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79Z'])

/** 主题：调色板 */
export const PaletteIcon = icon([
  'M12 2C6.5 2 2 6.5 2 12s4.5 10 10 10c.93 0 1.65-.75 1.65-1.69 0-.44-.18-.83-.44-1.12-.29-.29-.44-.66-.44-1.13A1.64 1.64 0 0 1 14.44 16.4h2c3.05 0 5.55-2.5 5.55-5.56C21.97 6.01 17.46 2 12 2z',
  'M13.5 6.5h.01',
  'M17.5 10.5h.01',
  'M8.5 7.5h.01',
  'M6.5 12.5h.01',
])

/** 退出登录：开门 */
export const LogOutIcon = icon([
  'M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4',
  'M16 17l5-5-5-5',
  'M21 12H9',
])

/** 收起/展开（收起态由 CSS 旋转 180°） */
export const ChevronLeftIcon = icon(['M15 18l-6-6 6-6'])

/** 下拉展开提示 */
export const CaretDownIcon = icon(['M6 9l6 6 6-6'])
