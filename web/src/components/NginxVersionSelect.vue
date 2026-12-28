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
  AvailableNginxVersions,
  NginxVersionEntry,
  NginxVersionsView,
} from '../api/types'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const emit = defineEmits<{ (e: 'changed'): void }>()
const message = useMessage()
const dialog = useDialog()

const open = ref(false)
const versions = ref<NginxVersionsView | null>(null)
const versionsLoading = ref(false)
const versionsError = ref('')
const available = ref<AvailableNginxVersions | null>(null)
const availableLoading = ref(false)
const busyKey = ref<string | null>(null)
const customVersion = ref('')

// 下载源配置弹窗（nginx.org 官方 Ubuntu 包目录）
const sourceModalOpen = ref(false)
const sourceBases = ref<string[]>([])
const sourceDefaultBase = ref('')
const sourceSaving = ref(false)
const sourceError = ref('')
const newBase = ref('')

const MAINLINE_BASE = 'https://nginx.org/packages/mainline/ubuntu/pool/nginx/n/nginx'
const STABLE_BASE = 'https://nginx.org/packages/ubuntu/pool/nginx/n/nginx'

const DOWNLOAD_PRESETS = [
  { label: 'nginx.org 稳定版', url: STABLE_BASE },
  { label: 'nginx.org 主线版', url: MAINLINE_BASE },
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
    const { data } = await http.get<NginxVersionsView>('/nginx/versions')
    versions.value = data
    versionsError.value = ''
  } catch (error) {
    versionsError.value = errorMessage(error, t('加载 nginx 版本列表失败'))
  } finally {
    versionsLoading.value = false
  }
}

async function loadAvailable() {
  if (availableLoading.value) return
  availableLoading.value = true
  try {
    const { data } = await http.get<AvailableNginxVersions>('/nginx/versions/available')
    available.value = data
  } catch (error) {
    available.value = {
      versions: [],
      source: '',
      live: false,
      message: errorMessage(error, '获取可用 nginx 版本失败'),
    }
  } finally {
    availableLoading.value = false
  }
}

const activeVersion = computed(() => versions.value?.active ?? '')
const systemActive = computed(() => versions.value !== null && activeVersion.value === '')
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
const availableToInstall = computed(() =>
  (available.value?.versions ?? []).filter((version) => !installedSet.value.has(version)),
)

const triggerLabel = computed(() => {
  if (!versions.value) return '加载中…'
  return activeVersion.value ? `v${activeVersion.value}` : '系统 nginx'
})

const triggerMeta = computed(() => {
  if (!versions.value) return '正在读取 nginx 版本'
  if (!activeVersion.value) {
    return versions.value.system_installed
      ? `系统 nginx ${versions.value.system_version ?? ''} · 点此下载其他版本`
      : '未检测到系统 nginx · 点此下载托管版本'
  }
  return `nginx ${versions.value.effective_version ?? activeVersion.value} · 托管版本`
})

function managedMeta(entry: NginxVersionEntry): string {
  return entry.installed ? `nginx ${entry.detected ?? entry.version} · ${entry.path}` : entry.path
}

const downloadSummary = computed(() => {
  const list = versions.value?.download_bases ?? []
  if (list.length === 0) return versions.value?.download_base || '未配置'
  if (list.length === 1) return list[0]
  return `${list[0]} 等 ${list.length} 个源（按顺序回退）`
})

async function selectVersion(version: string) {
  if (busyKey.value) return
  if (version === activeVersion.value) return
  busyKey.value = version || '__system__'
  try {
    const { data } = await http.put<NginxVersionsView>('/nginx/version', { version })
    versions.value = data
    versionsError.value = ''
    message.success(
      version
        ? `已切换到 nginx ${version}，正在重启 nginx`
        : '已切换到系统 nginx，正在重启 nginx',
    )
    open.value = false
    emit('changed')
    scheduleRefresh([900, 2400, 4500])
  } catch (error) {
    message.error(errorMessage(error, t('切换 nginx 版本失败')))
    // 若当前页面正经过内置 nginx，请求可能在服务端重启时被切断；稍后刷新状态确认真实结果
    scheduleRefresh([1500, 3500])
    await loadVersions()
  } finally {
    busyKey.value = null
  }
}

async function installVersion(version: string, useAfter: boolean) {
  if (busyKey.value) return
  const key = `install:${version}`
  busyKey.value = key
  try {
    const { data } = await http.post<NginxVersionsView>(
      '/nginx/versions/download',
      { version },
      { timeout: 300000 },
    )
    versions.value = data
    versionsError.value = ''
  } catch (error) {
    message.error(errorMessage(error, t('下载 nginx {0} 失败', [version])))
    busyKey.value = null
    return
  }
  if (useAfter) {
    try {
      const { data } = await http.put<NginxVersionsView>('/nginx/version', { version })
      versions.value = data
      message.success(t('nginx {0} 已安装并切换使用', [version]))
      open.value = false
      emit('changed')
      scheduleRefresh([900, 2400, 4500])
    } catch (error) {
      message.error(errorMessage(error, t('安装成功，但切换 nginx 版本失败')))
      scheduleRefresh([1500, 3500])
      await loadVersions()
    }
  } else {
    message.success(t('nginx {0} 已下载并安装，可在托管版本列表中选择使用', [version]))
    customVersion.value = ''
    emit('changed')
  }
  busyKey.value = null
}

function installCustom() {
  const version = customVersion.value.trim()
  if (!version) {
    message.warning(t('请输入要下载的 nginx 版本号，例如 1.30.9'))
    return
  }
  void installVersion(version, false)
}

