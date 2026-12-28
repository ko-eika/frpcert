<script setup lang="ts">
import { onUnmounted, ref } from 'vue'
import FrpcClientConfigCard from '../components/frpc/FrpcClientConfigCard.vue'
import FrpcConfigModal from '../components/frpc/FrpcConfigModal.vue'
import FrpcProxiesCard from '../components/frpc/FrpcProxiesCard.vue'
import FrpcRuntimeCard from '../components/frpc/FrpcRuntimeCard.vue'
import { loadConfig } from '../stores/frpc'

const runtimeCard = ref<InstanceType<typeof FrpcRuntimeCard> | null>(null)
const configCard = ref<InstanceType<typeof FrpcClientConfigCard> | null>(null)
const configModal = ref<InstanceType<typeof FrpcConfigModal> | null>(null)

let refreshTimers: number[] = []

function scheduleRefresh(delays: number[]) {
  for (const handle of refreshTimers) window.clearTimeout(handle)
  refreshTimers = delays.map((delay) =>
    window.setTimeout(() => {
      void runtimeCard.value?.loadStatus(false)
      void loadConfig(false)
    }, delay),
  )
}

function openConfig() {
  void configModal.value?.openConfigModal()
}

function onConfigSaved() {
  scheduleRefresh([900, 2600, 5000])
}

function onConfigSynced() {
  void configCard.value?.reloadSettings(false)
}

function onConfigApplied() {
  scheduleRefresh([900, 2600, 5000])
  void runtimeCard.value?.loadStatus(false)
}

function onProxiesChanged() {
  scheduleRefresh([900, 2600, 5000])
}

onUnmounted(() => {
  for (const handle of refreshTimers) window.clearTimeout(handle)
  refreshTimers = []
})
</script>

<template>
  <n-el class="page">
    <FrpcRuntimeCard ref="runtimeCard" />
    <FrpcClientConfigCard ref="configCard" @saved="onConfigSaved" @open-config="openConfig" />
    <FrpcProxiesCard @changed="onProxiesChanged" />
    <FrpcConfigModal ref="configModal" @synced="onConfigSynced" @applied="onConfigApplied" />
  </n-el>
</template>
