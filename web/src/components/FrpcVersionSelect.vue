<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import {
  NAlert,
  NButton,
  NEl,
  NInput,
  NModal,
  NPopover,
  NTag,
  NText,
  useDialog,
  useMessage,
} from 'naive-ui'
import { errorMessage, http } from '../api/http'
import type {
  AvailableVersions,
  FrpcVersionEntry,
  FrpcVersionsView,
  SettingsView,
} from '../api/types'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const emit = defineEmits<{ (e: 'changed'): void }>()
const message = useMessage()
const dialog = useDialog()

const open = ref(false)
const versions = ref<FrpcVersionsView | null>(null)
const versionsLoading = ref(false)
const versionsError = ref('')
const available = ref<AvailableVersions | null>(null)
const availableLoading = ref(false)
const busyVersion = ref<string | null>(null)
const customVersion = ref('')

// 下载源配置弹窗（版本列表源固定走默认，不再暴露配置）
const sourceModalOpen = ref(false)
const sourceBases = ref<string[]>([])
const sourceDefaultBase = ref('')
const sourceSaving = ref(false)
const sourceError = ref('')
const newBase = ref('')

const DOWNLOAD_PRESETS = [
  { label: 'GitHub 官方', url: 'https://github.com/fatedier/frp/releases' },
  {
    label: 'gh-proxy 加速',
    url: 'https://gh-proxy.com/https://github.com/fatedier/frp/releases',
  },
]

let timers: number[] = []

function clearTimers() {
  for (const handle of timers) window.clearTimeout(handle)
  timers = []
}

function scheduleRefresh(delays: number[]) {
  clearTimers()
  timers = delays.map((delay) =>
    window.setTimeout(() => {
      void loadVersions()
      emit('changed')
    }, delay),
  )
}

async function loadVersions() {
  versionsLoading.value = true
  try {
    const { data } = await http.get<FrpcVersionsView>('/frpc/versions')
    versions.value = data
    versionsError.value = ''
  } catch (error) {
    versionsError.value = errorMessage(error, t('加载 frpc 版本列表失败'))
  } finally {
    versionsLoading.value = false
  }
}

async function loadAvailable() {
  if (availableLoading.value) return
  availableLoading.value = true
  try {
    const { data } = await http.get<AvailableVersions>('/frpc/versions/available')
    available.value = data
  } catch (error) {
    available.value = {
      versions: [],
      source: '',
      live: false,
      message: errorMessage(error, '获取可用版本列表失败'),
    }
  } finally {
    availableLoading.value = false
  }
}

const activeVersion = computed(() => versions.value?.active ?? '')
const installedSet = computed(() => {
  const set = new Set<string>()
  for (const entry of versions.value?.versions ?? []) {
    if (entry.installed) set.add(entry.version)
  }
  return set
})

const installedEntries = computed(() =>
  (versions.value?.versions ?? []).filter((entry) => entry.installed),
)
const pendingEntry = computed(
  () => versions.value?.versions.find((entry) => !entry.installed && entry.active) ?? null,
)
const availableToInstall = computed(() =>
  (available.value?.versions ?? []).filter(
    (version) => !installedSet.value.has(version) && version !== pendingEntry.value?.version,
  ),
)

const isPending = computed(
  () => pendingEntry.value !== null && pendingEntry.value.version === activeVersion.value,
)

const triggerLabel = computed(() => {
  if (!versions.value) return '加载中…'
  return activeVersion.value ? `v${activeVersion.value}` : '未选择版本'
})

const triggerMeta = computed(() => {
  if (!versions.value) return '正在读取版本列表'
  if (!activeVersion.value) return '尚未选择版本 · 点此挑选并下载'
  if (isPending.value) return '未安装 · 应用或重启时自动下载安装'
  return `frpc ${activeVersion.value} · 托管版本`
})

function managedMeta(entry: FrpcVersionEntry): string {
  return entry.installed ? `frpc ${entry.detected ?? entry.version} · ${entry.path}` : entry.path
}

