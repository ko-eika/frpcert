<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { useI18n } from 'vue-i18n'
import { useRoute } from 'vue-router'
import AppSidebar from '../components/AppSidebar.vue'
import InfoTip from '../components/InfoTip.vue'
import { MenuIcon } from '../components/icons'
import { useAppStore } from '../stores/app'

const { t } = useI18n()
const route = useRoute()
const app = useAppStore()

/** 移动端抽屉开关（≤768px 侧栏隐藏，由顶栏菜单按钮打开） */
const drawerOpen = ref(false)

const pageTitle = computed(() => {
  const title = typeof route.meta.title === 'string' ? route.meta.title : ''
  return title ? t(title) : ''
})
const pageDesc = computed(() => {
  const desc = typeof route.meta.desc === 'string' ? route.meta.desc : ''
  return desc ? t(desc) : ''
})

// 路由切换后自动收起移动端抽屉
watch(
  () => route.fullPath,
  () => {
    drawerOpen.value = false
  },
)
</script>

<template>
  <n-el class="app-shell" :class="{ 'is-collapsed': app.collapsed }">
    <n-el tag="aside" class="app-sidebar">
      <AppSidebar
        :collapsed="app.collapsed"
        @toggle="app.setCollapsed(!app.collapsed)"
      />
    </n-el>

    <n-el tag="main" class="app-main">
      <n-el tag="header" class="app-header">
        <n-button
          class="mobile-nav-btn"
          quaternary
          circle
          :aria-label="t('打开导航菜单')"
          @click="drawerOpen = true"
        >
          <template #icon>
            <MenuIcon :size="18" />
          </template>
        </n-button>
        <n-el class="page-title">
          <n-el tag="h1" class="page-title-text">{{ pageTitle }}</n-el>
          <InfoTip
            v-if="pageDesc"
            :text="pageDesc"
            :size="16"
            placement="bottom-start"
          />
        </n-el>
      </n-el>

      <n-el class="app-content">
        <n-el class="page-container">
          <router-view />
        </n-el>
      </n-el>
    </n-el>

    <n-drawer v-model:show="drawerOpen" placement="left" :width="288">
      <n-drawer-content closable body-content-style="padding: 4px 8px 12px 12px;">
        <template #header>
          <n-el class="drawer-brand">
            <n-el tag="span" class="brand-mark" aria-hidden="true">
              <svg
                viewBox="0 0 24 24"
                xmlns="http://www.w3.org/2000/svg"
                fill="none"
              >
                <path
                  d="M12 3l7 3v5c0 4.4-2.9 8.3-7 9.5C7.9 19.3 5 15.4 5 11V6l7-3z"
                  stroke="currentColor"
                  stroke-width="1.9"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                />
                <path
                  d="M9.2 12.2l2 2 3.8-4"
                  stroke="currentColor"
                  stroke-width="1.9"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                />
              </svg>
            </n-el>
            <n-el tag="span">FrpCert</n-el>
          </n-el>
        </template>
        <AppSidebar :show-brand="false" :show-toggle="false" />
      </n-drawer-content>
    </n-drawer>
  </n-el>
</template>

<style scoped>
.app-shell {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  height: 100vh;
  height: 100dvh;
  background: var(--fc-bg);
}

.app-sidebar {
  width: 248px;
  overflow: hidden;
  background: var(--fc-surface);
  border-right: 1px solid var(--fc-border);
  transition: width 0.25s ease;
}

.app-shell.is-collapsed .app-sidebar {
  width: 64px;
}

.app-main {
  display: flex;
  flex-direction: column;
  min-width: 0;
  min-height: 0;
  height: 100%;
  overflow: hidden;
}

.app-header {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
  height: 56px;
  padding: 0 24px;
  background: var(--fc-surface);
  border-bottom: 1px solid var(--fc-border-soft);
}

.mobile-nav-btn {
  display: none;
  flex-shrink: 0;
}

.page-title {
  display: flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
}

.page-title-text {
  margin: 0;
  overflow: hidden;
  font-size: 17px;
  font-weight: 600;
  line-height: 1.3;
  color: var(--fc-text);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.app-content {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  background: var(--fc-bg);
  -webkit-overflow-scrolling: touch;
}

/* 内容区弹性撑满：不设宽度上限，两侧仅留自适应内边距 */
.page-container {
  width: 100%;
  max-width: none;
  padding: clamp(16px, 1.8vw, 28px) clamp(16px, 2.2vw, 36px) 48px;
}

.drawer-brand {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 15px;
  font-weight: 600;
}

.drawer-brand .brand-mark {
  display: grid;
  place-items: center;
  width: 32px;
  height: 32px;
  border-radius: 10px;
  background: var(--fc-brand-gradient);
  color: #fff;
  flex-shrink: 0;
}

.drawer-brand .brand-mark svg {
  width: 62%;
  height: 62%;
}

@media (max-width: 768px) {
  .app-shell {
    grid-template-columns: minmax(0, 1fr);
  }

  .app-sidebar {
    display: none;
  }

  .app-header {
    height: 52px;
    padding: 0 12px;
  }

  .mobile-nav-btn {
    display: inline-flex;
  }

  .page-title-text {
    font-size: 16px;
  }

  .page-container {
    padding: 14px 12px 32px;
  }
}

@media (max-width: 480px) {
  .page-container {
    padding: 12px 10px 28px;
  }
}
</style>
