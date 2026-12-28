<script setup lang="ts">
import { computed, onMounted, reactive, ref } from 'vue'
import { useRouter } from 'vue-router'
import {
  NAlert,
  NButton,
  NCard,
  NCheckbox,
  NEl,
  NFlex,
  NForm,
  NFormItem,
  NInput,
  NInputNumber,
  NSwitch,
  NTag,
  NText,
  useMessage,
} from 'naive-ui'
import { errorMessage, http } from '../api/http'
import type { SettingsView } from '../api/types'

interface OverviewLite {
  version: string
  frpc: {
    installed: boolean
    running: boolean
    version: string | null
    selected_version: string
    message: string
  }
  domains: { total: number; enabled: number; expiring: number; expired: number; error: number }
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

const form = reactive({
  acme: { email: '', staging: false },
  renew: { days_before: 30 as number | null, check_interval_minutes: 720 as number | null },
  notify: {
    webhook_url: '',
    clear: false,
    retention_days: 90 as number | null,
  },
  cloud: {
    aliyun: { key: '', secret: '', clear: false },
    tencent: { secret_id: '', secret_key: '', clear: false },
  },
})

/** 最近一次从服务端读到的值，用来判断是否有未保存的修改。 */
const saved = reactive({
  email: '',
  staging: false,
  days_before: 30 as number | null,
  check_interval_minutes: 720 as number | null,
  retention_days: 90 as number | null,
})

/** 事件日志保留天数预设。 */
const retentionPresets = [30, 90, 180, 365]

/** 检查间隔预设（分钟）。 */
const intervalPresets = [
  { label: '1 小时', minutes: 60 },
  { label: '3 小时', minutes: 180 },
  { label: '6 小时', minutes: 360 },
  { label: '12 小时', minutes: 720 },
  { label: '24 小时', minutes: 1440 },
]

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
      // 概览只用于引导步骤的展示，失败不影响设置本身
      http.get<OverviewLite>('/overview').catch(() => null),
    ])
    applySettings(settingsRes.data)
    overview.value = overviewRes?.data ?? null
    loadError.value = ''
  } catch (error) {
    loadError.value = errorMessage(error, '加载设置失败')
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
const cloudStatus = computed(() => {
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
    message.warning('请填写提前续签天数')
    return
  }
  if (form.renew.check_interval_minutes === null || form.renew.check_interval_minutes < 1) {
    message.warning('请填写证书检查间隔（至少 1 分钟）')
    return
  }
  const retention = form.notify.retention_days
  if (retention === null || retention < 1 || retention > 3650) {
    message.warning('请填写事件日志保留天数（1–3650 天）')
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
        ...(form.notify.clear
          ? { clear: true }
          : { webhook_url: form.notify.webhook_url }),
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
    message.success('设置已保存')
  } catch (error) {
    message.error(errorMessage(error, '保存设置失败'))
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
      `测试通知已发送${data.platform ? `（${data.platform}）` : ''}，请检查接收端`,
    )
  } catch (error) {
    message.error(errorMessage(error, '发送测试通知失败'))
  } finally {
    testingWebhook.value = false
  }
}

// ── 启动配置（只读，来自 .env）────────────────────────────────────

function formatInterval(seconds: number): string {
  if (!seconds) return '—'
  if (seconds % 86400 === 0) return `${seconds / 86400} 天`
  if (seconds % 3600 === 0) return `${seconds / 3600} 小时`
  if (seconds % 60 === 0) return `${seconds / 60} 分钟`
  return `${seconds} 秒`
}

const envRows = computed(() => {
  const data = settings.value?.env
  if (!data) return []
  return [
    { label: '管理员账号', value: data.admin_user, mono: true, hint: 'ADMIN_USER' },
    { label: '监听地址', value: data.listen_addr, mono: true, hint: 'LISTEN_ADDR' },
    {
      label: '访问路径',
      value: data.base_path || '/（根路径）',
      mono: true,
      hint: 'BASE_PATH',
    },
    { label: '数据目录', value: data.data_dir, mono: true, hint: 'DATA_DIR' },
    {
      label: '面板版本',
      value: overview.value?.version ?? '—',
      mono: true,
      hint: '',
    },
  ]
})