const downloadSummary = computed(() => {
  const list = versions.value?.download_bases ?? []
  if (list.length === 0) return versions.value?.download_base || '未配置'
  if (list.length === 1) return list[0]
  return `${list[0]} 等 ${list.length} 个源（按顺序回退）`
})

async function selectVersion(version: string) {
  if (busyVersion.value) return
  if (version === activeVersion.value) {
    if (isPending.value) {
      message.info(t('当前版本尚未安装，点击「安装并应用」即可下载安装'))
    }
    return
  }
  const alreadyInstalled = installedSet.value.has(version)
  busyVersion.value = version
  try {
    await http.put<SettingsView>('/settings', { frpc: { version } })
    message.success(
      alreadyInstalled
        ? `已切换到 frpc ${version}，正在重启 frpc`
        : `已选择 frpc ${version}（未安装），正在自动下载安装并重启`,
    )
    open.value = false
    await loadVersions()
    emit('changed')
    scheduleRefresh(alreadyInstalled ? [900, 2500] : [1200, 3200, 7000])
  } catch (error) {
    message.error(errorMessage(error, t('切换 frpc 版本失败')))
  } finally {
    busyVersion.value = null
  }
}

async function installVersion(version: string, applyAfter: boolean) {
  if (busyVersion.value) return
  busyVersion.value = version
  try {
    const { data } = await http.post<FrpcVersionsView>(
      '/frpc/versions/download',
      { version },
      { timeout: 300000 },
    )
    versions.value = data
    versionsError.value = ''
  } catch (error) {
    message.error(errorMessage(error, t('下载 frpc {0} 失败', [version])))
    busyVersion.value = null
    return
  }
  if (applyAfter) {
    try {
      await http.post('/frpc/apply', null, { timeout: 600000 })
      message.success(t('frpc {0} 已安装并应用重启', [version]))
    } catch (error) {
      message.error(errorMessage(error, t('应用 frpc 配置失败')))
    }
    emit('changed')
    scheduleRefresh([900, 2500])
    void loadVersions()
  } else {
    message.success(t('frpc {0} 已下载并安装，可在列表中选择使用', [version]))
    customVersion.value = ''
  }
  busyVersion.value = null
}

function installCustom() {
  const version = customVersion.value.trim()
  if (!version) {
    message.warning(t('请输入要下载的 frpc 版本号，例如 0.68.0'))
    return
  }
  void installVersion(version, false)
}

async function doUninstall(entry: FrpcVersionEntry) {
  busyVersion.value = entry.version
  try {
    const { data } = await http.delete<FrpcVersionsView>(`/frpc/versions/${entry.version}`)
    versions.value = data
    message.success(t('已卸载 frpc {0}', [entry.version]))
  } catch (error) {
    message.error(errorMessage(error, t('卸载 frpc 版本失败')))
    await loadVersions()
  } finally {
    busyVersion.value = null
  }
}

function uninstall(entry: FrpcVersionEntry) {
  if (busyVersion.value) return
  dialog.warning({
    title: `卸载 frpc ${entry.version}`,
    content: `将删除托管目录里的 frpc ${entry.version}（${entry.path}），其他版本不受影响。`,
    positiveText: '卸载',
    negativeText: '取消',
    onPositiveClick: () => {
      void doUninstall(entry)
    },
  })
}

function reloadAll() {
  void loadVersions()
  void loadAvailable()
}

async function openSourceModal() {
  sourceError.value = ''
  newBase.value = ''
  open.value = false
  try {
    const { data } = await http.get<SettingsView>('/settings')
    sourceBases.value = [...data.frpc.download.bases]
    sourceDefaultBase.value = data.frpc.download.default_base
    sourceModalOpen.value = true
  } catch (error) {
    message.error(errorMessage(error, t('加载下载源设置失败')))
  }
}

function addBase(url?: string) {
  const value = (url ?? newBase.value).trim()
  if (!value) return
  if (sourceBases.value.includes(value.replace(/\/+$/, ''))) {
    message.warning(t('该下载源已在列表中'))
    return
  }
  sourceBases.value = [...sourceBases.value, value]
  if (!url) newBase.value = ''
}

