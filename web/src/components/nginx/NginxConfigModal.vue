<script setup lang="ts">
import { ref } from 'vue'
import { useMessage } from 'naive-ui'
import { errorMessage } from '../../api/http'
import { useNginxStore } from '../../stores/nginx'
import { formatTime } from '../../utils/format'
import InfoTip from '../InfoTip.vue'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const message = useMessage()
const { configView, loadConfig } = useNginxStore()

const configModalOpen = ref(false)
const configLoading = ref(false)

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`
  return `${(bytes / 1024 / 1024).toFixed(2)} MB`
}

async function open() {
  configModalOpen.value = true
  configLoading.value = true
  try {
    await loadConfig()
  } catch (error) {
    message.error(errorMessage(error, t('加载 nginx.conf 失败')))
  } finally {
    configLoading.value = false
  }
}

async function reloadConfigInModal() {
  if (configLoading.value) return
  configLoading.value = true
  try {
    await loadConfig()
  } catch (error) {
    message.error(errorMessage(error, t('刷新 nginx.conf 失败')))
  } finally {
    configLoading.value = false
  }
}

async function copyConfig() {
  const text = configView.value?.content ?? ''
  if (!text) return
  try {
    await navigator.clipboard.writeText(text)
    message.success(t('已复制 nginx.conf 内容'))
  } catch {
    message.warning(t('复制失败，请手动选择文本复制'))
  }
}

defineExpose({ open })
</script>

<template>
  <n-modal
    v-model:show="configModalOpen"
    preset="card"
    :style="{ width: '960px', maxWidth: '94vw' }"
    :bordered="false"
  >
    <template #header>
      <n-el tag="span" class="card-title">
        {{ $t('nginx.conf 预览（只读）') }}
        <InfoTip
          :text="$t('配置完全由页面上的结构化字段生成，不接受直接编辑原始 nginx.conf。这里展示的是按当前数据库内容渲染的配置；「已应用」表示磁盘上的 nginx.conf 与当前内容一致。')"
        />
      </n-el>
    </template>

    <n-el class="modal-body">
      <n-el v-if="configView" class="cfg-meta">
        <n-tag size="small" :bordered="false" :type="configView.applied ? 'success' : 'warning'">
          {{ configView.applied ? '已应用' : '未应用' }}
        </n-tag>
        <n-el tag="span" class="meta-path" :title="configView.path">{{ configView.path }}</n-el>
        <n-tag size="small" :bordered="false" :type="configView.exists ? 'success' : 'default'">
          {{ configView.exists ? '磁盘文件存在' : '尚未生成文件' }}
        </n-tag>
        <n-el tag="span" class="meta-item">{{ formatBytes(configView.bytes) }}</n-el>
        <n-el tag="span" v-if="configView.modified_at" class="meta-item">
          {{ $t('修改于') }} {{ formatTime(configView.modified_at) }}
        </n-el>
        <n-el tag="span" class="meta-item">
          {{
            configView.backup_exists
              ? `已有备份 nginx.conf.bak（${formatTime(configView.backup_modified_at)}）`
              : '尚无备份'
          }}
        </n-el>
      </n-el>

      <n-alert
        v-for="(warning, index) in configView?.warnings ?? []"
        :key="index"
        type="warning"
        :bordered="false"
        class="card-alert"
        :title="warning"
      />

      <n-el tag="pre" class="code-block modal-code">{{ configView?.content || '（暂无配置）' }}</n-el>
    </n-el>

    <template #footer>
      <n-el class="modal-footer">
        <n-text depth="3" class="modal-hint">
          {{ $t('预览内容由站点 / TCP 代理与全局设置实时生成；保存站点或修改端口后点「应用配置」才会写入磁盘。') }}
        </n-text>
        <n-el class="modal-foot-actions">
          <n-button :loading="configLoading" @click="reloadConfigInModal">{{ $t('刷新') }}</n-button>
          <n-button quaternary :disabled="!configView?.content" @click="copyConfig">{{ $t('复制') }}</n-button>
          <n-button type="primary" @click="configModalOpen = false">{{ $t('关闭') }}</n-button>
        </n-el>
      </n-el>
    </template>
  </n-modal>
</template>

<style scoped>
.card-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 15px;
  font-weight: 600;
  line-height: 1.4;
}

.card-alert {
  margin: 0;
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

.modal-code {
  max-height: min(58vh, 560px);
}

.modal-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

.modal-footer {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.modal-hint {
  font-size: 12px;
}

.modal-foot-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-left: auto;
}
</style>
