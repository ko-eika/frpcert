<script setup lang="ts">
import { onUnmounted } from 'vue'
import { useMessage } from 'naive-ui'
import { errorMessage, http } from '../../api/http'
import type { NginxStatus } from '../../api/types'
import { useNginxStore } from '../../stores/nginx'
import { formatTime } from '../../utils/format'
import InfoTip from '../InfoTip.vue'
import NginxVersionSelect from '../NginxVersionSelect.vue'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const emit = defineEmits<{ openConfig: [] }>()
const message = useMessage()
const {
  loading,
  busyAction,
  status,
  configView,
  httpPortDraft,
  loadStatusSilently,
  refreshAll,
  reloadAfterConfigChange,
} = useNginxStore()

let versionRefreshTimers: number[] = []

async function toggleEnabled(value: boolean) {
  if (busyAction.value || !status.value) return
  busyAction.value = 'enable'
  try {
    const { data } = await http.put<NginxStatus>('/nginx/enabled', { enabled: value })
    status.value = data
    httpPortDraft.value = data.http_port
    message.success(
      value ? t('已启用内置 nginx（HTTP 监听 {0}）', [data.http_listen]) : t('已停用内置 nginx 并停止进程'),
    )
    reloadAfterConfigChange()
  } catch (error) {
    message.error(errorMessage(error, value ? t('启用 nginx 失败') : t('停用 nginx 失败')))
    await loadStatusSilently()
  } finally {
    busyAction.value = ''
    await loadStatusSilently()
  }
}

async function applyConfig() {
  if (busyAction.value) return
  busyAction.value = 'apply'
  try {
    const { data } = await http.post<NginxStatus>('/nginx/apply')
    status.value = data
    message.success(data.last_apply?.message || t('nginx 配置已应用'))
    reloadAfterConfigChange()
  } catch (error) {
    message.error(errorMessage(error, t('应用 nginx 配置失败')))
    await loadStatusSilently()
    reloadAfterConfigChange()
  } finally {
    busyAction.value = ''
  }
}

async function restartNginx() {
  if (busyAction.value) return
  busyAction.value = 'restart'
  try {
    const { data } = await http.post<NginxStatus>('/nginx/restart')
    status.value = data
    message.success(t('已重启 nginx 进程'))
  } catch (error) {
    message.error(errorMessage(error, t('重启 nginx 失败')))
  } finally {
    busyAction.value = ''
    await loadStatusSilently()
  }
}

async function saveHttpPort() {
  if (busyAction.value) return
  const port = httpPortDraft.value
  if (port === null || !Number.isInteger(port)) {
    message.warning(t('请填写 HTTP 监听端口（1024–65535）'))
    return
  }
  if (port < 1024 || port > 65535) {
    message.warning(t('HTTP 监听端口必须在 1024–65535 之间'))
    return
  }
  busyAction.value = 'port'
  try {
    const { data } = await http.put<NginxStatus>('/nginx/http-port', { http_port: port })
    status.value = data
    httpPortDraft.value = data.http_port
    message.success(t('HTTP 监听端口已改为 {0}', [data.http_port]))
    reloadAfterConfigChange()
  } catch (error) {
    message.error(errorMessage(error, t('修改 HTTP 端口失败')))
    await loadStatusSilently()
  } finally {
    busyAction.value = ''
    await loadStatusSilently()
  }
}

function onVersionChanged() {
  // 切换 nginx 版本会重启进程（若当前经内置 nginx 访问，请求可能短暂中断），稍后多次刷新状态
  for (const handle of versionRefreshTimers) window.clearTimeout(handle)
  versionRefreshTimers = [700, 1800, 3500].map((delay) =>
    window.setTimeout(() => {
      void loadStatusSilently()
      reloadAfterConfigChange()
    }, delay),
  )
}

onUnmounted(() => {
  for (const handle of versionRefreshTimers) window.clearTimeout(handle)
  versionRefreshTimers = []
})
</script>