function moveBase(index: number, delta: number) {
  const target = index + delta
  if (target < 0 || target >= sourceBases.value.length) return
  const list = [...sourceBases.value]
  const swap = list[index]
  list[index] = list[target]
  list[target] = swap
  sourceBases.value = list
}

function resetSources() {
  sourceBases.value = sourceDefaultBase.value ? [sourceDefaultBase.value] : []
  sourceError.value = ''
}

async function saveSources() {
  if (sourceSaving.value) return
  sourceError.value = ''
  sourceSaving.value = true
  try {
    await http.put<SettingsView>('/settings', {
      frpc: {
        download: {
          bases: sourceBases.value,
          // 界面不再配置版本列表源：保存时一并恢复默认（环境变量 / 内置 GitHub API）
          releases_apis: [],
        },
      },
    })
    sourceModalOpen.value = false
    message.success(t('下载源已保存'))
    available.value = null
    await loadVersions()
    void loadAvailable()
    emit('changed')
  } catch (error) {
    sourceError.value = errorMessage(error, t('保存下载源失败'))
  } finally {
    sourceSaving.value = false
  }
}

watch(open, (value) => {
  if (!value) return
  void loadVersions()
  if (!available.value && !availableLoading.value) void loadAvailable()
})

onMounted(() => {
  void loadVersions()
})

onUnmounted(() => {
  clearTimers()
})
</script>