onMounted(() => {
  void load()
})
</script>

<template>
  <n-el class="page">
    <n-alert v-if="loadError" type="error" :title="loadError" />

    <n-flex class="page-head" justify="space-between" align="center" :wrap="true">
      <n-text depth="3" class="page-desc">配置保存在系统设置中，保存后立即生效。</n-text>
      <n-button text type="primary" size="small" @click="router.push('/help')">
        配置指引与说明见帮助页 →
      </n-button>
    </n-flex>

    <n-el class="settings-stack">
      <!-- 启动配置（只读，来自 .env） -->
      <n-card :loading="loading && !settings">
        <template #header>
          <n-text class="card-title">启动配置（.env）</n-text>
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

      <!-- 云平台 API 凭证 -->
      <n-card :loading="loading && !settings">
        <template #header>
          <n-text class="card-title">云平台 API 凭证</n-text>
        </template>

        <n-alert
          v-if="settings && !settings.env.cert_provider_ready"
          type="warning"
          :bordered="false"
          class="card-alert"
        >
          未配置凭证：自动签发与续签不可用。
        </n-alert>

        <n-el class="provider-grid">
          <n-el class="cloud-provider">
            <n-el class="cloud-head">
              <n-el class="cloud-title">
                <n-text strong>阿里云</n-text>
                <n-tag
                  size="small"
                  :bordered="false"
                  :type="
                    cloudStatus?.aliyun.ready
                      ? 'success'
                      : cloudStatus?.aliyun.partial
                        ? 'warning'
                        : 'default'
                  "
                >
                  {{
                    cloudStatus?.aliyun.ready
                      ? '已配置'
                      : cloudStatus?.aliyun.partial
                        ? '只配置了一半'
                        : '未配置'
                  }}
                </n-tag>
                <n-text v-if="cloudStatus?.aliyun.sourceText" depth="3" class="cloud-source">
                  {{ cloudStatus.aliyun.sourceText }}
                </n-text>
              </n-el>
            </n-el>
            <n-form label-placement="top" class="cloud-form" :show-feedback="false">
              <n-el class="cloud-fields">
                <n-form-item label="AccessKey ID">
                  <n-input
                    v-model:value="form.cloud.aliyun.key"
                    type="password"
                    show-password-on="click"
                    :disabled="form.cloud.aliyun.clear"
                    :placeholder="settings?.env.ali_key_set ? '已配置（留空保持不变）' : '未配置'"
                    clearable
                  />
                </n-form-item>
                <n-form-item label="AccessKey Secret">
                  <n-input
                    v-model:value="form.cloud.aliyun.secret"
                    type="password"
                    show-password-on="click"
                    :disabled="form.cloud.aliyun.clear"
                    :placeholder="
                      settings?.env.ali_secret_set ? '已配置（留空保持不变）' : '未配置'
                    "
                    clearable
                  />
                </n-form-item>
              </n-el>
              <n-checkbox v-model:checked="form.cloud.aliyun.clear">
                清除已保存的阿里云凭证
              </n-checkbox>
            </n-form>
          </n-el>

          <n-el class="cloud-provider">
            <n-el class="cloud-head">
              <n-el class="cloud-title">
                <n-text strong>腾讯云</n-text>
                <n-tag
                  size="small"
                  :bordered="false"
                  :type="
                    cloudStatus?.tencent.ready
                      ? 'success'
                      : cloudStatus?.tencent.partial
                        ? 'warning'
                        : 'default'
                  "
                >
                  {{
                    cloudStatus?.tencent.ready
                      ? '已配置'
                      : cloudStatus?.tencent.partial
                        ? '只配置了一半'
                        : '未配置'
                  }}
                </n-tag>
                <n-text v-if="cloudStatus?.tencent.sourceText" depth="3" class="cloud-source">
                  {{ cloudStatus.tencent.sourceText }}
                </n-text>
              </n-el>
            </n-el>
            <n-form label-placement="top" class="cloud-form" :show-feedback="false">
              <n-el class="cloud-fields">
                <n-form-item label="SecretId">
                  <n-input
                    v-model:value="form.cloud.tencent.secret_id"
                    type="password"
                    show-password-on="click"
                    :disabled="form.cloud.tencent.clear"
                    :placeholder="
                      settings?.env.tencent_secret_id_set ? '已配置（留空保持不变）' : '未配置'
                    "
                    clearable
                  />
                </n-form-item>
                <n-form-item label="SecretKey">
                  <n-input
                    v-model:value="form.cloud.tencent.secret_key"
                    type="password"
                    show-password-on="click"
                    :disabled="form.cloud.tencent.clear"
                    :placeholder="
                      settings?.env.tencent_secret_key_set ? '已配置（留空保持不变）' : '未配置'
                    "
                    clearable
                  />
                </n-form-item>
              </n-el>
              <n-checkbox v-model:checked="form.cloud.tencent.clear">
                清除已保存的腾讯云凭证
              </n-checkbox>
            </n-form>
          </n-el>
        </n-el>
      </n-card>

      <!-- 证书签发 -->
      <n-card :loading="loading && !settings">
        <template #header>
          <n-text class="card-title">证书签发（ACME）</n-text>
        </template>

        <n-form label-placement="top">
          <n-el class="form-grid">
            <n-form-item label="账户邮箱（选填）">
              <n-input
                v-model:value="form.acme.email"
                placeholder="ops@example.com"
                clearable
              />
            </n-form-item>

            <n-form-item label="签发环境">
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

      <!-- 自动续签 -->
      <n-card :loading="loading && !settings">
        <template #header>
          <n-text class="card-title">自动续签</n-text>
        </template>

        <n-form label-placement="top">
          <n-el class="form-grid">
            <n-form-item label="提前续签天数">
              <n-el class="days-row">
                <n-input-number
                  v-model:value="form.renew.days_before"
                  :min="1"
                  :max="365"
                  :show-button="false"
                  style="width: 140px"
                />
                <n-text depth="3" class="days-unit">天</n-text>
                <n-el class="days-presets">
                  <n-button
                    v-for="days in [7, 14, 30, 60]"
                    :key="days"
                    size="tiny"
                    quaternary
                    :type="form.renew.days_before === days ? 'primary' : 'default'"
                    @click="form.renew.days_before = days"
                  >
                    {{ days }} 天
                  </n-button>
                </n-el>
              </n-el>
            </n-form-item>

            <n-form-item label="检查间隔">
              <n-el class="days-row">
                <n-input-number
                  v-model:value="form.renew.check_interval_minutes"
                  :min="1"
                  :max="10080"
                  :show-button="false"
                  style="width: 140px"
                />
                <n-text depth="3" class="days-unit">分钟</n-text>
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
            当前每
            <n-text strong>{{ formatInterval((form.renew.check_interval_minutes ?? 0) * 60) }}</n-text>
            检查一次。
          </n-text>
        </n-form>
      </n-card>

      <!-- 通知与日志 -->
      <n-card :loading="loading && !settings">
        <template #header>
          <n-text class="card-title">通知与日志</n-text>
        </template>

        <n-form label-placement="top">
          <n-el class="notify-grid">
            <n-form-item label="Webhook 通知地址">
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
                    @click="testWebhook"
                  >
                    发送测试通知
                  </n-button>
                </n-el>
                <n-checkbox v-model:checked="form.notify.clear">
                  清除已保存的 Webhook 地址
                </n-checkbox>
                <n-text depth="3" class="webhook-hint">
                  支持企业微信、钉钉、飞书群机器人（按地址自动识别消息格式）与通用 JSON
                  Webhook；触发：所有错误事件、证书签发成功、证书到期提醒（到期前 7
                  天内每天一条）。地址只写不读，保存后不会回显。
                </n-text>
              </n-el>
            </n-form-item>

            <n-form-item label="事件日志保留天数">
              <n-el class="days-row">
                <n-input-number
                  v-model:value="form.notify.retention_days"
                  :min="1"
                  :max="3650"
                  :show-button="false"
                  style="width: 140px"
                />
                <n-text depth="3" class="days-unit">天</n-text>
                <n-el class="days-presets">
                  <n-button
                    v-for="days in retentionPresets"
                    :key="days"
                    size="tiny"
                    quaternary
                    :type="form.notify.retention_days === days ? 'primary' : 'default'"
                    @click="form.notify.retention_days = days"
                  >
                    {{ days }} 天
                  </n-button>
                </n-el>
              </n-el>
            </n-form-item>
          </n-el>

          <n-text depth="3" class="hint-line">
            超过保留天数的事件日志由后台自动清理（启动时及之后每 6 小时检查一次）。
          </n-text>
        </n-form>
      </n-card>

    </n-el>

    <!-- 操作条 -->
    <n-el class="settings-actions" :class="{ dirty }">
      <n-text depth="3" class="actions-hint">
        {{ dirty ? '有未保存的修改' : '所有修改已保存' }}
      </n-text>
      <n-button quaternary :disabled="!dirty || saving" @click="resetChanges">放弃修改</n-button>
      <n-button :loading="loading" @click="load">重新加载</n-button>
      <n-button type="primary" :loading="saving" :disabled="loading || !dirty" @click="save">
        保存设置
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

