<script setup lang="ts">
import type { SettingsView } from '../../api/types'
import type { SettingsFormState } from './types'

defineProps<{
  settings: SettingsView | null
  form: SettingsFormState
  loading: boolean
}>()

/** 检查间隔预设（分钟）。 */
const intervalPresets = [
  { label: '1 小时', minutes: 60 },
  { label: '3 小时', minutes: 180 },
  { label: '6 小时', minutes: 360 },
  { label: '12 小时', minutes: 720 },
  { label: '24 小时', minutes: 1440 },
]

function formatInterval(seconds: number): string {
  if (!seconds) return '—'
  if (seconds % 86400 === 0) return `${seconds / 86400} 天`
  if (seconds % 3600 === 0) return `${seconds / 3600} 小时`
  if (seconds % 60 === 0) return `${seconds / 60} 分钟`
  return `${seconds} 秒`
}
</script>

<template>
  <n-card :loading="loading && !settings">
    <template #header>
      <n-text class="card-title">{{ $t('证书签发（ACME）') }}</n-text>
    </template>

    <n-form label-placement="top">
      <n-el class="form-grid">
        <n-form-item :label="$t('账户邮箱（选填）')">
          <n-input v-model:value="form.acme.email" placeholder="ops@example.com" clearable />
        </n-form-item>

        <n-form-item :label="$t('签发环境')">
          <n-el class="option-row">
            <n-text class="option-title" :class="{ 'is-warn': form.acme.staging }">
              {{
                form.acme.staging
                  ? 'staging 测试环境（当前生效，证书不受浏览器信任）'
                  : '正式环境（当前生效）'
              }}
            </n-text>
            <n-switch v-model:value="form.acme.staging" />
          </n-el>
        </n-form-item>
      </n-el>
    </n-form>
  </n-card>

  <n-card :loading="loading && !settings">
    <template #header>
      <n-text class="card-title">{{ $t('自动续签') }}</n-text>
    </template>

    <n-form label-placement="top">
      <n-el class="form-grid">
        <n-form-item :label="$t('提前续签天数')">
          <n-el class="days-row">
            <n-input-number
              v-model:value="form.renew.days_before"
              :min="1"
              :max="365"
              :show-button="false"
              style="width: 140px"
            />
            <n-text depth="3" class="days-unit">{{ $t('天') }}</n-text>
            <n-el class="days-presets">
              <n-button
                v-for="days in [7, 14, 30, 60]"
                :key="days"
                size="tiny"
                quaternary
                :type="form.renew.days_before === days ? 'primary' : 'default'"
                @click="form.renew.days_before = days"
              >
                {{ days }} {{ $t('天') }}
              </n-button>
            </n-el>
          </n-el>
        </n-form-item>

        <n-form-item :label="$t('检查间隔')">
          <n-el class="days-row">
            <n-input-number
              v-model:value="form.renew.check_interval_minutes"
              :min="1"
              :max="10080"
              :show-button="false"
              style="width: 140px"
            />
            <n-text depth="3" class="days-unit">{{ $t('分钟') }}</n-text>
            <n-el class="days-presets">
              <n-button
                v-for="item in intervalPresets"
                :key="item.minutes"
                size="tiny"
                quaternary
                :type="
                  form.renew.check_interval_minutes === item.minutes ? 'primary' : 'default'
                "
                @click="form.renew.check_interval_minutes = item.minutes"
              >
                {{ item.label }}
              </n-button>
            </n-el>
          </n-el>
        </n-form-item>
      </n-el>

      <n-text depth="3" class="hint-line">
        {{ $t('当前每') }}
        <n-text strong>{{ formatInterval((form.renew.check_interval_minutes ?? 0) * 60) }}</n-text>
        {{ $t('检查一次。') }}
      </n-text>
    </n-form>
  </n-card>
</template>

<style scoped>
.form-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 320px), 1fr));
  gap: 4px 20px;
  align-items: start;
}

.option-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 20px;
  width: 100%;
  min-height: 34px;
  padding: 6px 12px;
  border: 1px solid var(--n-border-color, var(--fc-border-soft));
  border-radius: 8px;
  background: var(--n-body-color, var(--fc-surface-soft));
}

.option-title {
  min-width: 0;
  flex: 1;
  font-size: 13px;
  line-height: 1.5;
}

.option-title.is-warn {
  color: var(--fc-warning-deep);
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
