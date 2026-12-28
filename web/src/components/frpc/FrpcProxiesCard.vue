<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useRouter } from 'vue-router'
import { useDialog, useMessage } from 'naive-ui'
import { errorMessage, http } from '../../api/http'
import type { CustomProxyView, ManagedProxyView } from '../../api/types'
import { useFrpcConfig, useFrpcProxies } from '../../stores/frpc'
import InfoTip from '../InfoTip.vue'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const emit = defineEmits<{ changed: [] }>()
const router = useRouter()
const message = useMessage()
const dialog = useDialog()
const { configView, configLoading, configError, loadConfig } = useFrpcConfig()
const { proxies, proxiesLoading } = useFrpcProxies()

// ── 自定义代理 ───────────────────────────────────────────────────

const proxyModalOpen = ref(false)
const proxyEditing = ref<CustomProxyView | null>(null)
const proxyDraft = ref('')
const proxyEnabled = ref(true)
const proxySaving = ref(false)
const proxyError = ref('')
const proxyToggling = ref<number | null>(null)
const proxyDeleting = ref<number | null>(null)

const proxyTemplates = [
  {
    label: 'TCP 端口转发',
    content:
      '[[proxies]]\n' +
      'name = "tcp-example"\n' +
      'type = "tcp"\n' +
      'localIP = "127.0.0.1"\n' +
      'localPort = 8080\n' +
      'remotePort = 18080',
  },
  {
    label: 'UDP 端口转发',
    content:
      '[[proxies]]\n' +
      'name = "udp-example"\n' +
      'type = "udp"\n' +
      'localIP = "127.0.0.1"\n' +
      'localPort = 5353\n' +
      'remotePort = 15353',
  },
  {
    label: 'HTTPS（自有证书）',
    content:
      '[[proxies]]\n' +
      'name = "https-example"\n' +
      'type = "https"\n' +
      'customDomains = ["app.example.com"]\n' +
      '\n' +
      '[proxies.plugin]\n' +
      'type = "https2http"\n' +
      'localAddr = "127.0.0.1:80"\n' +
      'crtPath = "/data/certs/app.example.com/fullchain.pem"\n' +
      'keyPath = "/data/certs/app.example.com/privkey.pem"\n' +
      'hostHeaderRewrite = "127.0.0.1"',
  },
  {
    label: 'TCPMUX',
    content:
      '[[proxies]]\n' +
      'name = "ssh-example"\n' +
      'type = "tcpmux"\n' +
      'multiplexer = "httpconnect"\n' +
      'customDomains = ["ssh.example.com"]\n' +
      'localIP = "127.0.0.1"\n' +
      'localPort = 22',
  },
]

/** frpc.toml 所在目录即数据目录，用于提示证书路径。 */
const dataDirHint = computed(() => {
  const path = configView.value?.path ?? ''
  return path.endsWith('/frpc.toml') ? path.slice(0, -'/frpc.toml'.length) : '/data'
})

async function loadProxies(showSpinner = true) {
  if (showSpinner) proxiesLoading.value = true
  try {
    const { data } = await http.get<CustomProxyView[]>('/frpc/proxies')
    proxies.value = data
  } catch (error) {
    message.error(errorMessage(error, t('加载自定义代理失败')))
  } finally {
    if (showSpinner) proxiesLoading.value = false
  }
}

function openNewProxy() {
  proxyEditing.value = null
  proxyDraft.value = ''
  proxyEnabled.value = true
  proxyError.value = ''
  proxyModalOpen.value = true
}

function openEditProxy(item: CustomProxyView) {
  proxyEditing.value = item
  proxyDraft.value = item.content
  proxyEnabled.value = item.enabled
  proxyError.value = ''
  proxyModalOpen.value = true
}

async function saveProxy() {
  if (proxySaving.value) return
  if (!proxyDraft.value.trim()) {
    message.warning(t('请填写代理配置'))
    return
  }
  proxySaving.value = true
  proxyError.value = ''
  try {
    if (proxyEditing.value) {
      const { data } = await http.put<CustomProxyView[]>(
        `/frpc/proxies/${proxyEditing.value.id}`,
        { content: proxyDraft.value, enabled: proxyEnabled.value },
      )
      proxies.value = data
      message.success(t('已保存自定义代理「{0}」，正在应用', [proxyEditing.value.name]))
    } else {
      const { data } = await http.post<CustomProxyView[]>('/frpc/proxies', {
        content: proxyDraft.value,
        enabled: proxyEnabled.value,
      })
      proxies.value = data
      message.success(t('已新增自定义代理，正在应用'))
    }
    proxyModalOpen.value = false
    emit('changed')
  } catch (error) {
    proxyError.value = errorMessage(error, t('保存自定义代理失败'))
  } finally {
    proxySaving.value = false
  }
}

