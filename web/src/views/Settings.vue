<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import { useMessage } from 'naive-ui'
import { errorMessage, http } from '../api/http'
import type { SettingsView } from '../api/types'
import AcmeRenewCards from '../components/settings/AcmeRenewCards.vue'
import CloudCredentialsCard from '../components/settings/CloudCredentialsCard.vue'
import EnvInfoCard from '../components/settings/EnvInfoCard.vue'
import NotifyCard from '../components/settings/NotifyCard.vue'
import type {
  CloudStatusView,
  SettingsFormState,
  SettingsSavedState,
} from '../components/settings/types'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

interface OverviewLite {
  version: string
}

const router = useRouter()
const message = useMessage()
const loading = ref(true)
const saving = ref(false)
const testingWebhook = ref(false)
const loadError = ref('')
const overview = ref<OverviewLite | null>(null)
/** 最近一次从服务端读到的完整设置（引导步骤与只读信息卡用）。 */
const settings = ref<SettingsView | null>(null)

const form = reactive<SettingsFormState>({
  acme: { email: '', staging: false },
  renew: { days_before: 30, check_interval_minutes: 720 },
  notify: {
    webhook_url: '',
    clear: false,
    retention_days: 90,
  },
  cloud: {
    aliyun: { key: '', secret: '', clear: false },
    tencent: { secret_id: '', secret_key: '', clear: false },
  },
})

/** 最近一次从服务端读到的值，用来判断是否有未保存的修改。 */
const saved = reactive<SettingsSavedState>({
  email: '',
  staging: false,
  days_before: 30,
  check_interval_minutes: 720,
  retention_days: 90,
})

function resetNotifyInputs() {
  form.notify.webhook_url = ''
  form.notify.clear = false
}

function notifyFormDirty(): boolean {
  return Boolean(form.notify.webhook_url || form.notify.clear)
}

function resetCloudInputs() {
  form.cloud.aliyun.key = ''
  form.cloud.aliyun.secret = ''
  form.cloud.aliyun.clear = false
  form.cloud.tencent.secret_id = ''
  form.cloud.tencent.secret_key = ''
  form.cloud.tencent.clear = false
}

function cloudFormDirty(): boolean {
  return Boolean(
    form.cloud.aliyun.key ||
      form.cloud.aliyun.secret ||
      form.cloud.aliyun.clear ||
      form.cloud.tencent.secret_id ||
      form.cloud.tencent.secret_key ||
      form.cloud.tencent.clear,
  )
}

function applySettings(data: SettingsView) {
  settings.value = data
  form.acme.email = data.acme.email
  form.acme.staging = data.acme.staging
  form.renew.days_before = data.renew.days_before
  form.renew.check_interval_minutes = Math.max(
    1,
    Math.round(data.renew.check_interval_secs / 60),
  )
  saved.email = data.acme.email
  saved.staging = data.acme.staging
  saved.days_before = data.renew.days_before
  saved.check_interval_minutes = form.renew.check_interval_minutes
  form.notify.retention_days = data.notify.retention_days
  saved.retention_days = data.notify.retention_days
  resetNotifyInputs()
  resetCloudInputs()
}

async function load() {
  loading.value = true
  try {
    const [settingsRes, overviewRes] = await Promise.all([
      http.get<SettingsView>('/settings'),
      // 概览只用于展示面板版本，失败不影响设置本身
      http.get<OverviewLite>('/overview').catch(() => null),
    ])
    applySettings(settingsRes.data)
    overview.value = overviewRes?.data ?? null
    loadError.value = ''
  } catch (error) {
    loadError.value = errorMessage(error, t('加载设置失败'))
  } finally {
    loading.value = false
  }
}

const dirty = computed(
  () =>
    form.acme.email !== saved.email ||
    form.acme.staging !== saved.staging ||
    form.renew.days_before !== saved.days_before ||
    form.renew.check_interval_minutes !== saved.check_interval_minutes ||
    form.notify.retention_days !== saved.retention_days ||
    notifyFormDirty() ||
    cloudFormDirty(),
)

/** 云凭证状态摘要（仅用于展示是否已配置与来源，不含任何密钥值）。 */
const cloudStatus = computed<CloudStatusView | null>(() => {
  const data = settings.value?.env
  if (!data) return null
  const sourceText = (source: string, ready: boolean) =>
    source === 'settings' && !ready ? '已在系统设置中清除' : ''
  const aliReady = data.ali_key_set && data.ali_secret_set
  const tencentReady = data.tencent_ready
  return {
    aliyun: {
      ready: aliReady,
      partial: data.ali_key_set !== data.ali_secret_set,
      sourceText: sourceText(data.ali_source, aliReady),
    },
    tencent: {
      ready: tencentReady,
      partial: data.tencent_secret_id_set !== data.tencent_secret_key_set,
      sourceText: sourceText(data.tencent_source, tencentReady),
    },
  }
})

