<script setup lang="ts">
import type { SettingsView } from '../../api/types'
import type { SettingsFormState } from './types'

defineProps<{
  settings: SettingsView | null
  form: SettingsFormState
  loading: boolean
  saving: boolean
  testingWebhook: boolean
}>()

const emit = defineEmits<{ testWebhook: [] }>()

/** 事件日志保留天数预设。 */
const retentionPresets = [30, 90, 180, 365]
</script>

<template>
  <n-card :loading="loading && !settings">
    <template #header>
      <n-text class="card-title">{{ $t('通知与日志') }}</n-text>
    </template>

    <n-form label-placement="top">
      <n-el class="notify-grid">
        <n-form-item :label="$t('Webhook 通知地址')">
          <n-el class="webhook-field">
            <n-input
              v-model:value="form.notify.webhook_url"
              type="password"
              show-password-on="click"
              :disabled="form.notify.clear"
              :placeholder="
                settings?.notify.webhook_set ? '已配置（留空保持不变）' : '未配置'
              "
              clearable
            />
            <n-el class="webhook-status">
              <n-tag
                size="small"
                :bordered="false"
                :type="settings?.notify.webhook_set ? 'success' : 'default'"
              >
                {{ settings?.notify.webhook_set ? '已配置' : '未配置' }}
              </n-tag>
              <n-button
                size="small"
                :loading="testingWebhook"
                :disabled="!settings?.notify.webhook_set || saving"
                @click="emit('testWebhook')"
              >
                {{ $t('发送测试通知') }}
              </n-button>
            </n-el>
            <n-checkbox v-model:checked="form.notify.clear">
              {{ $t('清除已保存的 Webhook 地址') }}
            </n-checkbox>
            <n-text depth="3" class="webhook-hint">
              {{ $t('支持企业微信、钉钉、飞书群机器人（按地址自动识别消息格式）与通用 JSON Webhook；触发：所有错误事件、证书签发成功、证书到期提醒（到期前 7 天内每天一条）。地址只写不读，保存后不会回显。') }}
            </n-text>
          </n-el>
        </n-form-item>

        <n-form-item :label="$t('事件日志保留天数')">
          <n-el class="days-row">
            <n-input-number
              v-model:value="form.notify.retention_days"
              :min="1"
              :max="3650"
              :show-button="false"
              style="width: 140px"
            />
            <n-text depth="3" class="days-unit">{{ $t('天') }}</n-text>
            <n-el class="days-presets">
              <n-button
                v-for="days in retentionPresets"
                :key="days"
                size="tiny"
                quaternary
                :type="form.notify.retention_days === days ? 'primary' : 'default'"
                @click="form.notify.retention_days = days"
              >
                {{ days }} {{ $t('天') }}
              </n-button>
            </n-el>
          </n-el>
        </n-form-item>
      </n-el>

      <n-text depth="3" class="hint-line">
        {{ $t('超过保留天数的事件日志由后台自动清理（启动时及之后每 6 小时检查一次）。') }}
      </n-text>
    </n-form>
  </n-card>
</template>

<style scoped>
.notify-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 360px), 1fr));
  gap: 4px 20px;
  align-items: start;
}

.webhook-field {
  display: flex;
  flex-direction: column;
  gap: 8px;
  width: 100%;
}

.webhook-status {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.webhook-hint {
  display: block;
  font-size: 12.5px;
  line-height: 1.6;
}

.days-row {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  width: 100%;
}

.days-unit {
  font-size: 13px;
}

.days-presets {
  display: flex;
  align-items: center;
  gap: 2px;
  margin-left: auto;
}

.hint-line {
  display: block;
  margin-top: 2px;
  font-size: 12.5px;
  line-height: 1.6;
}
</style>
