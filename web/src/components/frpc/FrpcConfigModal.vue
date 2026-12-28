<script setup lang="ts">
import { computed, ref } from 'vue'
import { useMessage } from 'naive-ui'
import { errorMessage, http } from '../../api/http'
import type { FrpcConfigUpdateResponse } from '../../api/types'
import { loadConfig, proxies, useFrpcConfig } from '../../stores/frpc'
import { formatTime } from '../../utils/format'
import InfoTip from '../InfoTip.vue'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const emit = defineEmits<{ synced: []; applied: [] }>()
const message = useMessage()
const { configView, configLoading } = useFrpcConfig()

const configModalOpen = ref(false)
const configDraft = ref('')
const configSaving = ref(false)
const configActionError = ref('')
const configNotice = ref('')

const configSourceLabel = computed(() =>
  configView.value?.source === 'file' ? '当前磁盘文件' : '预览（尚未生成）',
)

const configContent = computed(() => configView.value?.content ?? '')

const proxyCount = computed(() => (configContent.value.match(/^\[\[proxies\]\]/gm) ?? []).length)

async function openConfigModal() {
  configActionError.value = ''
  configNotice.value = ''
  await loadConfig(false)
  configDraft.value = configContent.value
  configModalOpen.value = true
}

async function reloadConfigDraft() {
  configActionError.value = ''
  configNotice.value = ''
  await loadConfig(false)
  if (configView.value) configDraft.value = configContent.value
}

async function copyConfigDraft() {
  const content = configDraft.value
  if (!content) return
  try {
    await navigator.clipboard.writeText(content)
    message.success(t('配置已复制到剪贴板'))
  } catch {
    message.error(t('复制失败，请手动选中文本复制'))
  }
}

function describeSync(data: FrpcConfigUpdateResponse): string {
  const parsed = data.parsed
  const parts: string[] = []
  if (parsed.changed.length) {
    parts.push(`更新设置：${parsed.changed.join(', ')}`)
  } else if (parsed.token_updated) {
    parts.push('已更新 auth.token')
  }
  const cp = parsed.custom_proxies
  if (cp.added || cp.updated || cp.removed) {
    parts.push(`同步自定义代理 +${cp.added} ~${cp.updated} -${cp.removed}`)
  }
  return parts.length ? parts.join('；') : '配置与当前设置一致，没有设置变更'
}

async function submitConfig(apply: boolean) {
  if (configSaving.value) return
  if (!configDraft.value.trim()) {
    message.warning(t('frpc.toml 内容不能为空'))
    return
  }
  configSaving.value = true
  configActionError.value = ''
  configNotice.value = ''
  try {
    const { data } = await http.put<FrpcConfigUpdateResponse>('/frpc/config', {
      content: configDraft.value,
      apply,
    })
    proxies.value = data.proxies
    emit('synced')
    const summary = describeSync(data)
    const warnings = data.parsed.warnings
    if (apply) {
      configModalOpen.value = false
      message.success(t('已解析 frpc.toml 并应用：{0}', [summary]))
      emit('applied')
      await loadConfig(false)
      if (warnings.length) message.warning(warnings.join('；'), { duration: 8000 })
    } else {
      await loadConfig(false)
      configNotice.value = warnings.length
        ? `${summary}。提示：${warnings.join('；')}`
        : `${summary}。修改已解析回界面设置，尚未应用，点「应用并重启」生效。`
      message.success(t('已解析到界面（尚未应用）'))
    }
  } catch (error) {
    configActionError.value = errorMessage(error, t('解析 frpc.toml 失败'))
  } finally {
    configSaving.value = false
  }
}

defineExpose({ openConfigModal })
</script>

