<script setup lang="ts">
import { computed, h, onMounted, onUnmounted, ref } from 'vue'
import { RouterLink, useRoute, useRouter } from 'vue-router'
import {
  NAvatar,
  NDropdown,
  NEl,
  NIcon,
  NLayout,
  NLayoutContent,
  NLayoutHeader,
  NLayoutSider,
  NMenu,
  useMessage,
} from 'naive-ui'
import type { MenuOption } from 'naive-ui'
import { errorMessage } from '../api/http'
import { useAuthStore } from '../stores/auth'
import InfoTip from '../components/InfoTip.vue'

const route = useRoute()
const router = useRouter()
const auth = useAuthStore()
const message = useMessage()

/** 用内联 SVG 路径作为菜单图标（颜色跟随菜单文字 currentColor）。 */
function icon(d: string) {
  return () =>
    h(NIcon, { size: 18 }, {
      default: () =>
        h('svg', {
          class: 'nav-icon',
          viewBox: '0 0 24 24',
          innerHTML: `<path d="${d}" />`,
        }),
    })
}

const icons = {
  overview: icon('M4 11.2 12 4l8 7.2M6.6 9.8V20h10.8V9.8M10 20v-5.5h4V20'),
  domains: icon(
    'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c2.4 2.5 3.7 5.5 3.7 9s-1.3 6.5-3.7 9c-2.4-2.5-3.7-5.5-3.7-9S9.6 5.5 12 3z',
  ),
  nginx: icon(
    'M4 5h16v14H4zM4 9.5h16M8 7.3h.01M10.4 7.3h.01M9 13.2l2 1.4-2 1.4M12.6 15.6h2.4',
  ),
  frpc: icon('M4 5h16v6H4zM4 13h16v6H4zM7.5 8h.01M7.5 16h.01M11 8h6M11 16h6'),
  settings: icon('M4 7h9M17 7h3M4 17h3M11 17h9M15 4.8v4.4M9 14.8v4.4'),
  events: icon('M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01'),
  help: icon('M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zM9.6 9.4a2.5 2.5 0 1 1 3.4 2.3c-.7.3-1 .8-1 1.6M12 16.6h.01'),
}

const menuOptions: MenuOption[] = [
  {
    label: () => h(RouterLink, { to: { name: 'overview' } }, { default: () => '首页' }),
    key: 'overview',
    icon: icons.overview,
  },
  {
    label: () => h(RouterLink, { to: { name: 'domains' } }, { default: () => '域名管理' }),
    key: 'domains',
    icon: icons.domains,
  },
  {
    label: () => h(RouterLink, { to: { name: 'frpc' } }, { default: () => '穿透服务' }),
    key: 'frpc',
    icon: icons.frpc,
  },
  {
    label: () => h(RouterLink, { to: { name: 'nginx' } }, { default: () => '反代服务' }),
    key: 'nginx',
    icon: icons.nginx,
  },
  {
    label: () => h(RouterLink, { to: { name: 'settings' } }, { default: () => '系统设置' }),
    key: 'settings',
    icon: icons.settings,
  },
  {
    label: () => h(RouterLink, { to: { name: 'events' } }, { default: () => '日志列表' }),
    key: 'events',
    icon: icons.events,
  },
  {
    label: () => h(RouterLink, { to: { name: 'help' } }, { default: () => '使用帮助' }),
    key: 'help',
    icon: icons.help,
  },
]

const userOptions = [{ label: '退出登录', key: 'logout' }]
const activeKey = computed(() => (typeof route.name === 'string' ? route.name : 'overview'))
const pageTitle = computed(() => (typeof route.meta.title === 'string' ? route.meta.title : ''))
const pageDesc = computed(() => (typeof route.meta.desc === 'string' ? route.meta.desc : ''))

// 窄屏自动折叠侧边栏为图标栏
const collapsed = ref(false)
let media: MediaQueryList | null = null
function applyViewport() {
  if (media) collapsed.value = media.matches
}

onMounted(() => {
  media = window.matchMedia('(max-width: 960px)')
  applyViewport()
  media.addEventListener('change', applyViewport)
})

onUnmounted(() => {
  media?.removeEventListener('change', applyViewport)
})

async function onUserSelect(key: string) {
  if (key !== 'logout') return
  try {
    await auth.logout()
    message.success('已退出登录')
    await router.replace({ name: 'login' })
  } catch (error) {
    message.error(errorMessage(error, '退出登录失败'))
    if (!auth.authenticated) await router.replace({ name: 'login' })
  }
}
</script>

