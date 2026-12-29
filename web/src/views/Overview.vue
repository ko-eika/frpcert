<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue'
import { RouterLink, useRouter } from 'vue-router'
import {
  NAlert,
  NButton,
  NCard,
  NEl,
  NEmpty,
  NGi,
  NGrid,
  NList,
  NListItem,
  NTag,
  NText,
} from 'naive-ui'
import { errorMessage, http } from '../api/http'
import InfoTip from '../components/InfoTip.vue'
import { useAppStore } from '../stores/app'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()
const app = useAppStore()

interface OverviewEvent {
  id: number
  domain_id: number | null
  level: string
  message: string
  message_en: string
  created_at: string
}

/** 英文界面优先显示英文文案；旧事件（message_en 为空）回退中文。 */
function eventMessage(event: OverviewEvent): string {
  return app.locale === 'en' && event.message_en ? event.message_en : event.message
}

interface OverviewData {
  version: string
  frpc: {
    installed: boolean
    running: boolean
    version: string | null
    message: string
    last_apply: { ok: boolean; at: string; message: string } | null
  }
  domains: { total: number; enabled: number; expiring: number; expired: number; error: number }
  recent_events: OverviewEvent[]
  server_time: string
}

const router = useRouter()
const data = ref<OverviewData | null>(null)
const loadError = ref('')
let timer: number | undefined

async function refresh() {
  try {
    const response = await http.get<OverviewData>('/overview')
    data.value = response.data
    loadError.value = ''
  } catch (error) {
    loadError.value = errorMessage(error, t('加载首页数据失败'))
  }
}

function eventTagType(level: string): 'default' | 'info' | 'warning' | 'error' {
  if (level === 'error') return 'error'
  if (level === 'warn') return 'warning'
  if (level === 'info') return 'info'
  return 'default'
}

function eventLevelLabel(level: string): string {
  if (level === 'error') return t('错误')
  if (level === 'warn') return t('警告')
  if (level === 'info') return t('信息')
  return level
}

function formatTime(iso: string): string {
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return iso
  const pad = (value: number) => String(value).padStart(2, '0')
  return (
    `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ` +
    `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`
  )
}

const hasNoDomains = computed(() => data.value !== null && data.value.domains.total === 0)

const stats = computed(() => {
  const overview = data.value
  return [
    {
      key: 'frpc',
      label: t('frpc 进程'),
      value: overview ? (overview.frpc.running ? t('运行中') : t('未运行')) : '—',
      hint: overview
        ? overview.frpc.running
          ? `frpc ${overview.frpc.version ?? t('版本未知')}${overview.frpc.last_apply ? `\n${t('最近应用：{0}', [formatTime(overview.frpc.last_apply.at)])}` : ''}`
          : overview.frpc.message
        : '',
      tone: overview ? (overview.frpc.running ? 'ok' : 'warn') : 'muted',
      to: { name: 'frpc' },
      link: t('穿透服务'),
    },
    {
      key: 'domains',
      label: t('已启用域名'),
      value: overview ? `${overview.domains.enabled} / ${overview.domains.total}` : '—',
      hint: overview ? t('已启用 / 总数（共 {0} 个域名）', [overview.domains.total]) : '',
      tone: 'brand',
      to: { name: 'domains' },
      link: t('域名管理'),
    },
    {
      key: 'expiring',
      label: t('即将过期'),
      value: overview ? String(overview.domains.expiring) : '—',
      hint: t('证书剩余天数已进入「系统设置 → 提前续签天数」的阈值，到期前会自动续签'),
      tone: overview && overview.domains.expiring > 0 ? 'warn' : 'muted',
      to: { name: 'domains' },
      link: t('查看域名'),
    },
    {
      key: 'error',
      label: t('异常证书'),
      value: overview ? String(overview.domains.error) : '—',
      hint: overview
        ? overview.domains.expired > 0
          ? t('其中 {0} 个已过期', [overview.domains.expired])
          : t('签发失败或状态异常，可在「域名管理」查看具体错误')
        : '',
      tone: overview && overview.domains.error > 0 ? 'danger' : 'muted',
      to: { name: 'domains' },
      link: t('查看域名'),
    },
  ]
})

onMounted(() => {
  void refresh()
  timer = window.setInterval(() => void refresh(), 10000)
})

onUnmounted(() => {
  if (timer !== undefined) window.clearInterval(timer)
})
</script>