<template>
  <n-popover
    v-model:show="open"
    trigger="click"
    placement="bottom-end"
    :show-arrow="false"
    :delay="0"
    raw
  >
    <template #trigger>
      <n-el tag="button"
        type="button"
        class="version-trigger"
        :class="{ open }"
        :disabled="versionsLoading && !versions"
      >
        <n-el tag="span" class="trigger-main">
          <n-el tag="span" class="trigger-label">
            {{ triggerLabel }}
            <n-el tag="span" v-if="isPending" class="pending-dot" :title="$t('未安装')"></n-el>
          </n-el>
          <n-el tag="span" class="trigger-meta" :title="triggerMeta">{{ triggerMeta }}</n-el>
        </n-el>
        <svg class="trigger-caret" :class="{ rotated: open }" viewBox="0 0 24 24">
          <path d="M6 9l6 6 6-6" />
        </svg>
      </n-el>
    </template>

    <n-el class="menu">
      <n-el class="menu-head">
        <n-el>
          <n-el class="menu-title">{{ $t('frpc 版本') }}</n-el>
          <n-el class="menu-sub">{{ $t('选择后自动应用并重启；未安装的版本会在重启时自动下载安装') }}</n-el>
        </n-el>
        <n-button quaternary size="tiny" :loading="versionsLoading" @click="reloadAll">
          {{ $t('刷新') }}
        </n-button>
      </n-el>

      <n-alert
        v-if="versionsError"
        type="error"
        :bordered="false"
        class="menu-alert"
        :title="versionsError"
      />
      <n-alert
        v-if="versions && !versions.download_supported"
        type="warning"
        :bordered="false"
        class="menu-alert"
      >
        {{ $t('当前平台') }} {{ versions.platform }} {{ $t('不支持自动下载，可手动把 frpc 放到托管目录 （&lt;DATA_DIR&gt;/frpc/versions/&lt;version&gt;/frpc）。') }}
      </n-alert>

      <n-el v-if="versions" class="menu-scroll">
        <template v-if="installedEntries.length || pendingEntry">
          <n-el class="group-label">
            {{ $t('托管版本') }}
            <n-el tag="span" class="group-count">{{ installedEntries.length }}</n-el>
          </n-el>
          <n-el
            v-for="entry in installedEntries"
            :key="entry.version"
            class="v-row"
            :class="{ active: entry.active }"
          >
            <n-el class="v-main">
              <n-el class="v-title">
                <n-el tag="span" class="v-name">v{{ entry.version }}</n-el>
                <n-tag v-if="entry.active" size="tiny" type="success" :bordered="false">
                  {{ $t('使用中') }}
                </n-tag>
              </n-el>
              <n-el class="v-meta" :title="managedMeta(entry)">{{ managedMeta(entry) }}</n-el>
            </n-el>
            <n-el class="v-actions">
              <n-button
                v-if="!entry.active"
                size="tiny"
                type="primary"
                ghost
                :loading="busyVersion === entry.version"
                :disabled="busyVersion !== null"
                @click="selectVersion(entry.version)"
              >
                {{ $t('选用') }}
              </n-button>
              <n-button
                v-if="!entry.active"
                size="tiny"
                type="error"
                ghost
                :disabled="busyVersion !== null"
                @click="uninstall(entry)"
              >
                {{ $t('卸载') }}
              </n-button>
            </n-el>
          </n-el>
          <n-el v-if="pendingEntry" class="v-row active pending">
            <n-el class="v-main">
              <n-el class="v-title">
                <n-el tag="span" class="v-name">v{{ pendingEntry.version }}</n-el>
                <n-tag size="tiny" type="success" :bordered="false">{{ $t('使用中') }}</n-tag>
                <n-tag size="tiny" type="warning" :bordered="false">{{ $t('未安装') }}</n-tag>
              </n-el>
              <n-el class="v-meta">
                {{ $t('应用配置或重启时会自动下载安装；也可以立即安装并应用') }}
              </n-el>
            </n-el>
            <n-el class="v-actions">
              <n-button
                size="tiny"
                type="primary"
                :loading="busyVersion === pendingEntry.version"
                :disabled="!versions.download_supported || busyVersion !== null"
                @click="installVersion(pendingEntry.version, true)"
              >
                {{ $t('安装并应用') }}
              </n-button>
            </n-el>
          </n-el>
        </template>

        <template v-if="availableToInstall.length">
          <n-el class="group-label">
            {{ $t('可安装版本') }}
            <n-tag
              v-if="available"
              size="tiny"
              :type="available.live ? 'success' : 'warning'"
              :bordered="false"
              :title="available.source"
            >
              {{ available.live ? '实时' : '内置常用' }}
            </n-tag>
          </n-el>
          <n-el v-for="version in availableToInstall" :key="version" class="v-row">
            <n-el class="v-main">
              <n-el class="v-title">
                <n-el tag="span" class="v-name">v{{ version }}</n-el>
                <n-tag size="tiny" type="warning" :bordered="false">{{ $t('未安装') }}</n-tag>
              </n-el>
              <n-el class="v-meta">{{ $t('官方 release · 自动校验 SHA-256 与 frpc -v 版本') }}</n-el>
            </n-el>
            <n-el class="v-actions">
              <n-button
                size="tiny"
                type="primary"
                ghost
                :loading="busyVersion === version"
                :disabled="!versions.download_supported || busyVersion !== null"
                @click="selectVersion(version)"
              >
                {{ $t('安装并使用') }}
              </n-button>
            </n-el>
          </n-el>
        </template>
        <n-el v-else-if="availableLoading" class="group-hint">{{ $t('正在获取版本列表…') }}</n-el>
      </n-el>

      <n-el class="menu-foot">
        <n-el class="foot-row">
          <n-input
            v-model:value="customVersion"
            size="small"
            :placeholder="$t('手动输入版本号，例如 0.72.1')"
            @keyup.enter="installCustom"
          />
          <n-button
            size="small"
            type="primary"
            :loading="busyVersion === customVersion.trim()"
            :disabled="!versions?.download_supported || busyVersion !== null"
            @click="installCustom"
          >
            {{ $t('下载并安装') }}
          </n-button>
        </n-el>
        <n-el v-if="available?.message" class="foot-note warn">{{ available.message }}</n-el>
        <n-el v-if="versions" class="foot-note foot-source">
          <n-el tag="span">{{ $t('平台') }} {{ versions.platform }} {{ $t('· 下载源') }} {{ downloadSummary }}</n-el>
          <n-el tag="button" type="button" class="link-btn" @click="openSourceModal">{{ $t('配置下载源') }}</n-el>
        </n-el>
      </n-el>
    </n-el>
  </n-popover>

  <n-modal
    v-model:show="sourceModalOpen"
    preset="card"
    :title="$t('下载源')"
    class="source-modal"
    :bordered="false"
    :style="{ width: '580px', maxWidth: 'calc(100vw - 24px)' }"
    :mask-closable="!sourceSaving"
  >
    <n-el class="src-body">
      <n-el tag="p" class="src-lead">
        {{ $t('填仓库的 releases 地址（如') }} <n-text code>https://github.com/fatedier/frp/releases</n-text>{{ $t('），程序会据此获取版本列表并自动推出下载地址；按顺序尝试（第一条优先），失败自动换下一个。') }}
      </n-el>
      <n-el tag="p" class="src-lead-sub">
        {{ $t('也可以填镜像/加速前缀（如 gh-proxy、自建镜像）；每个源都做 SHA-256 与') }} <n-text code>frpc -v</n-text> {{ $t('校验。下拉里的「可安装版本」获取失败会回退内置常用版本，不影响下载。') }}
      </n-el>

      <n-el class="src-section">
        <n-el v-if="!sourceBases.length" class="src-empty">
          {{ $t('未配置下载源，保存后恢复默认') }} <n-text code>{{ sourceDefaultBase || '内置默认' }}</n-text>
        </n-el>
        <n-el v-else class="src-list">
          <n-el v-for="(_, index) in sourceBases" :key="`base-${index}`" class="src-row">
            <n-el tag="span" class="src-index">{{ index + 1 }}</n-el>
            <n-input
              v-model:value="sourceBases[index]"
              class="src-input"
              size="small"
              :bordered="false"
              placeholder="https://github.com/fatedier/frp/releases"
            />
            <n-el class="src-actions">
              <n-el tag="button"
                type="button"
                class="icon-btn"
                :title="$t('上移')"
                :aria-label="$t('上移')"
                :disabled="index === 0"
                @click="moveBase(index, -1)"
              >
                <svg viewBox="0 0 24 24"><path d="M12 19V5M5 12l7-7 7 7" /></svg>
              </n-el>
              <n-el tag="button"
                type="button"
                class="icon-btn"
                :title="$t('下移')"
                :aria-label="$t('下移')"
                :disabled="index === sourceBases.length - 1"
                @click="moveBase(index, 1)"
              >
                <svg viewBox="0 0 24 24"><path d="M12 5v14M19 12l-7 7-7-7" /></svg>
              </n-el>
              <n-el tag="button"
                type="button"
                class="icon-btn danger"
                :title="$t('删除')"
                :aria-label="$t('删除')"
                @click="sourceBases.splice(index, 1)"
              >
                <svg viewBox="0 0 24 24"><path d="M18 6L6 18M6 6l12 12" /></svg>
              </n-el>
            </n-el>
          </n-el>
        </n-el>
        <n-el class="src-add">
          <n-input
            v-model:value="newBase"
            size="small"
            :placeholder="$t('添加下载源 URL（http/https 前缀地址）')"
            @keyup.enter="addBase()"
          />
          <n-button size="small" secondary @click="addBase()">{{ $t('添加') }}</n-button>
        </n-el>
        <n-el class="src-presets">
          <n-el tag="span" class="src-preset-label">{{ $t('常用') }}</n-el>
          <n-el tag="button"
            v-for="preset in DOWNLOAD_PRESETS"
            :key="preset.url"
            type="button"
            class="preset-chip"
            :title="preset.url"
            @click="addBase(preset.url)"
          >
            + {{ preset.label }}
          </n-el>
        </n-el>
      </n-el>

      <n-alert v-if="sourceError" type="error" :bordered="false" :title="sourceError" class="src-error" />
    </n-el>

    <template #footer>
      <n-el class="src-foot">
        <n-button size="small" quaternary :disabled="sourceSaving" @click="resetSources">
          {{ $t('恢复默认') }}
        </n-button>
        <n-el class="src-foot-right">
          <n-button size="small" :disabled="sourceSaving" @click="sourceModalOpen = false">
            {{ $t('取消') }}
          </n-button>
          <n-button size="small" type="primary" :loading="sourceSaving" @click="saveSources">
            {{ $t('保存') }}
          </n-button>
        </n-el>
      </n-el>
    </template>
  </n-modal>