<template>
  <n-layout has-sider class="layout">
    <n-layout-sider
      bordered
      collapse-mode="width"
      :width="220"
      :collapsed-width="68"
      :collapsed="collapsed"
      :native-scrollbar="false"
      class="sider"
      :class="{ 'is-collapsed': collapsed }"
    >
      <n-el class="sider-inner">
        <n-el class="brand">
          <n-el class="brand-logo" aria-hidden="true">
            <svg viewBox="0 0 24 24" class="brand-svg">
              <path d="M12 3l7 3v5c0 4.4-2.9 8.3-7 9.5C7.9 19.3 5 15.4 5 11V6l7-3z" />
              <path d="M9.2 12.2l2 2 3.8-4" />
            </svg>
          </n-el>
          <n-el class="brand-text">
            <n-el class="brand-name">FrpCert</n-el>
            <n-el class="brand-sub">证书 · HTTPS 隧道</n-el>
          </n-el>
        </n-el>

        <n-menu
          :value="activeKey"
          :options="menuOptions"
          :collapsed="collapsed"
          :collapsed-width="68"
          :collapsed-icon-size="20"
          :indent="18"
          :root-indent="18"
        />
      </n-el>
    </n-layout-sider>

    <n-layout class="main">
      <n-layout-header bordered class="header">
        <n-el class="header-left">
          <n-el class="page-title">
            {{ pageTitle }}
            <InfoTip v-if="pageDesc" :text="pageDesc" :size="16" placement="bottom-start" />
          </n-el>
        </n-el>
        <n-dropdown :options="userOptions" trigger="click" @select="onUserSelect">
          <n-el tag="button" type="button" class="user-btn">
            <n-avatar round :size="28" color="var(--fc-primary-soft)" style="color: var(--fc-primary); font-weight: 600">
              {{ auth.username.slice(0, 1).toUpperCase() || '?' }}
            </n-avatar>
            <n-el tag="span" class="user-name">{{ auth.username }}</n-el>
            <svg class="user-caret" viewBox="0 0 24 24">
              <path d="M6 9l6 6 6-6" />
            </svg>
          </n-el>
        </n-dropdown>
      </n-layout-header>

      <n-layout-content class="content" :native-scrollbar="false">
        <n-el class="page-container">
          <router-view />
        </n-el>
      </n-layout-content>
    </n-layout>
  </n-layout>
</template>

<style scoped>
.layout {
  height: 100vh;
  height: 100dvh;
}

.sider {
  background: var(--fc-surface);
}

.sider-inner {
  height: 100%;
  display: flex;
  flex-direction: column;
  padding: 12px 10px 16px;
  overflow: hidden;
}

.brand {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 8px 18px;
}

.is-collapsed .brand {
  justify-content: center;
  padding: 6px 0 18px;
}

.brand-logo {
  width: 36px;
  height: 36px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 10px;
  background: linear-gradient(135deg, var(--fc-primary-hover) 0%, var(--fc-primary-deep) 100%);
  box-shadow: 0 4px 10px color-mix(in srgb, var(--fc-primary) 28%, transparent);
}

.brand-svg {
  width: 21px;
  height: 21px;
  fill: none;
  stroke: var(--fc-surface);
  stroke-width: 1.9;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.brand-text {
  min-width: 0;
}

.brand-name {
  font-size: 17px;
  font-weight: 700;
  letter-spacing: 0.3px;
  line-height: 1.2;
  color: var(--fc-text);
}

.brand-sub {
  margin-top: 2px;
  font-size: 11px;
  color: var(--fc-text-tertiary);
  white-space: nowrap;
}

.is-collapsed .brand-text {
  display: none;
}

:deep(.nav-icon) {
  width: 1em;
  height: 1em;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.8;
  stroke-linecap: round;
  stroke-linejoin: round;
}

:deep(.n-menu-item-content-header a) {
  text-decoration: none;
}

.main {
  height: 100%;
  display: flex;
  flex-direction: column;
  min-width: 0;
}

/* n-layout 内部包了一层 scroll-container，需要让它撑满并把 header/content 作为 flex 子项 */
.main :deep(.n-layout-scroll-container) {
  height: 100%;
  display: flex;
  flex-direction: column;
}

.header {
  height: 56px;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  padding: 0 24px;
  background: var(--fc-surface);
}

.header-left {
  min-width: 0;
}

.page-title {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 17px;
  font-weight: 600;
  line-height: 1.3;
  color: var(--fc-text);
}

.user-btn {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 4px 10px 4px 4px;
  border: 1px solid transparent;
  border-radius: 999px;
  background: transparent;
  cursor: pointer;
  transition: background-color 0.15s ease;
}

.user-btn:hover {
  background: var(--fc-surface-subtle);
}

.user-name {
  font-size: 13px;
  color: var(--fc-text);
}

.user-caret {
  width: 14px;
  height: 14px;
  fill: none;
  stroke: var(--fc-text-tertiary);
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.content {
  flex: 1;
  min-height: 0;
  background: var(--fc-bg);
}

.content :deep(.n-scrollbar) {
  height: 100%;
}

.content :deep(.n-scrollbar-container) {
  height: 100%;
}

/* 内容区弹性撑满：不设宽度上限，两侧仅留自适应内边距 */
.page-container {
  width: 100%;
  max-width: none;
  padding: clamp(16px, 1.8vw, 28px) clamp(16px, 2.2vw, 36px) 48px;
}

@media (max-width: 768px) {
  .header {
    height: 52px;
    padding: 0 14px;
  }

  .page-container {
    padding: 14px 12px 32px;
  }
}
</style>
