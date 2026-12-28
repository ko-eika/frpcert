<script setup lang="ts">
import { computed, reactive, ref } from 'vue'
import { useDialog, useMessage } from 'naive-ui'
import { errorMessage, http } from '../../api/http'
import type { NginxStreamPayload, NginxStreamView } from '../../api/types'
import { useNginxStore } from '../../stores/nginx'
import InfoTip from '../InfoTip.vue'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const message = useMessage()
const dialog = useDialog()
const { busyAction, status, streams, reloadAfterConfigChange, loadStatusSilently } =
  useNginxStore()

const streamModalOpen = ref(false)
const streamForm = reactive<{
  id: number | null
  name: string
  enabled: boolean
  listen_addr: string
  listen_port: number | null
  upstream: string
}>({
  id: null,
  name: '',
  enabled: true,
  listen_addr: '127.0.0.1',
  listen_port: null,
  upstream: '',
})

const listenAddrOptions = [
  { label: '127.0.0.1（仅本机；由 frpc 转发访问）', value: '127.0.0.1' },
  { label: '0.0.0.0（所有网卡；局域网 / 公网直连）', value: '0.0.0.0' },
]

const streamModalTitle = computed(() =>
  streamForm.id === null ? '新增 TCP 端口代理' : '编辑 TCP 端口代理',
)

function openCreateStream() {
  streamForm.id = null
  streamForm.name = ''
  streamForm.enabled = true
  streamForm.listen_addr = '127.0.0.1'
  streamForm.listen_port = null
  streamForm.upstream = ''
  streamModalOpen.value = true
}

function openEditStream(stream: NginxStreamView) {
  streamForm.id = stream.id
  streamForm.name = stream.name
  streamForm.enabled = stream.enabled
  streamForm.listen_addr = stream.listen_addr
  streamForm.listen_port = stream.listen_port
  streamForm.upstream = stream.upstream
  streamModalOpen.value = true
}

async function submitStream() {
  if (busyAction.value === 'stream-save') return
  const port = streamForm.listen_port
  if (port === null || !Number.isInteger(port) || port < 1 || port > 65535) {
    message.warning(t('请填写监听端口（1–65535）'))
    return
  }
  const upstream = streamForm.upstream.trim()
  if (!upstream) {
    message.warning(t('请填写后端地址（host:port，例如 192.168.1.5:3389）'))
    return
  }
  const payload: NginxStreamPayload = {
    name: streamForm.name.trim(),
    enabled: streamForm.enabled,
    listen_addr: streamForm.listen_addr,
    listen_port: port,
    upstream,
  }
  busyAction.value = 'stream-save'
  try {
    if (streamForm.id === null) {
      await http.post<NginxStreamView>('/nginx/streams', payload)
      message.success(t('已新增 TCP 代理 {0}:{1} → {2}', [payload.listen_addr, port, upstream]))
    } else {
      await http.put<NginxStreamView>(`/nginx/streams/${streamForm.id}`, payload)
      message.success(t('已保存 TCP 代理'))
    }
    streamModalOpen.value = false
    const { data } = await http.get<NginxStreamView[]>('/nginx/streams')
    streams.value = data
    reloadAfterConfigChange()
  } catch (error) {
    message.error(errorMessage(error, t('保存 TCP 代理失败')))
  } finally {
    busyAction.value = ''
    await loadStatusSilently()
  }
}

async function toggleStream(stream: NginxStreamView, value: boolean) {
  if (busyAction.value) return
  busyAction.value = `stream-toggle-${stream.id}`
  try {
    const { data } = await http.put<NginxStreamView>(`/nginx/streams/${stream.id}/enabled`, {
      enabled: value,
    })
    streams.value = streams.value.map((item) => (item.id === data.id ? data : item))
    message.success(t('{0} TCP 代理 {1}', [value ? '已启用' : '已停用', stream.name || `#${stream.id}`]))
    reloadAfterConfigChange()
  } catch (error) {
    message.error(errorMessage(error, t('切换 TCP 代理状态失败')))
  } finally {
    busyAction.value = ''
    await loadStatusSilently()
  }
}