<template>
  <n-el class="page">
    <n-alert v-if="loadError" type="error" :title="loadError" />

    <n-alert v-if="hasNoDomains" type="info" :bordered="false">
      <template #header>{{ $t('还没有域名') }}</template>
      <n-el class="onboarding">
        <n-el tag="p" class="onboarding-text">
          {{ $t('先到「穿透服务」确认 frpc 可用并填写 frps 连接，再到「域名管理」添加第一个域名；FrpCert 会自动申请证书并接管 frpc 配置。') }}
        </n-el>
        <n-el class="onboarding-actions">
          <n-button size="small" type="primary" secondary @click="router.push({ name: 'frpc' })">
            {{ $t('去穿透服务') }}
          </n-button>
          <n-button size="small" secondary @click="router.push({ name: 'domains' })">
            {{ $t('添加域名') }}
          </n-button>
        </n-el>
      </n-el>
    </n-alert>

    <n-grid :cols="4" :x-gap="16" :y-gap="16" responsive="screen" item-responsive>
      <n-gi v-for="stat in stats" :key="stat.key" span="4 s:2 m:1">
        <n-card :bordered="false" class="stat-card" :class="`tone-${stat.tone}`">
          <n-el class="stat-head">
            <n-el tag="span" class="stat-label">
              {{ stat.label }}
              <InfoTip v-if="stat.hint" :text="stat.hint" />
            </n-el>
            <RouterLink class="stat-link" :to="stat.to">{{ stat.link }}</RouterLink>
          </n-el>
          <n-el class="stat-value">{{ stat.value }}</n-el>
        </n-card>
      </n-gi>
    </n-grid>

    <n-card :title="$t('最近事件')">
      <template #header-extra>
        <n-el class="card-actions">
          <InfoTip
            v-if="data"
            :text="`每 10 秒自动刷新\n服务器时间 ${formatTime(data.server_time)}`"
          />
          <RouterLink class="card-link" :to="{ name: 'events' }">{{ $t('全部日志 →') }}</RouterLink>
        </n-el>
      </template>
      <n-empty
        v-if="data !== null && data.recent_events.length === 0"
        :description="$t('暂无事件，配置变更与证书操作会记录在这里')"
      />
      <n-list v-else-if="data !== null" hoverable class="event-list">
        <n-list-item v-for="event in data.recent_events" :key="event.id">
          <n-el class="event-row">
            <n-el class="event-main">
              <n-tag size="small" :type="eventTagType(event.level)" :bordered="false">
                {{ eventLevelLabel(event.level) }}
              </n-tag>
              <n-text class="event-msg">{{ eventMessage(event) }}</n-text>
            </n-el>
            <n-text depth="3" class="event-time">{{ formatTime(event.created_at) }}</n-text>
          </n-el>
        </n-list-item>
      </n-list>
    </n-card>
  </n-el>
</template>

<style scoped>
.onboarding {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  flex-wrap: wrap;
}

.onboarding-text {
  margin: 0;
  line-height: 1.6;
}

.onboarding-actions {
  display: flex;
  gap: 8px;
  flex-shrink: 0;
}

.stat-card {
  position: relative;
  height: 100%;
  overflow: hidden;
  padding-left: 6px;
  --accent: var(--fc-border-strong);
}

.stat-card::before {
  content: '';
  position: absolute;
  left: 0;
  top: 0;
  bottom: 0;
  width: 4px;
  background: var(--accent);
}

.stat-card.tone-ok {
  --accent: var(--fc-primary);
}

.stat-card.tone-brand {
  --accent: var(--fc-info);
}

.stat-card.tone-warn {
  --accent: var(--fc-warning);
}

.stat-card.tone-danger {
  --accent: var(--fc-error);
}

.stat-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.stat-label {
  display: inline-flex;
  align-items: center;
  font-size: 13px;
  color: var(--fc-text-secondary);
}

.stat-link {
  font-size: 12px;
  color: var(--fc-text-tertiary) !important;
  text-decoration: none;
  white-space: nowrap;
}

.stat-link:hover {
  color: var(--fc-primary) !important;
}

.stat-value {
  margin-top: 10px;
  font-size: 26px;
  font-weight: 600;
  line-height: 1.2;
  color: var(--fc-text);
  font-variant-numeric: tabular-nums;
}

.card-actions {
  display: flex;
  align-items: center;
  gap: 10px;
}

.card-link {
  font-size: 12.5px;
  color: var(--fc-primary-deep) !important;
  text-decoration: none;
}

.card-link:hover {
  text-decoration: underline;
}

.event-list :deep(.n-list-item) {
  padding: 10px 4px;
}

.event-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  width: 100%;
  min-width: 0;
}

.event-main {
  display: flex;
  align-items: center;
  gap: 10px;
  min-width: 0;
  flex: 1;
}

.event-msg {
  min-width: 0;
  line-height: 1.5;
  word-break: break-word;
}

.event-time {
  font-size: 12px;
  white-space: nowrap;
  flex-shrink: 0;
  font-variant-numeric: tabular-nums;
}

</style>
