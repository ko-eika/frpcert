<script setup lang="ts">
import { dateZhCN, zhCN } from 'naive-ui'
import { themeOverridesFor } from './theme'

// 主题覆盖统一来自 theme.ts（Naive 组件与手写 CSS 共用同一套 token）
const themeOverrides = themeOverridesFor()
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