function confirmDeleteStream(stream: NginxStreamView) {
  const label = stream.name || `#${stream.id}`
  dialog.warning({
    title: '删除 TCP 端口代理',
    content: `确定删除 TCP 代理「${label}」（${stream.listen_addr}:${stream.listen_port} → ${stream.upstream}）？`,
    positiveText: '删除',
    negativeText: '取消',
    onPositiveClick: async () => {
      busyAction.value = `stream-delete-${stream.id}`
      try {
        await http.delete(`/nginx/streams/${stream.id}`)
        streams.value = streams.value.filter((item) => item.id !== stream.id)
        message.success(t('已删除 TCP 代理 {0}', [label]))
        reloadAfterConfigChange()
      } catch (error) {
        message.error(errorMessage(error, t('删除 TCP 代理失败')))
      } finally {
        busyAction.value = ''
        await loadStatusSilently()
      }
    },
  })
}
</script>

<template>
  <n-card class="nginx-card">
    <template #header>
      <n-el class="card-head">
        <n-el tag="span" class="card-title">
          {{ $t('TCP 端口代理（stream）') }}
          <InfoTip
            :text="$t('直接把一个端口的 TCP 流量转发到内网主机端口（如 0.0.0.0:8443 → 192.168.1.5:3389 远程桌面）。监听 0.0.0.0 会暴露在所有网卡上（需自行注意防火墙 / 安全组与 frpc 的 tcp 代理配合）；监听 127.0.0.1 只能由本机进程（例如 frpc 的自定义 tcp 代理）访问。系统 apt 版需要 nginx stream 动态模块（镜像已安装 libnginx-mod-stream）；从 nginx.org 下载的官方版本内建 stream 模块。')"
          />
        </n-el>
        <n-button
          type="primary"
          size="small"
          :disabled="busyAction !== '' || !status?.enabled"
          @click="openCreateStream"
        >
          {{ $t('新增 TCP 代理') }}
        </n-button>
      </n-el>
    </template>

    <n-alert v-if="!status?.enabled" type="info" :bordered="false" class="card-alert">
      {{ $t('启用内置 nginx 后才能新增 TCP 端口代理。') }}
    </n-alert>
    <n-el v-if="streams.length === 0" class="empty-hint">
      <n-text depth="3">
        {{ $t('还没有 TCP 端口代理。例如：监听 0.0.0.0:8443 → 192.168.1.5:3389（对应 frpc 自定义代理 evo.sni 的 127.0.0.1:8443）。同一端口在 0.0.0.0 与 127.0.0.1 之间会视为冲突。') }}
      </n-text>
    </n-el>
    <n-el v-else class="stream-list">
      <n-el
        v-for="stream in streams"
        :key="stream.id"
        class="stream-item"
        :class="{ 'is-disabled': !stream.enabled }"
      >
        <n-el class="stream-main">
          <n-text strong class="stream-name">{{ stream.name || `TCP #${stream.id}` }}</n-text>
          <n-text code class="stream-endpoint">{{ stream.listen_addr }}:{{ stream.listen_port }}</n-text>
          <n-el tag="span" class="route-arrow">→</n-el>
          <n-text code class="stream-endpoint">{{ stream.upstream }}</n-text>
        </n-el>
        <n-el class="stream-actions">
          <n-switch
            size="small"
            :value="stream.enabled"
            :loading="busyAction === `stream-toggle-${stream.id}`"
            :disabled="busyAction !== '' && busyAction !== `stream-toggle-${stream.id}`"
            @update:value="
              (value: boolean | string | number) => toggleStream(stream, Boolean(value))
            "
          />
          <n-button
            size="small"
            :disabled="busyAction !== '' || !status?.enabled"
            @click="openEditStream(stream)"
          >
            {{ $t('编辑') }}
          </n-button>
          <n-button
            size="small"
            type="error"
            ghost
            :loading="busyAction === `stream-delete-${stream.id}`"
            :disabled="busyAction !== '' && busyAction !== `stream-delete-${stream.id}`"
            @click="confirmDeleteStream(stream)"
          >
            {{ $t('删除') }}
          </n-button>
        </n-el>
      </n-el>
    </n-el>
  </n-card>

  <!-- TCP 代理编辑弹窗 -->
  <n-modal
    v-model:show="streamModalOpen"
    preset="card"
    :style="{ width: '620px', maxWidth: '94vw' }"
    :bordered="false"
    :title="streamModalTitle"
  >
    <n-el class="modal-body">
      <n-form label-placement="top" :show-feedback="false" class="modal-form">
        <n-el class="modal-grid">
          <n-form-item :label="$t('名称（可选）')">
            <n-input
              v-model:value="streamForm.name"
              :placeholder="$t('例如 rdp / vnc')"
              :disabled="busyAction === 'stream-save'"
            />
          </n-form-item>
          <n-form-item :label="$t('启用')">
            <n-switch v-model:value="streamForm.enabled" />
          </n-form-item>
          <n-form-item :label="$t('监听地址')">
            <n-select
              v-model:value="streamForm.listen_addr"
              :options="listenAddrOptions"
              :disabled="busyAction === 'stream-save'"
            />
          </n-form-item>
          <n-form-item :label="$t('监听端口')">
            <n-input-number
              v-model:value="streamForm.listen_port"
              :min="1"
              :max="65535"
              :show-button="false"
              placeholder="8443"
              style="width: 100%"
              :disabled="busyAction === 'stream-save'"
            />
          </n-form-item>
          <n-form-item :label="$t('后端地址（host:port）')" class="modal-span">
            <n-input
              v-model:value="streamForm.upstream"
              :placeholder="$t('例如 192.168.1.5:3389')"
              :disabled="busyAction === 'stream-save'"
            />
          </n-form-item>
        </n-el>
      </n-form>
      <n-text depth="3" class="hint-line">
        {{ $t('监听 0.0.0.0 会暴露在所有网卡（注意防火墙与云安全组）；监听 127.0.0.1 仅本机可访问（适合配合 frpc 自定义 tcp 代理转发）。端口不能与面板端口、frpc 管理端口、HTTP 端口或已启用的其他 TCP 代理冲突。') }}
      </n-text>
    </n-el>

    <template #footer>
      <n-el class="modal-footer">
        <n-text depth="3" class="modal-hint">
          {{ $t('保存后会立即校验并应用 nginx 配置；失败会回滚，不保存本次修改。') }}
        </n-text>
        <n-el class="modal-foot-actions">
          <n-button :disabled="busyAction === 'stream-save'" @click="streamModalOpen = false">
            {{ $t('取消') }}
          </n-button>
          <n-button type="primary" :loading="busyAction === 'stream-save'" @click="submitStream">
            {{ $t('保存并应用') }}
          </n-button>
        </n-el>
      </n-el>
    </template>
  </n-modal>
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

