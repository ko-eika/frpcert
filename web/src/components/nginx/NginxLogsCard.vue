<script setup lang="ts">
import { onMounted, ref, watch } from 'vue'
import { useMessage } from 'naive-ui'
import { errorMessage, http } from '../../api/http'
import type { NginxLogView } from '../../api/types'
import { useNginxStore } from '../../stores/nginx'
import { formatTime } from '../../utils/format'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const message = useMessage()
const { logReloadTick } = useNginxStore()

const logKind = ref<'error' | 'access' | 'stream'>('error')
const logLines = ref(100)
const logView = ref<NginxLogView | null>(null)
const logLoading = ref(false)

const logKindOptions = [
  { label: '错误日志（error）', value: 'error' },
  { label: '访问日志（access）', value: 'access' },
  { label: 'TCP 代理日志（stream）', value: 'stream' },
]

const logLineOptions = [50, 100, 200, 500].map((n) => ({ label: `${n} 行`, value: n }))

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / 1024 / 1024).toFixed(2)} MB`
}

async function loadLogs() {
  logLoading.value = true
  try {
    const { data } = await http.get<NginxLogView>('/nginx/logs', {
      params: { kind: logKind.value, lines: logLines.value },
    })
    logView.value = data
  } catch (error) {
    logView.value = null
    message.error(errorMessage(error, t('读取 nginx 日志失败')))
  } finally {
    logLoading.value = false
  }
}

function onLogKindChange(kind: 'error' | 'access' | 'stream') {
  if (logKind.value === kind && logView.value) return
  logKind.value = kind
  void loadLogs()
}

watch(logReloadTick, () => {
  if (logReloadTick.value > 0) void loadLogs()
})

onMounted(() => {
  void loadLogs()
})
</script>

<template>
  <n-card class="nginx-card">
    <template #header>
      <n-el class="card-head">
        <n-el tag="span" class="card-title">{{ $t('运行日志') }}</n-el>
        <n-el class="head-actions">
          <n-button
            v-for="option in logKindOptions"
            :key="option.value"
            size="small"
            :type="logKind === option.value ? 'primary' : 'default'"
            :secondary="logKind !== option.value"
            @click="onLogKindChange(option.value as 'error' | 'access' | 'stream')"
          >
            {{ option.label }}
          </n-button>
          <n-select
            v-model:value="logLines"
            :options="logLineOptions"
            size="small"
            class="log-lines"
            @update:value="loadLogs"
          />
          <n-button size="small" quaternary :loading="logLoading" @click="loadLogs">
            {{ $t('刷新') }}
          </n-button>
        </n-el>
      </n-el>
    </template>

    <n-el v-if="logView" class="cfg-meta">
      <n-el tag="span" class="meta-path" :title="logView.path">{{ logView.path }}</n-el>
      <n-tag size="small" :bordered="false" :type="logView.exists ? 'success' : 'default'">
        {{ logView.exists ? formatBytes(logView.bytes) : '日志文件尚未生成' }}
      </n-tag>
      <n-el tag="span" v-if="logView.modified_at" class="meta-item">
        {{ $t('修改于') }} {{ formatTime(logView.modified_at) }}
      </n-el>
    </n-el>
    <n-el tag="pre" class="code-block log-block">{{
      logView?.exists
        ? logView.content || '（日志为空）'
        : '（尚未生成日志文件；启用并运行 nginx 后产生）'
    }}</n-el>
  </n-card>
</template>

<style scoped>
.nginx-card :deep(.n-card-content) {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
}

.nginx-card :deep(.n-card-content) > * {
  margin: 0;
}

.card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  width: 100%;
}

.card-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 15px;
  font-weight: 600;
  line-height: 1.4;
}

.head-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.log-lines {
  width: 96px;
}

.cfg-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  margin: 0;
  font-size: 12px;
  color: var(--n-text-color-3, var(--fc-text-tertiary));
}

.meta-path {
  min-width: 0;
  font-family: var(--n-font-family-mono, ui-monospace, SFMono-Regular, Menlo, Consolas, monospace);
  font-size: 12px;
  word-break: break-all;
}

.meta-item {
  font-size: 12px;
}

.code-block {
  margin: 0;
  max-height: 420px;
  overflow: auto;
  padding: 12px 14px;
  border: 1px solid var(--n-border-color, var(--fc-border-soft));
  border-radius: 9px;
  background: var(--n-code-color, var(--fc-surface-muted));
  color: var(--n-text-color-1, var(--fc-text));
  font-family: var(--n-font-family-mono, ui-monospace, SFMono-Regular, Menlo, Consolas, monospace);
  font-size: 12px;
  line-height: 1.6;
  white-space: pre;
  tab-size: 2;
}

.log-block {
  min-height: 120px;
  max-height: 320px;
  white-space: pre-wrap;
  word-break: break-word;
}
</style>