</template>

<style scoped>
.version-trigger {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  min-width: 250px;
  max-width: 100%;
  padding: 8px 12px;
  border: 1px solid var(--fc-border-strong);
  border-radius: 9px;
  background: var(--fc-surface);
  cursor: pointer;
  text-align: left;
  transition:
    border-color 0.15s ease,
    box-shadow 0.15s ease;
}

.version-trigger:hover,
.version-trigger.open {
  border-color: var(--fc-primary);
  box-shadow: 0 0 0 2px color-mix(in srgb, var(--fc-primary) 12%, transparent);
}

.version-trigger:disabled {
  cursor: progress;
  opacity: 0.7;
}

.trigger-main {
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.trigger-label {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 14px;
  font-weight: 600;
  color: var(--fc-text);
}

.pending-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--fc-warning);
}

.trigger-meta {
  font-size: 12px;
  color: var(--fc-text-tertiary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  max-width: 260px;
}

.trigger-caret {
  width: 16px;
  height: 16px;
  flex-shrink: 0;
  fill: none;
  stroke: var(--fc-text-tertiary);
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
  transition: transform 0.18s ease;
}

.trigger-caret.rotated {
  transform: rotate(180deg);
}

.menu {
  width: 440px;
  max-width: calc(100vw - 20px);
  display: flex;
  flex-direction: column;
  border: 1px solid var(--fc-border);
  border-radius: 12px;
  background: var(--fc-surface);
  box-shadow: 0 12px 32px var(--fc-shadow-strong);
  overflow: hidden;
}

.menu-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  padding: 14px 16px 10px;
}

