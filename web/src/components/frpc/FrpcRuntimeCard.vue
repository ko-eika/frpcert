<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useMessage } from 'naive-ui'
import { errorMessage, http } from '../../api/http'
import type { FrpcStatus } from '../../api/types'
import { useFrpcConfig } from '../../stores/frpc'
import { formatTime } from '../../utils/format'
import FrpcVersionSelect from '../FrpcVersionSelect.vue'
import InfoTip from '../InfoTip.vue'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const message = useMessage()
const { loadConfig } = useFrpcConfig()

const frpc = ref<FrpcStatus | null>(null)
const frpcBusy = ref(false)
const frpcLoading = ref(true)

async function loadStatus(showSpinner = true) {
  if (showSpinner) frpcLoading.value = true
  try {
    const { data } = await http.get<FrpcStatus>('/frpc/status')
    frpc.value = data
  } catch {
    // 状态仅用于展示，失败时保留上一次结果
  } finally {
    if (showSpinner) frpcLoading.value = false
  }
}

async function refreshProcess() {
  await Promise.all([loadStatus(), loadConfig()])
}

async function frpcAction(kind: 'apply' | 'restart') {
  if (frpcBusy.value) return
  frpcBusy.value = true
  try {
    const { data } = await http.post<FrpcStatus>(
      kind === 'apply' ? '/frpc/apply' : '/frpc/restart',
      null,
      { timeout: 600000 },
    )
    frpc.value = data
    message.success(data.last_apply?.message ?? (kind === 'apply' ? t('已应用配置') : t('已重启 frpc')))
    if (kind === 'apply') {
      await Promise.all([loadConfig(), loadStatus(false)])
    }
  } catch (error) {
    message.error(errorMessage(error, t('操作失败')))
    await Promise.all([loadStatus(false), loadConfig()])
  } finally {
    frpcBusy.value = false
  }
}

function onVersionChanged() {
  void loadStatus(false)
  void loadConfig()
}

const statusTitle = computed(() => {
  if (!frpc.value) return '加载中'
  if (frpc.value.running) return '运行中'
  if (!frpc.value.installed) return 'frpc 未安装'
  return '未运行'
})

const dotClass = computed(() => {
  if (!frpc.value) return 'muted'
  if (frpc.value.running) return 'ok'
  if (!frpc.value.installed) return 'warn'
  return 'off'
})

const heroSub = computed(() => {
  const status = frpc.value
  if (!status) return ''
  if (status.running) {
    const applied = status.last_apply ? ` · 最近应用 ${formatTime(status.last_apply.at)}` : ''
    return `frpc ${status.version ?? '版本未知'} · PID ${status.pid ?? '—'}${applied}`
  }
  if (!status.installed) {
    return status.selected_version
      ? `frpc ${status.selected_version} 尚未安装`
      : '尚未选择 frpc 版本'
  }
  return status.message
})

const missingHint = computed(() => {
  const status = frpc.value
  if (!status || status.installed) return ''
  if (!status.selected_version) {
    return '尚未选择 frpc 版本：点击右上角「使用版本」下拉，挑选合适的版本并点「安装并使用」即可下载、校验并安装。'
  }
  return `frpc ${status.selected_version} 尚未安装（${status.bin}）。点击「应用并重启」或「重启 frpc」时会自动下载、校验并安装；也可在右上角版本下拉里点「安装并应用」。`
})

const exitText = computed(() => {
  const exit = frpc.value?.last_exit
  if (!exit) return '—'
  return `${formatTime(exit.at)} · 退出码 ${exit.code ?? '未知'}`
})

onMounted(() => {
  void loadStatus()
})

defineExpose({ loadStatus })
</script>

