<script setup lang="ts">
import { computed, reactive, ref } from 'vue'
import { useDialog, useMessage } from 'naive-ui'
import { errorMessage, http } from '../../api/http'
import type { NginxRoute, NginxSitePayload, NginxSiteView } from '../../api/types'
import { useNginxStore } from '../../stores/nginx'
import InfoTip from '../InfoTip.vue'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

interface EditableRoute {
  path: string
  upstream: string
  strip_prefix: boolean
  websocket: boolean
  host_header: string
}

const message = useMessage()
const dialog = useDialog()
const { busyAction, status, sites, domains, reloadAfterConfigChange, loadStatusSilently } =
  useNginxStore()

const siteModalOpen = ref(false)
const siteForm = reactive<{
  id: number | null
  domain: string
  enabled: boolean
  routes: EditableRoute[]
}>({
  id: null,
  domain: '',
  enabled: true,
  routes: [],
})

const domainOptions = computed(() =>
  domains.value
    .filter(
      (domain) =>
        !sites.value.some((site) => site.domain === domain.domain && site.id !== siteForm.id),
    )
    .map((domain) => ({
      label: `${domain.domain}（默认后端 ${domain.local_addr}）`,
      value: domain.domain,
    })),
)

const siteModalTitle = computed(() =>
  siteForm.id === null ? '新增 HTTP 站点' : '编辑 HTTP 站点',
)

function emptyRoute(): EditableRoute {
  return { path: '', upstream: '', strip_prefix: false, websocket: true, host_header: '' }
}

function toEditableRoute(route: NginxRoute): EditableRoute {
  return {
    path: route.path ?? '',
    upstream: route.upstream ?? '',
    strip_prefix: Boolean(route.strip_prefix),
    websocket: route.websocket !== false,
    host_header: route.host_header ?? '',
  }
}

function openCreateSite() {
  siteForm.id = null
  siteForm.domain = ''
  siteForm.enabled = true
  siteForm.routes = [
    {
      path: '/',
      upstream: 'http://127.0.0.1:80',
      strip_prefix: false,
      websocket: true,
      host_header: '',
    },
  ]
  siteModalOpen.value = true
}

function openEditSite(site: NginxSiteView) {
  siteForm.id = site.id
  siteForm.domain = site.domain
  siteForm.enabled = site.enabled
  siteForm.routes = site.routes.map(toEditableRoute)
  siteModalOpen.value = true
}

function addRouteRow() {
  siteForm.routes.push(emptyRoute())
}

function removeRouteRow(index: number) {
  siteForm.routes.splice(index, 1)
}

async function submitSite() {
  if (busyAction.value === 'site-save') return
  const domain = siteForm.domain.trim()
  if (!domain) {
    message.warning(t('请选择站点域名（必须是「域名管理」里已有的域名）'))
    return
  }
  if (siteForm.routes.length === 0) {
    message.warning(t('至少需要配置一条路径路由'))
    return
  }
  const routes: NginxRoute[] = []
  for (const [index, route] of siteForm.routes.entries()) {
    const path = route.path.trim()
    const upstream = route.upstream.trim()
    const hostHeader = route.host_header.trim()
    if (!path.startsWith('/')) {
      message.warning(t('第 {0} 条路由的路径必须以 / 开头（例如 / 或 /music）', [index + 1]))
      return
    }
    if (!/^https?:\/\//i.test(upstream)) {
      message.warning(t('第 {0} 条路由的后端地址必须以 http:// 或 https:// 开头', [index + 1]))
      return
    }
    routes.push({
      path,
      upstream,
      strip_prefix: route.strip_prefix,
      websocket: route.websocket,
      host_header: hostHeader,
    })
  }
  const payload: NginxSitePayload = { domain, enabled: siteForm.enabled, routes }
  busyAction.value = 'site-save'
  try {
    if (siteForm.id === null) {
      await http.post<NginxSiteView>('/nginx/sites', payload)
      message.success(t('已新增站点 {0}（{1} 条路径）', [domain, routes.length]))
    } else {
      await http.put<NginxSiteView>(`/nginx/sites/${siteForm.id}`, payload)
      message.success(t('已保存站点 {0}', [domain]))
    }
    siteModalOpen.value = false
    const { data } = await http.get<NginxSiteView[]>('/nginx/sites')
    sites.value = data
    reloadAfterConfigChange()
  } catch (error) {
    message.error(errorMessage(error, t('保存站点失败')))
  } finally {
    busyAction.value = ''
    await loadStatusSilently()
  }
}