.menu-title {
  font-size: 14px;
  font-weight: 600;
  color: var(--fc-text);
}

.menu-sub {
  margin-top: 2px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--fc-text-tertiary);
}

.menu-alert {
  margin: 0 12px 8px;
  max-width: none;
}

.menu-scroll {
  max-height: 360px;
  overflow-y: auto;
  padding: 2px 10px 8px;
}

.group-label {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 10px 6px 6px;
  font-size: 12px;
  font-weight: 600;
  color: var(--fc-text-tertiary);
}

.group-count {
  padding: 0 6px;
  border-radius: 999px;
  background: var(--fc-surface-subtle);
  color: var(--fc-text-secondary);
  font-weight: 500;
}

.group-hint {
  padding: 10px 6px;
  font-size: 12px;
  color: var(--fc-text-tertiary);
}

.v-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 8px 8px 8px 10px;
  border-radius: 8px;
  border: 1px solid transparent;
}

.v-row:hover {
  background: var(--fc-surface-muted);
}

.v-row.active {
  background: var(--fc-primary-soft);
  border-color: color-mix(in srgb, var(--fc-primary) 25%, transparent);
}

.v-row.pending {
  border-color: color-mix(in srgb, var(--fc-warning) 45%, transparent);
  background: var(--fc-warning-soft);
}

.v-main {
  min-width: 0;
  flex: 1;
}

