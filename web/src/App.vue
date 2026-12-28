<script setup lang="ts">
import {
  NConfigProvider,
  NDialogProvider,
  NMessageProvider,
  dateZhCN,
  zhCN,
} from 'naive-ui'
import type { GlobalThemeOverrides } from 'naive-ui'

const themeOverrides: GlobalThemeOverrides = {
  common: {
    primaryColor: '#18a058',
    primaryColorHover: '#36ad6a',
    primaryColorPressed: '#0c7a43',
    primaryColorSuppl: '#36ad6a',
    borderRadius: '8px',
    fontSize: '14px',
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
</script>

<template>
  <n-config-provider :locale="zhCN" :date-locale="dateZhCN" :theme-overrides="themeOverrides">
    <n-message-provider>
      <n-dialog-provider>
        <router-view />
      </n-dialog-provider>
    </n-message-provider>
  </n-config-provider>
</template>

<style>
html,
body,
#app {
  height: 100%;
  margin: 0;
}

*,
*::before,
*::after {
  box-sizing: border-box;
}

body {
  background: #f4f6f9;
  color: #1f2329;
  font-family:
    -apple-system, BlinkMacSystemFont, 'Segoe UI', 'PingFang SC', 'Hiragino Sans GB',
    'Microsoft YaHei', sans-serif;
  -webkit-font-smoothing: antialiased;
  -moz-osx-font-smoothing: grayscale;
}

.n-card {
  box-shadow: 0 1px 2px rgba(15, 23, 42, 0.03);
}

/* 说明图标（InfoTip）跟在表单标签 / 卡片标题后面时统一留间距 */
.n-form-item-label .info-tip,
.n-card-header__main .info-tip,
.section-title .info-tip,
.option-title .info-tip,
.stat-label .info-tip {
  margin-left: 5px;
}

.card-title {
  display: inline-flex;
  align-items: center;
}

/* 页面通用布局：每个视图的根节点用 .page，卡片之间统一 16px 间距 */
.page {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
}

.page a {
  color: #208a52;
}

.page a:hover {
  text-decoration: underline;
}

.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}
</style>