async function doUninstall(entry: NginxVersionEntry) {
  busyKey.value = `remove:${entry.version}`
  try {
    const { data } = await http.delete<NginxVersionsView>(`/nginx/versions/${entry.version}`)
    versions.value = data
    message.success(t('已删除 nginx {0}', [entry.version]))
    emit('changed')
  } catch (error) {
    message.error(errorMessage(error, t('删除 nginx 版本失败')))
    await loadVersions()
  } finally {
    busyKey.value = null
  }
}

function uninstall(entry: NginxVersionEntry) {
  if (busyKey.value) return
  dialog.warning({
    title: `删除 nginx ${entry.version}`,
    content: `将删除托管目录里的 nginx ${entry.version}（${entry.path}），其他版本不受影响。`,
    positiveText: '删除',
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

function openSourceModal() {
  sourceError.value = ''
  newBase.value = ''
  open.value = false
  sourceBases.value = [...(versions.value?.download_bases ?? [])]
  sourceDefaultBase.value = versions.value?.default_download_base ?? STABLE_BASE
  sourceModalOpen.value = true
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
    const { data } = await http.put<NginxVersionsView>('/nginx/download-bases', {
      bases: sourceBases.value,
    })
    versions.value = data
    sourceModalOpen.value = false
    message.success(t('nginx 下载源已保存'))
    available.value = null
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
          <n-el tag="span" class="trigger-label">{{ triggerLabel }}</n-el>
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
          <n-el class="menu-title">{{ $t('nginx 版本') }}</n-el>
          <n-el class="menu-sub">{{ $t('选择后重启 nginx 生效；若当前正通过内置 nginx 访问面板，连接会短暂中断后自动恢复') }}</n-el>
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
        {{ $t('当前平台') }} {{ versions.platform }} {{ $t('不支持自动下载，可手动把 nginx 放到托管目录 （&lt;DATA_DIR&gt;/nginx/versions/&lt;version&gt;/nginx）。') }}
      </n-alert>

      <n-el v-if="versions" class="menu-scroll">
        <n-el class="group-label">{{ $t('系统 nginx') }}</n-el>
        <n-el class="v-row" :class="{ active: systemActive }">
          <n-el class="v-main">
            <n-el class="v-title">
              <n-el tag="span" class="v-name">{{ $t('系统 nginx') }}</n-el>
              <n-tag v-if="systemActive" size="tiny" type="success" :bordered="false">{{ $t('使用中') }}</n-tag>
              <n-tag v-if="!versions.system_installed" size="tiny" type="warning" :bordered="false">
                {{ $t('未检测到') }}
              </n-tag>
            </n-el>
            <n-el class="v-meta" :title="versions.system_bin">
              {{ versions.system_version ? `nginx ${versions.system_version} · ` : '' }}{{ versions.system_bin }}
            </n-el>
          </n-el>
          <n-el class="v-actions">
            <n-button
              v-if="!systemActive"
              size="tiny"
              type="primary"
              ghost
              :loading="busyKey === '__system__'"
              :disabled="busyKey !== null"
              @click="selectVersion('')"
            >
              {{ $t('选用') }}
            </n-button>
          </n-el>
        </n-el>

        <template v-if="installedEntries.length">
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
                :loading="busyKey === entry.version"
                :disabled="busyKey !== null"
                @click="selectVersion(entry.version)"
              >
                {{ $t('选用') }}
              </n-button>
              <n-button
                v-if="!entry.active"
                size="tiny"
                type="error"
                ghost
                :disabled="busyKey !== null"
                @click="uninstall(entry)"
              >
                {{ $t('删除') }}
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
              <n-el class="v-meta">{{ $t('nginx.org 官方包 · 自动匹配平台') }} {{ versions.platform }}</n-el>
            </n-el>
            <n-el class="v-actions">
              <n-button
                size="tiny"
                type="primary"
                ghost
                :loading="busyKey === `install:${version}`"
                :disabled="busyKey !== null || !versions.download_supported"
                @click="installVersion(version, true)"
              >
                {{ $t('安装并使用') }}
              </n-button>
              <n-button
                size="tiny"
                :disabled="busyKey !== null || !versions.download_supported"
                @click="installVersion(version, false)"
              >
                {{ $t('仅安装') }}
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
            :placeholder="$t('手动输入版本号，例如 1.30.9')"
            @keyup.enter="installCustom"
          />
          <n-button
            size="small"
            type="primary"
            :loading="busyKey === `install:${customVersion.trim()}`"
            :disabled="!versions?.download_supported || busyKey !== null"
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
    :title="$t('nginx 下载源')"
    class="source-modal"
    :bordered="false"
    :style="{ width: '600px', maxWidth: 'calc(100vw - 24px)' }"
    :mask-closable="!sourceSaving"
  >
    <n-el class="src-body">
      <n-el tag="p" class="src-lead">
        {{ $t('填 nginx.org 官方 Ubuntu 包目录地址（如') }} <n-text code>{{ STABLE_BASE }}</n-text>{{ $t('），程序会按当前系统与 CPU 架构从索引里挑选对应的') }}
        <n-text code>{{ $t('nginx_&lt;版本&gt;-1~&lt;codename&gt;_&lt;arch&gt;.deb') }}</n-text>{{ $t('，解包出可执行文件并核对版本后安装到托管目录；按顺序尝试（第一条优先），失败自动换下一个。') }}
      </n-el>
      <n-el tag="p" class="src-lead-sub">
        {{ $t('默认使用官方稳定版目录；主线版可点下方「nginx.org 主线版」添加。官方源较慢时，可添加可访问 nginx.org 的镜像前缀目录（需保持同样的包目录结构与文件名）。') }}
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
              placeholder="https://nginx.org/packages/ubuntu/pool/nginx/n/nginx"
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
            :placeholder="$t('添加下载源 URL（nginx.org 包目录，http/https）')"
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
