<script setup lang="ts">
import { onMounted, onUnmounted, ref } from 'vue'
import NginxConfigModal from '../components/nginx/NginxConfigModal.vue'
import NginxLogsCard from '../components/nginx/NginxLogsCard.vue'
import NginxSitesCard from '../components/nginx/NginxSitesCard.vue'
import NginxStatusCard from '../components/nginx/NginxStatusCard.vue'
import NginxStreamsCard from '../components/nginx/NginxStreamsCard.vue'
import { useNginxStore } from '../stores/nginx'

const { loadError, refreshAll, loadStatusSilently } = useNginxStore()
const configModal = ref<InstanceType<typeof NginxConfigModal> | null>(null)

let pollTimer: number | undefined

function openConfig() {
  void configModal.value?.open()
}

onMounted(() => {
  void refreshAll()
  pollTimer = window.setInterval(() => {
    void loadStatusSilently()
  }, 5000)
})

onUnmounted(() => {
  if (pollTimer !== undefined) window.clearInterval(pollTimer)
})
</script>

<template>
  <n-el class="page">
    <n-alert v-if="loadError" type="error" :title="loadError" class="page-alert" />

    <!-- 内置 Nginx：开关、状态与全局操作 -->
    <NginxStatusCard @open-config="openConfig" />
    <!-- HTTP 站点 -->
    <NginxSitesCard />
    <!-- TCP 端口代理 -->
    <NginxStreamsCard />
    <!-- 日志 -->
    <NginxLogsCard />

    <!-- nginx.conf 预览弹窗 -->
    <NginxConfigModal ref="configModal" />
  </n-el>
</template>

<style scoped>
.page-alert {
  margin: 0;
}
</style>