<template>
  <n-card :loading="loading && !status" class="nginx-card">
    <template #header>
      <n-el class="card-head">
        <n-el tag="span" class="card-title">
          {{ $t('内置 Nginx') }}
          <InfoTip
            :text="$t('内置 nginx 为可选项，默认关闭。开启后：① 在下方添加的 HTTP 站点域名，frpc 会把其 https2http 后端改为 127.0.0.1:HTTP端口，TLS 仍由 frpc 终止，nginx 只做 HTTP 路由（不接触证书私钥）；② TCP 端口代理由 nginx 的 stream 模块按 监听地址:端口 转发到内网主机端口。未添加站点的域名仍直连原后端。')"
          />
        </n-el>
        <n-el class="card-head-right">
          <n-tag
            v-if="configView"
            size="small"
            :bordered="false"
            :type="configView.applied ? 'success' : 'warning'"
            :title="
              configView.applied
                ? '磁盘上的 nginx.conf 与当前配置一致'
                : '数据库配置已变更，尚未应用'
            "
          >
            {{ configView.applied ? '配置已应用' : '配置未应用' }}
          </n-tag>
          <n-button
            quaternary
            size="small"
            :title="$t('查看 nginx.conf 预览（只读）')"
            @click="emit('openConfig')"
          >
            nginx.conf
          </n-button>
          <n-text depth="3" class="enable-label">{{ $t('启用内置 Nginx') }}</n-text>
          <n-switch
            :value="status?.enabled ?? false"
            :loading="busyAction === 'enable'"
            :disabled="busyAction !== '' && busyAction !== 'enable'"
            @update:value="(value: boolean | string | number) => toggleEnabled(Boolean(value))"
          />
        </n-el>
      </n-el>
    </template>

    <n-alert
      v-if="status && !status.installed"
      type="warning"
      :bordered="false"
      class="card-alert"
      :title="$t('当前环境未检测到 nginx 可执行文件')"
    >
      {{ $t('可在下方「使用的 Nginx」下拉里从 nginx.org 下载托管版本；或确认运行镜像已安装 nginx 与 libnginx-mod-stream（仓库 Dockerfile 已包含）。未安装时无法启用内置 nginx，域名仍由 frpc 直连后端。') }}
    </n-alert>

    <n-alert
      v-if="status && status.installed && !status.enabled"
      type="info"
      :bordered="false"
      class="card-alert"
    >
      {{ $t('内置 nginx 当前未启用（已有服务继续由 frpc 直连后端）。打开右上角开关即可启用；启用后可在下面配置 HTTP 站点与 TCP 端口代理。') }}
    </n-alert>

    <n-el class="version-row">
      <n-el class="version-info">
        <n-el class="version-title">{{ $t('使用的 Nginx') }}</n-el>
        <n-el class="version-hint">
          {{ $t('默认使用系统自带 nginx；可从 nginx.org 下载其他版本到托管目录并随时切换，切换会重启 nginx。') }}
        </n-el>
      </n-el>
      <NginxVersionSelect @changed="onVersionChanged" />
    </n-el>

    <n-el class="stat-grid">
      <n-el class="stat-item">
        <n-el class="stat-label">{{ $t('运行状态') }}</n-el>
        <n-el class="stat-value">
          <n-tag size="small" :bordered="false" :type="status?.running ? 'success' : 'default'">
            {{ status?.running ? '运行中' : '未运行' }}
          </n-tag>
          <n-text depth="3" class="stat-hint">{{ status?.message || '—' }}</n-text>
        </n-el>
      </n-el>
      <n-el class="stat-item">
        <n-el class="stat-label">{{ $t('版本 / 进程') }}</n-el>
        <n-el class="stat-value mono">
          {{ status?.version || '—' }}
          <n-text v-if="status?.pid" depth="3" class="stat-hint">PID {{ status.pid }}</n-text>
        </n-el>
      </n-el>
      <n-el class="stat-item">
        <n-el class="stat-label">{{ $t('HTTP 监听地址') }}</n-el>
        <n-el class="stat-value mono">{{ status?.http_listen || '—' }}</n-el>
      </n-el>
      <n-el class="stat-item">
        <n-el class="stat-label">{{ $t('重启次数') }}</n-el>
        <n-el class="stat-value mono">{{ status?.restarts ?? 0 }}</n-el>
      </n-el>
      <n-el class="stat-item stat-wide">
        <n-el class="stat-label">{{ $t('可执行文件') }}</n-el>
        <n-el class="stat-value mono" :title="status?.bin">{{ status?.bin || '—' }}</n-el>
      </n-el>
      <n-el class="stat-item stat-wide">
        <n-el class="stat-label">{{ $t('配置文件') }}</n-el>
        <n-el class="stat-value mono" :title="status?.config_path">
          {{ status?.config_path || '—' }}
        </n-el>
      </n-el>
    </n-el>

    <n-alert
      v-if="status?.last_apply"
      :type="status.last_apply.ok ? 'success' : 'error'"
      :bordered="false"
      class="card-alert apply-alert"
      :title="`最近一次应用${status.last_apply.ok ? '成功' : '失败'}（${formatTime(status.last_apply.at)}）`"
    >
      {{ status.last_apply.message }}
    </n-alert>
    <n-alert
      v-if="status?.last_exit"
      type="warning"
      :bordered="false"
      class="card-alert"
      :title="`最近一次进程退出（${formatTime(status.last_exit.at)}）`"
    >
      {{ $t('退出码：') }}{{ status.last_exit.code ?? '未知' }}{{ $t('（守护会在启用状态下按指数退避自动重启）') }}
    </n-alert>

    <n-el class="control-row">
      <n-el class="port-control">
        <n-text class="control-label">{{ $t('HTTP 监听端口（仅绑定 127.0.0.1）') }}</n-text>
        <n-el class="port-inputs">
          <n-input-number
            v-model:value="httpPortDraft"
            :min="1024"
            :max="65535"
            :show-button="false"
            placeholder="18080"
            class="port-input"
          />
          <n-button
            :loading="busyAction === 'port'"
            :disabled="
              busyAction !== '' || httpPortDraft === null || httpPortDraft === status?.http_port
            "
            @click="saveHttpPort"
          >
            {{ $t('保存端口') }}
          </n-button>
        </n-el>
      </n-el>
      <n-el class="control-buttons">
        <n-button
          type="primary"
          :loading="busyAction === 'apply'"
          :disabled="busyAction !== '' || !status?.enabled"
          @click="applyConfig"
        >
          {{ $t('应用配置') }}
        </n-button>
        <n-button
          :loading="busyAction === 'restart'"
          :disabled="busyAction !== '' || !status?.enabled"
          @click="restartNginx"
        >
          {{ $t('重启 Nginx') }}
        </n-button>
        <n-button
          quaternary
          :loading="busyAction === 'refresh'"
          :disabled="busyAction !== '' && busyAction !== 'refresh'"
          @click="refreshAll"
        >
          {{ $t('刷新') }}
        </n-button>
      </n-el>
    </n-el>

    <n-text depth="3" class="hint-line">
      {{ $t('修改 HTTP 端口或启用 / 停用会同时重新生成 frpc.toml；应用配置时先 `nginx -t` 校验，失败自动保留旧配置。') }}
    </n-text>
  </n-card>