async function toggleProxy(item: CustomProxyView, enabled: boolean) {
  if (proxyToggling.value !== null) return
  proxyToggling.value = item.id
  try {
    const { data } = await http.put<CustomProxyView[]>(`/frpc/proxies/${item.id}`, {
      enabled,
    })
    proxies.value = data
    message.success(
      enabled
        ? `已启用自定义代理「${item.name}」，正在应用`
        : `已停用自定义代理「${item.name}」，正在应用`,
    )
    emit('changed')
  } catch (error) {
    message.error(errorMessage(error, t('切换启用状态失败')))
  } finally {
    proxyToggling.value = null
  }
}

function removeProxy(item: CustomProxyView) {
  dialog.warning({
    title: '删除自定义代理',
    content: `确定删除「${item.name}」？删除后会重新生成 frpc.toml 并应用。`,
    positiveText: '删除',
    negativeText: '取消',
    onPositiveClick: async () => {
      proxyDeleting.value = item.id
      try {
        const { data } = await http.delete<CustomProxyView[]>(`/frpc/proxies/${item.id}`)
        proxies.value = data
        message.success(t('已删除自定义代理「{0}」，正在应用', [item.name]))
        emit('changed')
      } catch (error) {
        message.error(errorMessage(error, t('删除自定义代理失败')))
      } finally {
        proxyDeleting.value = null
      }
    },
  })
}

// ── 域名管理自动生成的受管代理 ────────────────────────────────────

/** 由「域名管理」自动生成的受管代理（只读；启停与域名记录同步）。 */
const managedProxies = computed<ManagedProxyView[]>(() => configView.value?.managed_proxies ?? [])
const managedToggling = ref<number | null>(null)

function managedStatusLabel(status: ManagedProxyView['status']): string {
  if (status === 'disabled') return '已停用'
  if (status === 'missing_cert') return '证书缺失'
  return ''
}

/** 自动生成代理的启用 / 停用：直接改域名记录的 enabled，并重新应用配置。 */
async function toggleManagedProxy(item: ManagedProxyView, enabled: boolean) {
  if (managedToggling.value !== null) return
  managedToggling.value = item.domain_id
  try {
    await http.put(`/domains/${item.domain_id}/enabled`, { enabled })
    message.success(
      enabled
        ? `已启用「${item.name}」（域名 ${item.domain}），正在应用`
        : `已停用「${item.name}」（域名 ${item.domain}），正在应用`,
    )
    await loadConfig(false)
    emit('changed')
  } catch (error) {
    message.error(errorMessage(error, t('切换域名代理状态失败')))
  } finally {
    managedToggling.value = null
  }
}

async function refreshProxies() {
  await Promise.all([loadConfig(), loadProxies()])
}

function managedProxySummary(item: ManagedProxyView): string {
  const domains = item.custom_domains.join(', ')
  const host = item.host_header_rewrite ? ` · Host 改写 ${item.host_header_rewrite}` : ''
  return `${domains} → ${item.local_addr}${host}`
}

function goDomains() {
  void router.push('/domains')
}

onMounted(() => {
  void loadConfig()
  void loadProxies()
})
</script>