.v-title {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.v-name {
  font-size: 13px;
  font-weight: 600;
  color: var(--fc-text);
}

.v-meta {
  margin-top: 2px;
  font-size: 11.5px;
  color: var(--fc-text-tertiary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.v-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}

.menu-foot {
  border-top: 1px solid var(--fc-border-soft);
  padding: 10px 14px 12px;
  background: var(--fc-surface-soft);
}

.foot-row {
  display: flex;
  align-items: center;
  gap: 8px;
}

.foot-note {
  margin-top: 6px;
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--fc-text-tertiary);
  word-break: break-all;
}

.foot-note.warn {
  color: var(--fc-warning-deep);
}

.foot-source {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
}

.foot-source span {
  min-width: 0;
  word-break: break-all;
}

.link-btn {
  flex-shrink: 0;
  padding: 0;
  border: none;
  background: none;
  color: var(--fc-primary);
  font-size: 11.5px;
  cursor: pointer;
}

.link-btn:hover {
  text-decoration: underline;
}

.src-body {
  max-height: 64vh;
  overflow-y: auto;
  margin-right: -4px;
  padding-right: 4px;
}

.src-lead {
  margin: 0 0 12px;
  font-size: 12.5px;
  line-height: 1.6;
  color: var(--fc-text-secondary);
}

.src-lead code,
.src-empty code {
  padding: 1px 5px;
  border-radius: 4px;
  background: var(--fc-border-soft);
  color: var(--fc-text);
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 11.5px;
  word-break: break-all;
}

.src-lead-sub {
  margin: -4px 0 12px;
  font-size: 12px;
  line-height: 1.6;
  color: var(--fc-text-placeholder);
}

.src-list {
  border: 1px solid var(--fc-border-soft);
  border-radius: 10px;
  background: var(--fc-surface);
  overflow: hidden;
}

.src-row {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 5px 6px 5px 12px;
  background: var(--fc-surface);
  transition: background 0.15s ease;
}

.src-row + .src-row {
  border-top: 1px solid var(--fc-divider);
}

.src-row:hover,
.src-row:focus-within {
  background: var(--fc-surface-soft);
}

.src-index {
  flex-shrink: 0;
  width: 14px;
  font-size: 11.5px;
  font-variant-numeric: tabular-nums;
  color: var(--fc-text-disabled);
}

.src-input {
  flex: 1;
  min-width: 0;
}

.src-input :deep(.n-input-wrapper) {
  padding: 0 2px;
}

.src-input :deep(.n-input__input-el) {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12px;
  color: var(--fc-text);
}

.src-actions {
  display: flex;
  align-items: center;
  flex-shrink: 0;
}

.icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 26px;
  padding: 0;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--fc-text-placeholder);
  cursor: pointer;
  transition:
    background 0.15s ease,
    color 0.15s ease;
}

.icon-btn svg {
  width: 14px;
  height: 14px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.8;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.icon-btn:hover:not(:disabled) {
  background: var(--fc-border-soft);
  color: var(--fc-text);
}

.icon-btn.danger:hover:not(:disabled) {
  background: var(--fc-error-soft);
  color: var(--fc-error);
}

.icon-btn:disabled {
  opacity: 0.3;
  cursor: default;
}

.src-empty {
  padding: 14px 12px;
  border: 1px dashed var(--fc-border-strong);
  border-radius: 10px;
  background: var(--fc-surface-soft);
  font-size: 12px;
  line-height: 1.6;
  color: var(--fc-text-tertiary);
  word-break: break-all;
}

.src-add {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 10px;
}

.src-add :deep(.n-input) {
  flex: 1;
  min-width: 0;
}

.src-presets {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 10px;
}

.src-preset-label {
  font-size: 12px;
  color: var(--fc-text-placeholder);
}

.preset-chip {
  display: inline-flex;
  align-items: center;
  height: 24px;
  padding: 0 9px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: var(--fc-surface-subtle);
  color: var(--fc-text-secondary);
  font-family: inherit;
  font-size: 12px;
  line-height: 1;
  cursor: pointer;
  transition:
    color 0.15s ease,
    background 0.15s ease;
}

.preset-chip:hover {
  background: var(--fc-primary-soft);
  color: var(--fc-primary);
}

.src-error {
  margin-top: 12px;
}

.src-foot {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.src-foot-right {
  display: flex;
  align-items: center;
  gap: 8px;
}

@media (max-width: 640px) {
  .version-trigger {
    min-width: 0;
    width: 100%;
  }

  .trigger-meta {
    max-width: 200px;
  }
}
</style>