</template>

<style scoped>
.nginx-card :deep(.n-card-content) {
  display: flex;
  flex-direction: column;
  gap: 14px;
  min-width: 0;
}

.nginx-card :deep(.n-card-content) > * {
  margin: 0;
}

.card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
  width: 100%;
}

.card-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 15px;
  font-weight: 600;
  line-height: 1.4;
}

.card-head-right {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}

.enable-label {
  font-size: 12.5px;
}

.card-alert {
  margin: 0;
}

.apply-alert :deep(.n-alert-body__content) {
  word-break: break-word;
}

.hint-line {
  display: block;
  margin: 0;
  font-size: 12.5px;
  line-height: 1.6;
}

.stat-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(210px, 1fr));
  gap: 12px;
}

.stat-item {
  display: flex;
  flex-direction: column;
  gap: 6px;
  min-width: 0;
  padding: 12px 14px;
  border: 1px solid var(--n-border-color, var(--fc-border-soft));
  border-radius: 9px;
  background: var(--n-body-color, var(--fc-surface-soft));
}

.stat-wide {
  grid-column: span 2;
}

.stat-label {
  font-size: 12px;
  color: var(--n-text-color-3, var(--fc-text-tertiary));
}

.stat-value {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
  font-size: 13px;
  color: var(--n-text-color-1, var(--fc-text));
  word-break: break-all;
}

.stat-value.mono {
  font-family: var(--n-font-family-mono, ui-monospace, SFMono-Regular, Menlo, Consolas, monospace);
  font-size: 12.5px;
}

.stat-hint {
  font-size: 12px;
}

.control-row {
  display: flex;
  align-items: flex-end;
  justify-content: space-between;
  gap: 16px;
  flex-wrap: wrap;
}

.version-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px 16px;
  flex-wrap: wrap;
  padding: 12px 14px;
  border: 1px solid var(--n-border-color, var(--fc-border-soft));
  border-radius: 10px;
  background: var(--n-body-color, var(--fc-surface-soft));
}

.version-info {
  display: flex;
  flex-direction: column;
  gap: 3px;
  min-width: 0;
  flex: 1;
}

.version-title {
  font-size: 13px;
  font-weight: 600;
  color: var(--n-text-color-1, var(--fc-text));
}

.version-hint {
  font-size: 12px;
  line-height: 1.6;
  color: var(--n-text-color-3, var(--fc-text-tertiary));
}

.port-control {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.control-label {
  font-size: 12.5px;
}

.port-inputs {
  display: flex;
  align-items: center;
  gap: 8px;
}

.port-input {
  width: 150px;
}

.control-buttons {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

@media (max-width: 640px) {
  .stat-wide {
    grid-column: 1 / -1;
  }
}
</style>