<template>
  <n-card :loading="configLoading && !configView">
    <template #header>
      <n-el tag="span" class="card-title">
        {{ $t('代理配置') }}
        <InfoTip
          :text="$t('写入 frpc.toml 的全部 [[proxies]] 都列在同一张列表里，用「自动生成」「自定义」标签区分：\n· 自动生成：由「域名管理」里启用且证书文件存在的域名生成（https + https2http），代理名、后端地址、SAN、Host 改写与证书请到「域名管理」维护；这里的启用 / 停用会同步修改域名记录。\n· 自定义：用于 TCP / UDP 端口映射、tcpmux、使用自有证书的 https2http、stcp / xtcp 等，可新增 / 编辑 / 启停 / 删除。\n每次变更会重新生成 frpc.toml：仅代理变化时用 frpc reload 热重载（不中断连接），通用配置或证书变化时重启 frpc；也可以在右上角 frpc.toml 弹窗里编辑并解析。')"
        />
      </n-el>
    </template>
    <template #header-extra>
      <n-el class="card-actions">
        <n-button
          quaternary
          size="small"
          :loading="configLoading || proxiesLoading"
          @click="refreshProxies"
        >
          {{ $t('刷新') }}
        </n-button>
        <n-button size="small" @click="goDomains">{{ $t('去域名管理') }}</n-button>
        <n-button size="small" type="primary" @click="openNewProxy()">{{ $t('新增自定义代理') }}</n-button>
      </n-el>
    </template>

    <n-alert
      v-if="configError"
      type="error"
      :bordered="false"
      class="cfg-modal-note"
      :title="configError"
    />

    <n-el v-if="!managedProxies.length && !proxies.length" class="proxy-empty">
      {{ $t('还没有代理。到「域名管理」添加域名并配置好证书后会自动生成 HTTPS 代理；点右上角「新增自定义代理」可录入 TCP / UDP / tcpmux 等完整') }} <n-text code>[[proxies]]</n-text> {{ $t('块。') }}
    </n-el>
    <n-el v-else class="proxy-list">
      <n-el
        v-for="item in managedProxies"
        :key="`managed-${item.domain_id}`"
        class="proxy-row"
        :class="{ disabled: !item.in_config }"
      >
        <n-el class="proxy-main">
          <n-el class="proxy-title">
            <n-text code>{{ item.name }}</n-text>
            <n-tag size="tiny" type="info" :bordered="false">{{ $t('自动生成') }}</n-tag>
            <n-tag size="tiny" :bordered="false">https</n-tag>
            <n-tag size="tiny" :bordered="false">https2http</n-tag>
            <n-tag v-if="!item.in_config" size="tiny" type="warning" :bordered="false">
              {{ managedStatusLabel(item.status) || '未写入配置' }}
              <template v-if="managedStatusLabel(item.status)"> {{ $t('· 未写入配置') }}</template>
            </n-tag>
          </n-el>
          <n-el class="proxy-sub" :title="managedProxySummary(item)">
            {{ managedProxySummary(item) }}
          </n-el>
        </n-el>
        <n-el class="proxy-actions">
          <n-button
            quaternary
            size="tiny"
            class="proxy-toggle-btn"
            :type="item.enabled ? 'default' : 'primary'"
            :loading="managedToggling === item.domain_id"
            :disabled="managedToggling !== null"
            @click="toggleManagedProxy(item, !item.enabled)"
          >
            {{ item.enabled ? '停用' : '启用' }}
          </n-button>
          <n-button quaternary size="tiny" @click="goDomains">{{ $t('编辑') }}</n-button>
        </n-el>
      </n-el>

      <n-el
        v-for="item in proxies"
        :key="item.id"
        class="proxy-row"
        :class="{ disabled: !item.enabled }"
      >
        <n-el class="proxy-main">
          <n-el class="proxy-title">
            <n-text code>{{ item.name }}</n-text>
            <n-tag size="tiny" type="warning" :bordered="false">{{ $t('自定义') }}</n-tag>
            <n-tag size="tiny" :bordered="false">{{ item.proxy_type }}</n-tag>
            <n-tag v-if="!item.enabled" size="tiny" type="warning" :bordered="false">
              {{ $t('已停用') }}
            </n-tag>
          </n-el>
          <n-el class="proxy-sub" :title="item.summary">{{ item.summary }}</n-el>
        </n-el>
        <n-el class="proxy-actions">
          <n-button
            quaternary
            size="tiny"
            class="proxy-toggle-btn"
            :type="item.enabled ? 'default' : 'primary'"
            :loading="proxyToggling === item.id"
            :disabled="proxyToggling !== null || proxyDeleting === item.id"
            @click="toggleProxy(item, !item.enabled)"
          >
            {{ item.enabled ? '停用' : '启用' }}
          </n-button>
          <n-button
            quaternary
            size="tiny"
            :disabled="proxyDeleting === item.id"
            @click="openEditProxy(item)"
          >
            {{ $t('编辑') }}
          </n-button>
          <n-button
            quaternary
            size="tiny"
            type="error"
            :loading="proxyDeleting === item.id"
            :disabled="proxyToggling !== null"
            @click="removeProxy(item)"
          >
            {{ $t('删除') }}
          </n-button>
        </n-el>
      </n-el>
    </n-el>
  </n-card>

  <n-modal
    v-model:show="proxyModalOpen"
    preset="card"
    class="proxy-modal"
    :style="{ width: '880px', maxWidth: '94vw' }"
    :bordered="false"
  >
    <template #header>
      <n-el tag="span" class="card-title">
        {{ proxyEditing ? `编辑自定义代理 · ${proxyEditing.name}` : '新增自定义代理' }}
        <InfoTip
          :text="`保存一个 [[proxies]] 块（也可只写字段，保存时会自动补全块头）。&#10;名称不能是 web-数字；customDomains 不能与「域名管理」中的域名重复；remotePort 在 tcp / udp 中不能重复。&#10;FrpCert 签发的证书位于 ${dataDirHint}/certs/<域名>/fullchain.pem 与 privkey.pem；自定义代理使用自有证书时 FrpCert 不负责签发和续期。&#10;保存后会校验 TOML 与冲突，再重新生成配置并应用（先执行 frpc verify）。`"
        />
      </n-el>
    </template>
    <n-el class="proxy-template-row">
      <n-el tag="span" class="proxy-template-label">{{ $t('快速模板') }}</n-el>
      <n-button
        v-for="tpl in proxyTemplates"
        :key="tpl.label"
        size="tiny"
        secondary
        @click="proxyDraft = tpl.content"
      >
        {{ tpl.label }}
      </n-button>
    </n-el>
    <n-alert
      v-if="proxyError"
      type="error"
      :bordered="false"
      class="cfg-modal-note"
      :title="proxyError"
    />
    <n-input
      v-model:value="proxyDraft"
      type="textarea"
      class="config-editor"
      :autosize="{ minRows: 12, maxRows: 22 }"
      :input-props="{ spellcheck: false }"
      placeholder="[[proxies]]