.card-alert {
  margin-bottom: 16px;
}

.env-key {
  font-size: 12px;
}

/* ── 卡片纵排（不再左右两栏） ─────────────────────────────── */

.settings-stack {
  display: flex;
  flex-direction: column;
  gap: 16px;
  min-width: 0;
}

/* ── 云平台 API 凭证：两家厂商自动排成两列 ─────────────────── */

.provider-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 380px), 1fr));
  gap: 16px;
  align-items: start;
}

.cloud-provider {
  min-width: 0;
  padding: 14px 16px 16px;
  border: 1px solid var(--n-border-color, #eef0f3);
  border-radius: 10px;
  background: var(--n-body-color, #fafbfc);
}

.cloud-head {
  margin-bottom: 10px;
}

.cloud-title {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  font-size: 14px;
  line-height: 1.4;
}

.cloud-source {
  font-size: 12px;
  font-weight: 400;
}

.cloud-fields {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
  margin-bottom: 4px;
}

/* ── 表单：宽屏两列、窄屏单列 ─────────────────────────────── */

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
  border: 1px solid var(--n-border-color, #eef0f3);
  border-radius: 8px;
  background: var(--n-body-color, #fafbfc);
}

.option-title {
  min-width: 0;
  flex: 1;
  font-size: 13px;
  line-height: 1.5;
}

.option-title.is-warn {
  color: #d46b08;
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

/* ── 通知与日志：Webhook 字段 + 事件保留天数 ────────────────── */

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

/* ── 启动配置（.env）：横向平铺的网格 ─────────────────────── */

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
  border: 1px solid var(--n-border-color, #eef0f3);
  border-radius: 9px;
  background: var(--n-body-color, #fafbfc);
}

.env-label {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  font-size: 12px;
  color: var(--n-text-color-3, #86909c);
}

.env-value {
  font-size: 13px;
  color: var(--n-text-color-1, #1f2329);
  word-break: break-all;
}

.env-value.mono {
  font-family: var(--n-font-family-mono, ui-monospace, SFMono-Regular, Menlo, Consolas, monospace);
  font-size: 12.5px;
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
  border: 1px solid var(--n-border-color, #eef0f3);
  border-radius: 10px;
  background: var(--n-card-color, rgba(255, 255, 255, 0.94));
  backdrop-filter: blur(6px);
}

.settings-actions.dirty {
  border-color: rgba(24, 160, 88, 0.35);
  box-shadow: 0 4px 14px rgba(15, 23, 42, 0.06);
}

.actions-hint {
  margin-right: auto;
  font-size: 12.5px;
}

.settings-actions.dirty .actions-hint {
  color: var(--n-primary-color, #18a058);
  font-weight: 500;
}

@media (max-width: 640px) {
  .cloud-fields {
    grid-template-columns: minmax(0, 1fr);
  }

  .settings-actions {
    flex-wrap: wrap;
  }

  .actions-hint {
    width: 100%;
    margin-bottom: 4px;
  }
}
</style>