async function save() {
  if (saving.value) return
  if (form.renew.days_before === null) {
    message.warning(t('请填写提前续签天数'))
    return
  }
  if (form.renew.check_interval_minutes === null || form.renew.check_interval_minutes < 1) {
    message.warning(t('请填写证书检查间隔（至少 1 分钟）'))
    return
  }
  const retention = form.notify.retention_days
  if (retention === null || retention < 1 || retention > 3650) {
    message.warning(t('请填写事件日志保留天数（1–3650 天）'))
    return
  }
  saving.value = true
  try {
    const { data } = await http.put<SettingsView>('/settings', {
      acme: { email: form.acme.email, staging: form.acme.staging },
      renew: {
        days_before: form.renew.days_before,
        check_interval_secs: Math.round(form.renew.check_interval_minutes * 60),
      },
      notify: {
        ...(form.notify.clear ? { clear: true } : { webhook_url: form.notify.webhook_url }),
        events_retention_days: retention,
      },
      cloud: {
        aliyun: form.cloud.aliyun.clear
          ? { clear: true }
          : { key: form.cloud.aliyun.key, secret: form.cloud.aliyun.secret },
        tencent: form.cloud.tencent.clear
          ? { clear: true }
          : {
              secret_id: form.cloud.tencent.secret_id,
              secret_key: form.cloud.tencent.secret_key,
            },
      },
    })
    applySettings(data)
    message.success(t('设置已保存'))
  } catch (error) {
    message.error(errorMessage(error, t('保存设置失败')))
  } finally {
    saving.value = false
  }
}

function resetChanges() {
  form.acme.email = saved.email
  form.acme.staging = saved.staging
  form.renew.days_before = saved.days_before
  form.renew.check_interval_minutes = saved.check_interval_minutes
  form.notify.retention_days = saved.retention_days
  resetNotifyInputs()
  resetCloudInputs()
}

async function testWebhook() {
  if (testingWebhook.value) return
  testingWebhook.value = true
  try {
    const { data } = await http.post<{ ok: boolean; platform?: string }>('/notify/test', {})
    message.success(
      t('测试通知已发送{0}，请检查接收端', [data.platform ? `（${data.platform}）` : '']),
    )
  } catch (error) {
    message.error(errorMessage(error, t('发送测试通知失败')))
  } finally {
    testingWebhook.value = false
  }
}

onMounted(() => {
  void load()
})
</script>

<template>
  <n-el class="page">
    <n-alert v-if="loadError" type="error" :title="loadError" />

    <n-flex class="page-head" justify="space-between" align="center" :wrap="true">
      <n-text depth="3" class="page-desc">{{ $t('配置保存在系统设置中，保存后立即生效。') }}</n-text>
      <n-button text type="primary" size="small" @click="router.push('/help')">
        {{ $t('配置指引与说明见帮助页 →') }}
      </n-button>
    </n-flex>

    <n-el class="settings-stack">
      <EnvInfoCard :settings="settings" :overview-version="overview?.version ?? null" :loading="loading" />
      <CloudCredentialsCard
        :settings="settings"
        :form="form"
        :cloud-status="cloudStatus"
        :loading="loading"
      />
      <AcmeRenewCards :settings="settings" :form="form" :loading="loading" />
      <NotifyCard
        :settings="settings"
        :form="form"
        :loading="loading"
        :saving="saving"
        :testing-webhook="testingWebhook"
        @test-webhook="testWebhook"
      />
    </n-el>

    <!-- 操作条 -->
    <n-el class="settings-actions" :class="{ dirty }">
      <n-text depth="3" class="actions-hint">
        {{ dirty ? '有未保存的修改' : '所有修改已保存' }}
      </n-text>
      <n-button quaternary :disabled="!dirty || saving" @click="resetChanges">{{ $t('放弃修改') }}</n-button>
      <n-button :loading="loading" @click="load">{{ $t('重新加载') }}</n-button>
      <n-button type="primary" :loading="saving" :disabled="loading || !dirty" @click="save">
        {{ $t('保存设置') }}
      </n-button>
    </n-el>
  </n-el>
</template>

<style scoped>
.page-head {
  align-items: center;
}

.page-desc {
  font-size: 12.5px;
}

/* ── 卡片纵排 ─────────────────────────────────────────────── */

.settings-stack {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
}

/* ── 操作条 ───────────────────────────────────────────────── */

.settings-actions {
  position: sticky;
  bottom: 0;
  z-index: 2;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
  padding: 12px 16px;
  border: 1px solid var(--n-border-color, var(--fc-border-soft));
  border-radius: 10px;
  background: var(--n-card-color, var(--fc-backdrop));
  backdrop-filter: blur(6px);
}

.settings-actions.dirty {
  border-color: color-mix(in srgb, var(--fc-primary) 35%, transparent);
  box-shadow: 0 4px 14px var(--fc-overlay);
}

.actions-hint {
  margin-right: auto;
  font-size: 12.5px;
}

.settings-actions.dirty .actions-hint {
  color: var(--n-primary-color, var(--fc-primary));
  font-weight: 500;
}

@media (max-width: 640px) {
  .settings-actions {
    flex-wrap: wrap;
  }

  .actions-hint {
    width: 100%;
    margin-bottom: 4px;
  }
}
</style>