<template>
  <n-card :loading="frpcLoading && !frpc">
    <template #header>
      <n-el tag="span" class="card-title">
        {{ $t('frpc 进程') }}
        <InfoTip
          :text="$t('FrpCert 会守护 frpc：意外退出时按退避策略自动重启。\n「应用并重启」= 用当前设置重新生成 frpc.toml → frpc verify → 备份 frpc.toml.bak → 原子替换 → 仅代理变化时用 frpc reload 热重载（不重启进程），否则重启 frpc；失败自动回滚。')"
        />
      </n-el>
    </template>
    <template #header-extra>
      <n-el class="card-actions">
        <n-button quaternary size="small" :loading="frpcLoading" @click="refreshProcess">
          {{ $t('刷新') }}
        </n-button>
        <n-button
          size="small"
          :loading="frpcBusy"
          :disabled="frpcBusy"
          @click="frpcAction('restart')"
        >
          {{ $t('重启 frpc') }}
        </n-button>
        <n-button
          size="small"
          type="primary"
          :loading="frpcBusy"
          :disabled="frpcBusy"
          @click="frpcAction('apply')"
        >
          {{ $t('应用并重启') }}
        </n-button>
      </n-el>
    </template>

    <template v-if="frpc">
      <n-el class="hero">
        <n-el class="hero-status">
          <n-el tag="span" class="status-dot" :class="dotClass"></n-el>
          <n-el class="hero-status-text">
            <n-el class="hero-title">
              {{ statusTitle }}
              <n-tag v-if="frpc.version" size="small" :bordered="false" type="success">
                frpc {{ frpc.version }}
              </n-tag>
              <n-tag v-else size="small" :bordered="false" type="warning">{{ $t('未探测到版本') }}</n-tag>
            </n-el>
            <n-el class="hero-sub" :title="heroSub">{{ heroSub }}</n-el>
            <n-el class="hero-bin">
              <n-el tag="span" class="hero-bin-label">{{ $t('可执行文件') }}</n-el>
              <n-text code class="hero-bin-path" :title="frpc.bin">{{ frpc.bin }}</n-text>
            </n-el>
          </n-el>
        </n-el>
        <n-el class="hero-version">
          <n-el class="hero-version-label">{{ $t('使用版本') }}</n-el>
          <FrpcVersionSelect @changed="onVersionChanged" />
        </n-el>
      </n-el>

      <n-alert
        v-if="!frpc.installed"
        type="warning"
        :bordered="false"
        class="hero-alert"
        :title="missingHint"
      />

      <n-el class="kv-grid">
        <n-el class="kv">
          <n-el class="kv-label">PID</n-el>
          <n-el class="kv-value">{{ frpc.pid ?? '—' }}</n-el>
        </n-el>
        <n-el class="kv">
          <n-el class="kv-label">{{ $t('意外退出重启') }}</n-el>
          <n-el class="kv-value">{{ frpc.restarts }} {{ $t('次') }}</n-el>
        </n-el>
        <n-el class="kv">
          <n-el class="kv-label">{{ $t('上次退出') }}</n-el>
          <n-el class="kv-value">{{ exitText }}</n-el>
        </n-el>
        <n-el class="kv">
          <n-el class="kv-label">{{ $t('最近应用') }}</n-el>
          <n-el class="kv-value">
            {{ frpc.last_apply ? formatTime(frpc.last_apply.at) : '尚未应用' }}
          </n-el>
        </n-el>
      </n-el>

      <n-el
        class="apply-strip"
        :class="frpc.last_apply ? (frpc.last_apply.ok ? 'ok' : 'error') : 'idle'"
      >
        <template v-if="frpc.last_apply">
          <n-tag size="small" :type="frpc.last_apply.ok ? 'success' : 'error'" :bordered="false">
            {{ frpc.last_apply.ok ? '应用成功' : '应用失败' }}
          </n-tag>
          <n-el tag="span" class="apply-text">{{ frpc.last_apply.message }}</n-el>
        </template>
        <template v-else>
          <n-tag size="small" :bordered="false">{{ $t('尚未应用') }}</n-tag>
          <n-el tag="span" class="apply-text"
            >{{ $t('保存配置或点「应用并重启」后生效（先 verify 再原子替换）。') }}</n-el
          >
        </template>
      </n-el>
    </template>
  </n-card>
</template>

<style scoped>
.card-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  justify-content: flex-end;
}

.hero {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 20px;
  flex-wrap: wrap;
  padding: 14px 16px;
  border: 1px solid var(--fc-border-soft);
  border-radius: 10px;
  background: var(--fc-surface-soft);
}

.hero-status {
  display: flex;
  align-items: flex-start;
  gap: 12px;
  min-width: 0;
  flex: 1;
}

.status-dot {
  width: 10px;
  height: 10px;
  margin-top: 7px;
  flex-shrink: 0;
  border-radius: 50%;
  background: var(--fc-text-disabled);
}

.status-dot.ok {
  background: var(--fc-primary);
  box-shadow: 0 0 0 4px color-mix(in srgb, var(--fc-primary) 16%, transparent);
}

.status-dot.warn {
  background: var(--fc-warning);
  box-shadow: 0 0 0 4px color-mix(in srgb, var(--fc-warning) 16%, transparent);
}

.status-dot.off {
  background: var(--fc-error);
  box-shadow: 0 0 0 4px color-mix(in srgb, var(--fc-error) 14%, transparent);
}

.hero-status-text {
  min-width: 0;
}

.hero-title {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  font-size: 18px;
  font-weight: 600;
  line-height: 1.3;
  color: var(--fc-text);
}

.hero-sub {
  margin-top: 4px;
  font-size: 12.5px;
  color: var(--fc-text-secondary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 560px;
}

.hero-version {
  display: flex;
  flex-direction: column;
  gap: 5px;
  min-width: 0;
}

.hero-version-label {
  font-size: 12px;
  color: var(--fc-text-tertiary);
}

.hero-alert {
  margin-top: 12px;
  text-align: left;
}

.kv-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 12px;
  margin-top: 14px;
}

.kv {
  padding: 10px 12px;
  border: 1px solid var(--fc-border-soft);
  border-radius: 8px;
  background: var(--fc-surface);
  min-width: 0;
}

.kv-label {
  font-size: 12px;
  color: var(--fc-text-tertiary);
}

.kv-value {
  margin-top: 4px;
  font-size: 13.5px;
  font-weight: 500;
  color: var(--fc-text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.apply-strip {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  margin-top: 12px;
  padding: 10px 12px;
  border-radius: 8px;
  font-size: 13px;
  line-height: 1.55;
  border: 1px solid transparent;
}

.apply-strip.ok {
  background: var(--fc-primary-soft);
  border-color: color-mix(in srgb, var(--fc-primary) 22%, transparent);
}

.apply-strip.error {
  background: var(--fc-error-soft);
  border-color: color-mix(in srgb, var(--fc-error) 24%, transparent);
}

.apply-strip.idle {
  background: var(--fc-surface-muted);
  border-color: var(--fc-border-soft);
}

.apply-text {
  min-width: 0;
  word-break: break-word;
  color: var(--fc-text);
}

.hero-bin {
  display: flex;
  align-items: baseline;
  gap: 8px;
  margin-top: 6px;
  font-size: 12px;
  min-width: 0;
}

.hero-bin-label {
  color: var(--fc-text-tertiary);
  flex-shrink: 0;
}

.hero-bin-path {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12px;
  color: var(--fc-text-secondary);
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

@media (max-width: 900px) {
  .kv-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

@media (max-width: 720px) {
  .hero-version {
    width: 100%;
  }
}

@media (max-width: 520px) {
  .kv-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