name = &quot;example&quot;
type = &quot;tcp&quot;
localIP = &quot;127.0.0.1&quot;
localPort = 8080
remotePort = 18080"
    />
    <n-el class="option-row compact proxy-enabled-row">
      <n-el class="option-main">
        <n-el class="option-title">
          {{ $t('启用该代理') }}
          <InfoTip :text="$t('停用后不会写入 frpc.toml，但配置会保留，可随时再启用。')" />
        </n-el>
      </n-el>
      <n-switch v-model:value="proxyEnabled" />
    </n-el>
    <template #footer>
      <n-el class="modal-footer">
        <n-el class="modal-foot-actions">
          <n-button :disabled="proxySaving" @click="proxyModalOpen = false">{{ $t('取消') }}</n-button>
          <n-button
            type="primary"
            :loading="proxySaving"
            :disabled="proxySaving"
            @click="saveProxy"
          >
            {{ $t('保存并应用') }}
          </n-button>
        </n-el>
      </n-el>
    </template>
  </n-modal>
</template>

<style scoped>
.card-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  justify-content: flex-end;
}

.cfg-modal-note {
  margin-bottom: 10px;
  text-align: left;
}

.config-editor {
  margin-top: 2px;
}

.config-editor :deep(.n-input__textarea-el) {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12.5px;
  line-height: 1.65;
  color: var(--fc-text);
  background: var(--fc-surface-soft);
}

.option-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 20px;
  padding: 12px 14px;
  border: 1px solid var(--fc-border-soft);
  border-radius: 9px;
  background: var(--fc-surface-soft);
  margin-top: 4px;
}

.option-row.compact {
  align-items: flex-start;
  margin-top: 0;
  padding: 12px 14px;
  height: 100%;
}

.option-main {
  min-width: 0;
  flex: 1;
}

.option-title {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  font-size: 13px;
  font-weight: 500;
  color: var(--fc-text);
  line-height: 1.5;
}

.modal-footer {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 16px;
  flex-wrap: wrap;
}

.modal-foot-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}

.proxy-empty {
  padding: 18px 12px;
  border: 1px dashed var(--fc-border);
  border-radius: 8px;
  font-size: 12.5px;
  line-height: 1.7;
  color: var(--fc-text-tertiary);
  text-align: center;
  background: var(--fc-surface-soft);
}

.proxy-toggle-btn {
  min-width: 46px;
}

.proxy-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.proxy-row {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px 12px;
  border: 1px solid var(--fc-border-soft);
  border-radius: 8px;
  background: var(--fc-surface);
  transition: background-color 0.15s ease;
}

.proxy-row.disabled {
  background: var(--fc-surface-soft);
}

.proxy-row.disabled .proxy-main {
  opacity: 0.65;
}

.proxy-main {
  flex: 1;
  min-width: 0;
}

.proxy-title {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
}

.proxy-title code {
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 13px;
  font-weight: 600;
  color: var(--fc-text);
}

.proxy-sub {
  margin-top: 3px;
  overflow: hidden;
  font-size: 12px;
  line-height: 1.5;
  color: var(--fc-text-secondary);
  text-overflow: ellipsis;
  white-space: nowrap;
}

.proxy-actions {
  display: flex;
  align-items: center;
  gap: 2px;
  flex-shrink: 0;
}

.proxy-template-row {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  margin-bottom: 10px;
}

.proxy-template-label {
  font-size: 12px;
  color: var(--fc-text-tertiary);
}

.proxy-enabled-row {
  margin-top: 10px;
}

@media (max-width: 720px) {
  .proxy-row {
    align-items: flex-start;
    flex-wrap: wrap;
  }

  .proxy-actions {
    width: 100%;
    justify-content: flex-end;
  }
}
</style>