.card-alert {
  margin: 0;
}

.empty-hint {
  padding: 2px;
  font-size: 13px;
  line-height: 1.7;
}

.stream-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.stream-item {
  display: flex;
  flex-direction: row;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  flex-wrap: wrap;
  padding: 12px 14px;
  border: 1px solid var(--n-border-color, var(--fc-border-soft));
  border-radius: 10px;
  background: var(--n-body-color, var(--fc-surface-soft));
}

.stream-item.is-disabled {
  opacity: 0.62;
}

.stream-main {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
}

.stream-name {
  font-size: 14px;
}

.stream-endpoint {
  font-size: 12.5px;
  word-break: break-all;
}

.route-arrow {
  color: var(--n-text-color-3, var(--fc-text-tertiary));
  font-size: 12.5px;
}

.stream-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.modal-body {
  display: flex;
  flex-direction: column;
  gap: 12px;
  min-width: 0;
}

.modal-form :deep(.n-form-item-label) {
  padding-bottom: 4px;
  font-size: 12.5px;
}

.modal-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  gap: 12px 16px;
  align-items: start;
}

.modal-span {
  grid-column: 1 / -1;
}

.hint-line {
  display: block;
  margin: 0;
  font-size: 12.5px;
  line-height: 1.6;
}

.modal-footer {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.modal-hint {
  font-size: 12px;
}

.modal-foot-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-left: auto;
}

@media (max-width: 640px) {
  .modal-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
