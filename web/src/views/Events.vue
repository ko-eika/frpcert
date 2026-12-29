<script setup lang="ts">
import { computed, h, onMounted, onUnmounted, ref } from 'vue'
import {
  NAlert,
  NButton,
  NCard,
  NDataTable,
  NEl,
  NEmpty,
  NSelect,
  NTag,
  NText,
} from 'naive-ui'
import type { DataTableColumns, SelectOption } from 'naive-ui'
import { errorMessage, http } from '../api/http'
import type { DomainView, EventRow } from '../api/types'
import InfoTip from '../components/InfoTip.vue'
import { useAppStore } from '../stores/app'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()
const app = useAppStore()

/** 英文界面优先显示英文文案；旧事件（message_en 为空）回退中文。 */
function eventMessage(row: EventRow): string {
  return app.locale === 'en' && row.message_en ? row.message_en : row.message
}

const PAGE_SIZE = 200
const MAX_EVENTS = 500
const events = ref<EventRow[]>([])
const domains = ref<DomainView[]>([])
const loading = ref(false)
const loadingMore = ref(false)
const hasMore = ref(false)
const loadError = ref('')
const level = ref<'all' | 'info' | 'warn' | 'error'>('all')
const domainFilter = ref<number>(0)
let timer: number | undefined

const levelOptions = computed<SelectOption[]>(() => [
  { label: t('全部级别'), value: 'all' },
  { label: t('信息'), value: 'info' },
  { label: t('警告'), value: 'warn' },
  { label: t('错误'), value: 'error' },
])

const domainOptions = computed<SelectOption[]>(() => [
  { label: t('全部域名'), value: 0 },
  ...domains.value.map((domain) => ({ label: domain.domain, value: domain.id })),
])

function levelLabel(value: string): string {
  if (value === 'error') return t('错误')
  if (value === 'warn') return t('警告')
  return t('信息')
}

function levelType(value: string): 'default' | 'info' | 'warning' | 'error' {
  if (value === 'error') return 'error'
  if (value === 'warn') return 'warning'
  if (value === 'info') return 'info'
  return 'default'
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

function domainName(id: number | null): string {
  if (id === null) return '—'
  return domains.value.find((domain) => domain.id === id)?.domain ?? `#${id}`
}

async function fetchEvents(limit: number, beforeId?: number): Promise<EventRow[]> {
  const params: Record<string, string | number> = { limit }
  if (level.value !== 'all') params.level = level.value
  if (domainFilter.value !== 0) params.domain_id = domainFilter.value
  if (beforeId !== undefined) params.before_id = beforeId
  const { data } = await http.get<EventRow[]>('/events', { params })
  return data
}

async function refresh(silent = false) {
  if (!silent) loading.value = true
  try {
    // 静默轮询时如果用户已加载更早的页，按当前条数刷新，避免列表被重置回第一页
    const limit = silent
      ? Math.min(MAX_EVENTS, Math.max(PAGE_SIZE, events.value.length))
      : PAGE_SIZE
    const data = await fetchEvents(limit)
    events.value = data
    hasMore.value = data.length === limit && limit < MAX_EVENTS
    loadError.value = ''
  } catch (error) {
    loadError.value = errorMessage(error, t('加载事件失败'))
  } finally {
    loading.value = false
  }
}

async function loadMore() {
  const last = events.value[events.value.length - 1]
  if (!last || loadingMore.value) return
  loadingMore.value = true
  try {
    const data = await fetchEvents(PAGE_SIZE, last.id)
    const seen = new Set(events.value.map((event) => event.id))
    events.value = [...events.value, ...data.filter((event) => !seen.has(event.id))]
    hasMore.value = data.length === PAGE_SIZE
    loadError.value = ''
  } catch (error) {
    loadError.value = errorMessage(error, t('加载更多事件失败'))
  } finally {
    loadingMore.value = false
  }
}

async function refreshDomains() {
  try {
    const { data } = await http.get<DomainView[]>('/domains')
    domains.value = data
  } catch {
    // 域名列表只用于筛选下拉，加载失败不影响事件列表
  }
}

const columns = computed<DataTableColumns<EventRow>>(() => [
  {
    title: t('时间'),
    key: 'created_at',
    width: 170,
    render: (row) => formatTime(row.created_at),
  },
  {
    title: t('级别'),
    key: 'level',
    width: 84,
    render: (row) =>
      h(
        NTag,
        { size: 'small', type: levelType(row.level), bordered: false },
        { default: () => levelLabel(row.level) },
      ),
  },
  {
    title: t('域名'),
    key: 'domain_id',
    width: 200,
    render: (row) => domainName(row.domain_id),
  },
  {
    title: t('消息'),
    key: 'message',
    minWidth: 320,
    render: (row) =>
      h(NText, { style: 'word-break: break-word' }, { default: () => eventMessage(row) }),
  },
])

onMounted(() => {
  void refresh()
  void refreshDomains()
  timer = window.setInterval(() => void refresh(true), 15000)
})

onUnmounted(() => {
  if (timer !== undefined) window.clearInterval(timer)
})
</script>

<template>
  <n-el class="page">
    <n-card>
      <template #header>
        <n-el tag="span" class="card-title">
          {{ $t('日志列表') }}
          <InfoTip :text="$t('记录配置应用、证书签发 / 上传、frpc 启停与域名变更等事件。\n每 15 秒自动刷新；一次最多加载 500 条，可按级别与域名筛选。')" />
        </n-el>
      </template>
      <template #header-extra>
        <n-button size="small" :loading="loading" @click="refresh()">{{ $t('刷新') }}</n-button>
      </template>

      <n-alert v-if="loadError" type="error" :title="loadError" style="margin-bottom: 16px" />

      <n-el class="toolbar">
        <n-el class="toolbar-filters">
          <n-select
            v-model:value="level"
            :options="levelOptions"
            size="small"
            style="width: 132px"
            @update:value="refresh()"
          />
          <n-select
            v-model:value="domainFilter"
            :options="domainOptions"
            size="small"
            style="width: 200px"
            @update:value="refresh()"
          />
        </n-el>
      </n-el>

      <n-data-table
        :columns="columns"
        :data="events"
        :loading="loading"
        :row-key="(row: EventRow) => row.id"
        :bordered="false"
        size="small"
        :max-height="580"
      >
        <template #empty>
          <n-empty :description="$t('暂无事件')" />
        </template>
      </n-data-table>

      <n-el v-if="events.length > 0" class="events-footer">
        <n-button v-if="hasMore" size="small" :loading="loadingMore" @click="loadMore">
          {{ $t('加载更早') }}
        </n-button>
        <n-text depth="3">
          {{
            hasMore
              ? t('已显示最近 {0} 条', [events.length])
              : t('已加载全部 {0} 条', [events.length])
          }}
        </n-text>
      </n-el>
    </n-card>
  </n-el>
</template>

<style scoped>
.toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  margin-bottom: 12px;
}

.toolbar-filters {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.events-footer {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 12px;
  margin-top: 14px;
  font-size: 12px;
}
</style>