async function toggleSite(site: NginxSiteView, value: boolean) {
  if (busyAction.value) return
  busyAction.value = `site-toggle-${site.id}`
  try {
    const { data } = await http.put<NginxSiteView>(`/nginx/sites/${site.id}/enabled`, {
      enabled: value,
    })
    sites.value = sites.value.map((item) => (item.id === data.id ? data : item))
    message.success(t('{0}站点 {1}', [value ? '已启用' : '已停用', site.domain]))
    reloadAfterConfigChange()
  } catch (error) {
    message.error(errorMessage(error, t('切换站点状态失败')))
  } finally {
    busyAction.value = ''
    await loadStatusSilently()
  }
}

function confirmDeleteSite(site: NginxSiteView) {
  dialog.warning({
    title: '删除 HTTP 站点',
    content: `确定删除站点「${site.domain}」及其 ${site.routes.length} 条路径路由？删除后该域名会恢复为 frpc 直连原后端。`,
    positiveText: '删除',
    negativeText: '取消',
    onPositiveClick: async () => {
      busyAction.value = `site-delete-${site.id}`
      try {
        await http.delete(`/nginx/sites/${site.id}`)
        sites.value = sites.value.filter((item) => item.id !== site.id)
        message.success(t('已删除站点 {0}', [site.domain]))
        reloadAfterConfigChange()
      } catch (error) {
        message.error(errorMessage(error, t('删除站点失败')))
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
          {{ $t('HTTP 站点（按域名与路径反代）') }}
          <InfoTip
            :text="$t('站点域名必须已在「域名管理」中添加（这样才有证书与 frpc 入口）。每个路径前缀转发到一个后端：路径 / 表示该域名下所有请求；非根路径 /music 会同时生成精确匹配与 /music/ 前缀匹配。示例：app.koeika.cn 的 / → http://127.0.0.1:80，/music → http://192.168.1.20:4533（去掉前缀并转发 WebSocket）。')"
          />
        </n-el>
        <n-button
          type="primary"
          size="small"
          :disabled="busyAction !== '' || !status?.enabled"
          @click="openCreateSite"
        >
          {{ $t('新增站点') }}
        </n-button>
      </n-el>
    </template>

    <n-alert v-if="!status?.enabled" type="info" :bordered="false" class="card-alert">
      {{ $t('启用内置 nginx 后才能新增站点；现在只能查看已有配置。') }}
    </n-alert>
    <n-el v-if="sites.length === 0" class="empty-hint">
      <n-text depth="3">
        {{ $t('还没有 HTTP 站点。启用内置 nginx 后点击「新增站点」：例如域名选择 app.koeika.cn，路径 / 转发到 http://127.0.0.1:80，再按需添加 /music、/photos 等路径到局域网内其他服务。') }}
      </n-text>
    </n-el>
    <n-el v-else class="site-list">
      <n-el
        v-for="site in sites"
        :key="site.id"
        class="site-item"
        :class="{ 'is-disabled': !site.enabled }"
      >
        <n-el class="site-head">
          <n-el class="site-title">
            <n-text strong class="site-domain">{{ site.domain }}</n-text>
            <n-tag size="small" :bordered="false" :type="site.enabled ? 'success' : 'default'">
              {{ site.enabled ? '启用' : '停用' }}
            </n-tag>
            <n-tag
              v-if="site.enabled && status?.enabled"
              size="small"
              :bordered="false"
              type="info"
            >
              frpc → 127.0.0.1:{{ status?.http_port }}
            </n-tag>
          </n-el>
          <n-el class="site-actions">
            <n-switch
              size="small"
              :value="site.enabled"
              :loading="busyAction === `site-toggle-${site.id}`"
              :disabled="busyAction !== '' && busyAction !== `site-toggle-${site.id}`"
              @update:value="
                (value: boolean | string | number) => toggleSite(site, Boolean(value))
              "
            />
            <n-button
              size="small"
              :disabled="busyAction !== '' || !status?.enabled"
              @click="openEditSite(site)"
            >
              {{ $t('编辑') }}
            </n-button>
            <n-button
              size="small"
              type="error"
              ghost
              :loading="busyAction === `site-delete-${site.id}`"
              :disabled="busyAction !== '' && busyAction !== `site-delete-${site.id}`"
              @click="confirmDeleteSite(site)"
            >
              {{ $t('删除') }}
            </n-button>
          </n-el>
        </n-el>
        <n-el class="route-list">
          <n-el v-for="(route, index) in site.routes" :key="index" class="route-row">
            <n-text code class="route-path">{{ route.path }}</n-text>
            <n-el tag="span" class="route-arrow">→</n-el>
            <n-text code class="route-upstream">{{ route.upstream }}</n-text>
            <n-el class="route-tags">
              <n-tag v-if="route.strip_prefix" size="small" :bordered="false" type="warning">
                {{ $t('去前缀') }}
              </n-tag>
              <n-tag
                size="small"
                :bordered="false"
                :type="route.websocket !== false ? 'success' : 'default'"
              >
                {{ route.websocket !== false ? 'WebSocket' : '无 WebSocket' }}
              </n-tag>
              <n-tag v-if="route.host_header" size="small" :bordered="false">
                Host: {{ route.host_header }}
              </n-tag>
            </n-el>
          </n-el>
        </n-el>
      </n-el>
    </n-el>
  </n-card>

  <!-- 站点编辑弹窗 -->
  <n-modal
    v-model:show="siteModalOpen"
    preset="card"
    :style="{ width: '880px', maxWidth: '94vw' }"
    :bordered="false"
    :title="siteModalTitle"
  >
    <n-el class="modal-body">
      <n-form label-placement="top" :show-feedback="false" class="modal-form">
        <n-el class="modal-grid">
          <n-form-item :label="$t('站点域名')">
            <n-select
              v-model:value="siteForm.domain"
              :options="domainOptions"
              filterable
              :placeholder="$t('选择「域名管理」里已有的域名')"
            />
          </n-form-item>
          <n-form-item :label="$t('启用站点')">
            <n-switch v-model:value="siteForm.enabled" />
          </n-form-item>
        </n-el>
      </n-form>
      <n-text depth="3" class="hint-line">
        {{ $t('该域名在启用内置 nginx 且此站点启用时，frpc 会将其 https2http 后端改为 127.0.0.1:') }}{{
          status?.http_port ?? 18080
        }}{{ $t('；路径匹配顺序由 nginx 按最长前缀决定（/ 兜底）。') }}
      </n-text>

      <n-el class="route-editor-head">
        <n-text strong>{{ $t('路径路由（') }}{{ siteForm.routes.length }}）</n-text>
        <n-button size="small" :disabled="siteForm.routes.length >= 64" @click="addRouteRow">
          {{ $t('添加路径') }}
        </n-button>
      </n-el>
      <n-el v-if="siteForm.routes.length === 0" class="empty-hint">
        <n-text depth="3">{{ $t('至少添加一条路径路由，例如路径 / 转发到 http://127.0.0.1:80。') }}</n-text>
      </n-el>
      <n-el class="route-editor-list">
        <n-el v-for="(route, index) in siteForm.routes" :key="index" class="route-editor-item">
          <n-el class="route-editor-line">
            <n-input
              v-model:value="route.path"
              :placeholder="$t('/ 或 /music')"
              class="route-input-path"
              :disabled="busyAction === 'site-save'"
            />
            <n-el tag="span" class="route-arrow">→</n-el>
            <n-input
              v-model:value="route.upstream"
              :placeholder="$t('http://127.0.0.1:8080 或 https://host:port')"
              class="route-input-upstream"
              :disabled="busyAction === 'site-save'"
            />
            <n-button
              size="small"
              type="error"
              ghost
              :disabled="busyAction === 'site-save'"
              @click="removeRouteRow(index)"
            >
              {{ $t('删除') }}
            </n-button>
          </n-el>
          <n-el class="route-editor-flags">
            <n-checkbox v-model:checked="route.strip_prefix" :disabled="busyAction === 'site-save'">
              {{ $t('去掉路径前缀（/music/a → 后端收到 /a）') }}
            </n-checkbox>
            <n-checkbox v-model:checked="route.websocket" :disabled="busyAction === 'site-save'">
              {{ $t('转发 WebSocket') }}
            </n-checkbox>
            <n-input
              v-model:value="route.host_header"
              :placeholder="$t('Host 头覆写（可选，留空原样传递）')"
              size="small"
              class="route-input-host"
              :disabled="busyAction === 'site-save'"
            />
          </n-el>
        </n-el>
      </n-el>
    </n-el>

    <template #footer>
      <n-el class="modal-footer">
        <n-text depth="3" class="modal-hint">
          {{ $t('保存后会立即校验并应用 nginx 配置；失败会回滚，不保存本次修改。') }}
        </n-text>
        <n-el class="modal-foot-actions">
          <n-button :disabled="busyAction === 'site-save'" @click="siteModalOpen = false">
            {{ $t('取消') }}
          </n-button>
          <n-button type="primary" :loading="busyAction === 'site-save'" @click="submitSite">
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

.hint-line {
  display: block;
  margin: 0;
  font-size: 12.5px;
  line-height: 1.6;
}

.empty-hint {
  padding: 2px;
  font-size: 13px;
  line-height: 1.7;
}

.site-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.site-item {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 12px 14px;
  border: 1px solid var(--n-border-color, var(--fc-border-soft));
  border-radius: 10px;
  background: var(--n-body-color, var(--fc-surface-soft));
}

.site-item.is-disabled {
  opacity: 0.62;
}

.site-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.site-title {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
}

.site-domain {
  font-size: 14px;
}

.site-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.route-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.route-row {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  min-width: 0;
}

.route-path {
  font-size: 12.5px;
}

.route-upstream {
  font-size: 12.5px;
  word-break: break-all;
}

.route-arrow {
  color: var(--n-text-color-3, var(--fc-text-tertiary));
  font-size: 12.5px;
}

.route-tags {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  margin-left: auto;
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

.route-editor-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  margin: 0;
  font-size: 13.5px;
}

.route-editor-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
  max-height: 46vh;
  overflow: auto;
  padding-right: 2px;
}

.route-editor-item {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid var(--n-border-color, var(--fc-border-soft));
  border-radius: 10px;
  background: var(--n-body-color, var(--fc-surface-soft));
}

.route-editor-line {
  display: flex;
  align-items: center;
  gap: 8px;
}

.route-input-path {
  width: 170px;
  flex-shrink: 0;
}

.route-input-upstream {
  flex: 1;
  min-width: 0;
}

.route-editor-flags {
  display: flex;
  align-items: center;
  gap: 8px 14px;
  flex-wrap: wrap;
}

.route-input-host {
  flex: 1;
  min-width: 200px;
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
  .route-editor-line {
    flex-wrap: wrap;
  }

  .route-input-path {
    width: 100%;
  }

  .modal-grid {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