<template>
  <n-modal
    v-model:show="configModalOpen"
    preset="card"
    class="config-modal"
    :style="{ width: '920px', maxWidth: '94vw' }"
    :bordered="false"
  >
    <template #header>
      <n-el tag="span" class="card-title">
        frpc.toml
        <InfoTip
          :text="$t('直接编辑自动生成的 frpc.toml：auth.token 与 webServer.password 已脱敏为 &lt;redacted&gt;，保持 &lt;redacted&gt; 或留空表示不修改已有密钥。webServer 由系统自动生成（仅 127.0.0.1，供热重载用），手动修改不会保留。\n「解析到界面」只把配置解析回设置与自定义代理（不立即应用）；「解析并应用」会解析后校验并按需热重载 / 重启 frpc。\n配置里非受管的 [[proxies]] 会同步为自定义代理；受管代理（域名管理生成，名称 web-&lt;数字&gt; 或域名里的自定义名称）由域名管理维护，只提示差异不回写。')"
        />
      </n-el>
    </template>

    <n-alert
      v-if="configActionError"
      type="error"
      :bordered="false"
      class="cfg-modal-note"
      :title="configActionError"
    />
    <n-alert
      v-if="configNotice"
      type="success"
      :bordered="false"
      class="cfg-modal-note"
      :title="configNotice"
    />

    <n-el v-if="configView" class="cfg-modal-toolbar">
      <n-el class="cfg-modal-meta">
        <n-tag
          size="small"
          :type="configView.source === 'file' ? 'success' : 'warning'"
          :bordered="false"
        >
          {{ configSourceLabel }}
        </n-tag>
        <n-el tag="span" class="cfg-path" :title="configView.path">{{ configView.path }}</n-el>
        <n-el tag="span" class="meta-item">{{ proxyCount }} {{ $t('个代理') }}</n-el>
        <n-el tag="span" class="meta-item">
          {{ configView.backup_exists ? '已有备份 frpc.toml.bak' : '尚无备份' }}
        </n-el>
        <n-el tag="span" v-if="configView.modified_at" class="meta-item">
          {{ $t('修改于') }} {{ formatTime(configView.modified_at) }}
        </n-el>
      </n-el>
      <n-el class="cfg-modal-actions">
        <n-button quaternary size="small" :loading="configLoading" @click="reloadConfigDraft">
          {{ $t('重新加载') }}
        </n-button>
        <n-button quaternary size="small" :disabled="!configDraft" @click="copyConfigDraft">
          {{ $t('复制') }}
        </n-button>
      </n-el>
    </n-el>

    <n-input
      v-model:value="configDraft"
      type="textarea"
      class="config-editor"
      :autosize="{ minRows: 16, maxRows: 28 }"
      :disabled="configSaving"
      spellcheck="false"
      :placeholder="$t('frpc.toml 内容')"
    />

    <template #footer>
      <n-el class="modal-footer">
        <n-el tag="span" class="cfg-modal-hint">
          {{ $t('受管代理由「域名管理」维护；这里改非受管 [[proxies]] 会同步为自定义代理。') }}
        </n-el>
        <n-el class="modal-foot-actions">
          <n-button :disabled="configSaving" @click="configModalOpen = false">{{ $t('取消') }}</n-button>
          <n-button :loading="configSaving" :disabled="configSaving" @click="submitConfig(false)">
            {{ $t('解析到界面') }}
          </n-button>
          <n-button
            type="primary"
            :loading="configSaving"
            :disabled="configSaving"
            @click="submitConfig(true)"
          >
            {{ $t('解析并应用') }}
          </n-button>
        </n-el>
      </n-el>
    </template>
  </n-modal>
</template>

<style scoped>
.cfg-modal-toolbar {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  margin-bottom: 10px;
}

.cfg-modal-meta {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
  flex: 1;
  font-size: 12px;
  color: var(--fc-text-tertiary);
}

.cfg-path {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 11.5px;
  color: var(--fc-text-secondary);
  word-break: break-all;
}

.meta-item {
  white-space: nowrap;
}

.cfg-modal-actions {
  display: flex;
  align-items: center;
  gap: 4px;
  flex-shrink: 0;
}

.cfg-modal-note {
  margin-bottom: 10px;
  text-align: left;
}

.config-editor {
  margin-top: 2px;
}

.config-editor :deep(.n-input__textarea-el) {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12.5px;
  line-height: 1.65;
  color: var(--fc-text);
  background: var(--fc-surface-soft);
}

.modal-footer {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 16px;
  flex-wrap: wrap;
}

.cfg-modal-hint {
  flex: 1;
  min-width: 180px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--fc-text-tertiary);
}

.modal-foot-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}
</style>
