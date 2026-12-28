<script setup lang="ts">
import { computed } from 'vue'
import type { SettingsView } from '../../api/types'
import { useI18n } from 'vue-i18n'

const { t } = useI18n()

const props = defineProps<{
  settings: SettingsView | null
  overviewVersion: string | null
  loading: boolean
}>()

interface EnvRow {
  label: string
  value: string
  mono: boolean
  hint: string
}

const envRows = computed<EnvRow[]>(() => {
  const data = props.settings?.env
  if (!data) return []
  return [
    { label: t('管理员账号'), value: data.admin_user, mono: true, hint: 'ADMIN_USER' },
    { label: t('监听地址'), value: data.listen_addr, mono: true, hint: 'LISTEN_ADDR' },
    {
      label: t('访问路径'),
      value: data.base_path || t('/（根路径）'),
      mono: true,
      hint: 'BASE_PATH',
    },
    { label: t('数据目录'), value: data.data_dir, mono: true, hint: 'DATA_DIR' },
    {
      label: t('面板版本'),
      value: props.overviewVersion ?? '—',
      mono: true,
      hint: '',
    },
  ]
})
</script>

<template>
  <n-card :loading="loading && !settings">
    <template #header>
      <n-text class="card-title">{{ $t('启动配置（.env）') }}</n-text>
    </template>

    <n-el class="env-grid">
      <n-el v-for="row in envRows" :key="row.label" class="env-row">
        <n-el class="env-label">
          {{ row.label }}
          <n-text v-if="row.hint" code class="env-key">{{ row.hint }}</n-text>
        </n-el>
        <n-el class="env-value" :class="{ mono: row.mono }">
          {{ row.value }}
        </n-el>
      </n-el>
    </n-el>
  </n-card>
</template>

<style scoped>
.env-key {
  font-size: 12px;
}

.env-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 190px), 1fr));
  gap: 12px;
}

.env-row {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
  padding: 10px 12px;
  border: 1px solid var(--n-border-color, var(--fc-border-soft));
  border-radius: 9px;
  background: var(--n-body-color, var(--fc-surface-soft));
}

.env-label {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  font-size: 12px;
  color: var(--n-text-color-3, var(--fc-text-tertiary));
}

.env-value {
  font-size: 13px;
  color: var(--n-text-color-1, var(--fc-text));
  word-break: break-all;
}

.env-value.mono {
  font-family: var(--n-font-family-mono, ui-monospace, SFMono-Regular, Menlo, Consolas, monospace);
  font-size: 12.5px;
}
</style>
