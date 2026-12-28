<script setup lang="ts">
import { computed } from 'vue'
import { darkTheme, dateEnUS, dateZhCN, enUS, zhCN } from 'naive-ui'
import { useAppStore } from './stores/app'
import { themeOverridesFor } from './theme'

const app = useAppStore()
const themeOverrides = computed(() => themeOverridesFor(app.color, app.isDark))
</script>

<template>
  <n-config-provider
    :locale="app.isZh ? zhCN : enUS"
    :date-locale="app.isZh ? dateZhCN : dateEnUS"
    :theme="app.isDark ? darkTheme : null"
    :theme-overrides="themeOverrides"
  >
    <n-message-provider>
      <n-dialog-provider>
        <n-notification-provider>
          <router-view />
        </n-notification-provider>
      </n-dialog-provider>
    </n-message-provider>
  </n-config-provider>
</template>
