<script setup lang="ts">
import { computed, h, reactive, ref } from 'vue'
import { NButton, NSpace, NSwitch, NTag, NText, useMessage } from 'naive-ui'
import type { DataTableColumns } from 'naive-ui'
import { errorMessage, http } from '../../api/http'
import type {
  DeploySyncResponse,
  DeployTargetKind,
  DeployTargetPayload,
  DeployTargetView,
  DomainView,
  TargetSyncResult,
} from '../../api/types'
import { formatTime } from '../../utils/format'
import InfoTip from '../InfoTip.vue'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const emit = defineEmits<{ changed: [] }>()
const message = useMessage()

const targetsDomain = ref<DomainView | null>(null)
const targets = ref<DeployTargetView[]>([])
const targetsLoading = ref(false)
const targetsError = ref('')
const syncingNow = ref(false)
const lastResults = ref<TargetSyncResult[]>([])

const targetKindOptions = computed<{ label: string; value: DeployTargetKind }[]>(() => [
  { label: t('阿里云 CDN'), value: 'aliyun_cdn' },
  { label: t('阿里云 SLB'), value: 'aliyun_slb' },
  { label: t('腾讯云 CDN'), value: 'tencent_cdn' },
  { label: t('腾讯云 CLB'), value: 'tencent_clb' },
])

interface TargetForm {
  kind: DeployTargetKind
  name: string
  enabled: boolean
  sync: boolean
  domain: string
  region_id: string
  region: string
  load_balancer_id: string
  listener_port: number | null
  listener_id: string
}

const targetEditorOpen = ref(false)
const editingTargetId = ref<number | null>(null)
const targetSaving = ref(false)
const targetForm = reactive<TargetForm>({
  kind: 'aliyun_cdn',
  name: '',
  enabled: true,
  sync: true,
  domain: '',
  region_id: '',
  region: '',
  load_balancer_id: '',
  listener_port: 443,
  listener_id: '',
})

const targetToDelete = ref<DeployTargetView | null>(null)
const removingTarget = ref(false)

function targetStatusLabel(status: string): string {
  switch (status) {
    case 'ok':
      return t('已同步')
    case 'error':
      return t('同步失败')
    default:
      return t('待同步')
  }
}

function targetStatusType(status: string): 'success' | 'error' | 'default' {
  if (status === 'ok') return 'success'
  if (status === 'error') return 'error'
  return 'default'
}

async function loadTargets(domainId: number) {
  targetsLoading.value = true
  try {
    const { data } = await http.get<DeployTargetView[]>(`/domains/${domainId}/targets`)
    targets.value = data
    targetsError.value = ''
  } catch (error) {
    targetsError.value = errorMessage(error, t('加载同步目标失败'))
  } finally {
    targetsLoading.value = false
  }
}

async function refreshTargets() {
  const domain = targetsDomain.value
  if (!domain) return
  await loadTargets(domain.id)
}

async function open(row: DomainView) {
  targetsDomain.value = row
  targets.value = []
  targetsError.value = ''
  lastResults.value = []
  await loadTargets(row.id)
}

function onTargetsDrawerShow(show: boolean) {
  if (!show) {
    targetsDomain.value = null
    targetEditorOpen.value = false
    targetToDelete.value = null
  }
}

function resetTargetForm() {
  Object.assign(targetForm, {
    kind: 'aliyun_cdn',
    name: '',
    enabled: true,
    sync: true,
    domain: targetsDomain.value?.domain ?? '',
    region_id: '',
    region: '',
    load_balancer_id: '',
    listener_port: 443,
    listener_id: '',
  })
}

function openCreateTarget() {
  editingTargetId.value = null
  resetTargetForm()
  targetEditorOpen.value = true
}

function openEditTarget(target: DeployTargetView) {
  editingTargetId.value = target.id
  const config = (target.config ?? {}) as Record<string, unknown>
  Object.assign(targetForm, {
    kind: target.kind,
    name: target.name,
    enabled: target.enabled,
    sync: true,
    domain:
      typeof config.domain === 'string' ? config.domain : (targetsDomain.value?.domain ?? ''),
    region_id: typeof config.region_id === 'string' ? config.region_id : '',
    region: typeof config.region === 'string' ? config.region : '',
    load_balancer_id: typeof config.load_balancer_id === 'string' ? config.load_balancer_id : '',
    listener_port: typeof config.listener_port === 'number' ? config.listener_port : 443,
    listener_id: typeof config.listener_id === 'string' ? config.listener_id : '',
  })
  targetEditorOpen.value = true
}

/** 按目标类型组装 config 并做基本校验；校验失败返回 null（已提示）。 */
function buildTargetConfig(): DeployTargetPayload['config'] | null {
  const kind = targetForm.kind
  if (kind === 'aliyun_cdn' || kind === 'tencent_cdn') {
    const domain = targetForm.domain.trim()
    if (!domain) {
      message.warning(t('请填写加速域名'))
      return null
    }
    return { domain }
  }
  if (kind === 'aliyun_slb') {
    const region_id = targetForm.region_id.trim()
    const load_balancer_id = targetForm.load_balancer_id.trim()
    const port = targetForm.listener_port
    if (!region_id) {
      message.warning(t('请填写地域 ID（例如 cn-hangzhou）'))
      return null
    }
    if (!load_balancer_id) {
      message.warning(t('请填写 SLB 实例 ID（例如 lb-xxxxxxxx）'))
      return null
    }
    if (port === null || !Number.isInteger(port) || port < 1 || port > 65535) {
      message.warning(t('HTTPS 监听端口需为 1 - 65535 的整数'))
      return null
    }
    return { region_id, load_balancer_id, listener_port: port }
  }
  const region = targetForm.region.trim()
  const load_balancer_id = targetForm.load_balancer_id.trim()
  const listener_id = targetForm.listener_id.trim()
  if (!region) {
    message.warning(t('请填写地域（例如 ap-guangzhou）'))
    return null
  }
  if (!load_balancer_id) {
    message.warning(t('请填写 CLB 实例 ID（例如 lb-xxxxxxxx）'))
    return null
  }
  if (!listener_id) {
    message.warning(t('请填写监听器 ID（例如 lbl-xxxxxxxx）'))
    return null
  }
  return { region, load_balancer_id, listener_id }
}

async function saveTarget() {
  const domain = targetsDomain.value
  if (!domain || targetSaving.value) return
  const config = buildTargetConfig()
  if (!config) return
  const payload: DeployTargetPayload = {
    kind: targetForm.kind,
    name: targetForm.name.trim(),
    enabled: targetForm.enabled,
    config,
    sync: targetForm.sync,
  }
  targetSaving.value = true
  try {
    if (editingTargetId.value === null) {
      await http.post(`/domains/${domain.id}/targets`, payload)
      message.success(t('同步目标已添加'))
    } else {
      await http.put(`/domains/${domain.id}/targets/${editingTargetId.value}`, payload)
      message.success(t('同步目标已保存'))
    }
    targetEditorOpen.value = false
    await loadTargets(domain.id)
  } catch (error) {
    message.error(errorMessage(error, t('保存同步目标失败')))
  } finally {
    targetSaving.value = false
  }
}

async function toggleTarget(target: DeployTargetView, enabled: boolean) {
  const domain = targetsDomain.value
  if (!domain) return
  try {
    const payload: DeployTargetPayload = {
      kind: target.kind,
      name: target.name,
      enabled,
      config: target.config,
      sync: enabled,
    }
    await http.put(`/domains/${domain.id}/targets/${target.id}`, payload)
    await loadTargets(domain.id)
  } catch (error) {
    message.error(errorMessage(error, t('切换同步目标状态失败')))
    await loadTargets(domain.id)
  }
}

function askRemoveTarget(target: DeployTargetView) {
  targetToDelete.value = target
}

function onTargetDeleteModalShow(show: boolean) {
  if (!show) targetToDelete.value = null
}

async function confirmRemoveTarget() {
  const domain = targetsDomain.value
  const target = targetToDelete.value
  if (!domain || !target || removingTarget.value) return
  removingTarget.value = true
  try {
    await http.delete(`/domains/${domain.id}/targets/${target.id}`)
    message.success(t('同步目标已删除'))
    targetToDelete.value = null
    await loadTargets(domain.id)
  } catch (error) {
    message.error(errorMessage(error, t('删除同步目标失败')))
  } finally {
    removingTarget.value = false
  }
}

async function syncTargetsNow() {
  const domain = targetsDomain.value
  if (!domain || syncingNow.value) return
  syncingNow.value = true
  try {
    const { data } = await http.post<DeploySyncResponse>(`/domains/${domain.id}/deploy`)
    targets.value = data.targets
    lastResults.value = data.results
    if (data.results.length === 0) {
      message.info(t('没有启用的同步目标'))
    } else {
      const okCount = data.results.filter((item) => item.ok).length
      if (okCount === data.results.length) {
        message.success(t('已同步 {0} 个目标', [okCount]))
      } else {
        message.warning(t('同步完成：成功 {0} 个，失败 {1} 个', [okCount, data.results.length - okCount]))
      }
    }
    emit('changed')
  } catch (error) {
    message.error(errorMessage(error, t('触发同步失败')))
  } finally {
    syncingNow.value = false
  }
}

const targetColumns: DataTableColumns<DeployTargetView> = [
  {
    title: '类型',
    key: 'kind',
    width: 140,
    render: (row) =>
      h('div', [
        h(NText, { strong: true }, { default: () => row.kind_label }),
        row.name
          ? h(
              NText,
              { depth: 3, style: 'display: block; font-size: 12px' },
              { default: () => row.name },
            )
          : null,
      ]),
  },
  {
    title: '目标配置',
    key: 'summary',
    minWidth: 180,
    render: (row) => h('div', { class: 'target-summary' }, row.summary),
  },
  {
    title: '同步状态',
    key: 'status',
    width: 200,
    render: (row) =>
      h('div', [
        h(
          NTag,
          { size: 'small', bordered: false, type: targetStatusType(row.last_status) },
          { default: () => targetStatusLabel(row.last_status) },
        ),
        row.last_sync_at
          ? h(
              NText,
              { depth: 3, style: 'display: block; margin-top: 4px; font-size: 12px' },
              { default: () => formatTime(row.last_sync_at) },
            )
          : null,
        row.last_error
          ? h(
              NText,
              {
                depth: 3,
                title: row.last_error,
                style:
                  'display: block; margin-top: 4px; font-size: 12px; max-width: 190px; ' +
                  'overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--fc-error)',
              },
              { default: () => row.last_error },
            )
          : null,
      ]),
  },
  {
    title: '启用',
    key: 'enabled',
    width: 64,
    render: (row) =>
      h(NSwitch, {
        value: row.enabled,
        size: 'small',
        onUpdateValue: (value: boolean) => void toggleTarget(row, value),
      }),
  },
  {
    title: '操作',
    key: 'actions',
    width: 130,
    render: (row) =>
      h(
        NSpace,
        { size: 6, wrap: false },
        {
          default: () => [
            h(
              NButton,
              { size: 'tiny', onClick: () => openEditTarget(row) },
              { default: () => '编辑' },
            ),
            h(
              NButton,
              { size: 'tiny', type: 'error', ghost: true, onClick: () => askRemoveTarget(row) },
              { default: () => '删除' },
            ),
          ],
        },
      ),
  },
]

defineExpose({ open })
</script>

<template>
  <n-drawer
    :show="targetsDomain !== null"
    width="min(760px, 100vw)"
    placement="right"
    @update:show="onTargetsDrawerShow"
  >
    <n-drawer-content :title="`证书同步目标 · ${targetsDomain?.domain ?? ''}`" closable>
      <n-alert type="info" :bordered="false" style="margin-bottom: 12px">
        {{ $t('证书签发、续签或上传成功后，会自动把最新证书同步到下面启用的目标；也可以点「立即同步」手动触发。 阿里云目标需要阿里云 AK/SK，腾讯云目标需要腾讯云 SecretId / SecretKey；在') }}
        <router-link to="/settings" style="text-decoration: underline"
          >{{ $t('系统设置 → 云平台 API 凭证') }}</router-link
        >
        {{ $t('里填写并保存后立即生效（也可用 .env 兜底）。') }}
      </n-alert>
      <n-el class="target-toolbar">
        <n-space :size="8" align="center">
          <n-button size="small" type="primary" @click="openCreateTarget">{{ $t('新增同步目标') }}</n-button>
          <n-button
            size="small"
            :loading="syncingNow"
            :disabled="targets.length === 0"
            @click="syncTargetsNow"
          >
            {{ $t('立即同步') }}
          </n-button>
          <n-button size="small" quaternary :loading="targetsLoading" @click="refreshTargets">
            {{ $t('刷新') }}
          </n-button>
        </n-space>
      </n-el>
      <n-alert v-if="targetsError" type="error" :title="targetsError" style="margin-bottom: 12px" />
      <n-alert
        v-if="lastResults.length > 0"
        :type="lastResults.every((item) => item.ok) ? 'success' : 'warning'"
        :bordered="false"
        style="margin-bottom: 12px"
      >
        <template #header>{{ $t('最近一次手动同步结果') }}</template>
        <n-el v-for="item in lastResults" :key="item.target_id" class="sync-result-row">
          <n-el tag="span">
            {{ item.kind_label }}{{ item.name ? ` · ${item.name}` : '' }}：
            {{ item.ok ? '成功' : '失败' }}
          </n-el>
          <n-text :depth="item.ok ? 3 : 2" :class="{ 'error-text': !item.ok }">
            {{ item.message }}
          </n-text>
        </n-el>
      </n-alert>
      <n-data-table
        :columns="targetColumns"
        :data="targets"
        :loading="targetsLoading"
        :row-key="(row: DeployTargetView) => row.id"
        :bordered="false"
        :pagination="false"
        size="small"
      >
        <template #empty>
          <n-empty :description="$t('还没有同步目标；新增后会在证书更新时自动同步')" />
        </template>
      </n-data-table>
    </n-drawer-content>
  </n-drawer>

  <!-- 新增 / 编辑同步目标 -->
  <n-modal
    :show="targetEditorOpen"
    preset="card"
    style="width: min(520px, calc(100vw - 24px))"
    :title="editingTargetId === null ? '新增同步目标' : '编辑同步目标'"
    @update:show="(show: boolean) => (targetEditorOpen = show)"
  >
    <n-form label-placement="top" @submit.prevent="saveTarget">
      <n-form-item :label="$t('目标类型')" required>
        <n-select v-model:value="targetForm.kind" :options="targetKindOptions" />
      </n-form-item>
      <n-form-item>
        <template #label>
          {{ $t('名称（选填）') }}
          <InfoTip :text="$t('仅用于列表识别，例如「主站 CDN」。')" />
        </template>
        <n-input v-model:value="targetForm.name" :placeholder="$t('例如：主站 CDN')" />
      </n-form-item>

      <template v-if="targetForm.kind === 'aliyun_cdn' || targetForm.kind === 'tencent_cdn'">
        <n-form-item required>
          <template #label>
            {{ $t('加速域名') }}
            <InfoTip :text="$t('已在对应云平台接入 CDN 的加速域名，例如 cdn.example.com。')" />
          </template>
          <n-input v-model:value="targetForm.domain" placeholder="cdn.example.com" />
        </n-form-item>
      </template>

      <template v-else-if="targetForm.kind === 'aliyun_slb'">
        <n-form-item required>
          <template #label>
            {{ $t('地域 ID') }}
            <InfoTip :text="$t('SLB 实例所在地域 ID，例如 cn-hangzhou、cn-shanghai。')" />
          </template>
          <n-input v-model:value="targetForm.region_id" placeholder="cn-hangzhou" />
        </n-form-item>
        <n-form-item required>
          <template #label>
            {{ $t('SLB 实例 ID') }}
            <InfoTip :text="$t('负载均衡实例 ID，在阿里云 SLB 控制台查看，形如 lb-xxxxxxxx。')" />
          </template>
          <n-input v-model:value="targetForm.load_balancer_id" placeholder="lb-xxxxxxxx" />
        </n-form-item>
        <n-form-item required>
          <template #label>
            {{ $t('HTTPS 监听端口') }}
            <InfoTip
              :text="$t('要绑定证书的 HTTPS 监听端口，例如 443；同步时会自动创建或替换服务器证书并设置到该监听。')"
            />
          </template>
          <n-input-number
            v-model:value="targetForm.listener_port"
            :min="1"
            :max="65535"
            style="width: 100%"
          />
        </n-form-item>
      </template>

      <template v-else>
        <n-form-item required>
          <template #label>
            {{ $t('地域') }}
            <InfoTip :text="$t('CLB 实例所在地域，例如 ap-guangzhou、ap-shanghai。')" />
          </template>
          <n-input v-model:value="targetForm.region" placeholder="ap-guangzhou" />
        </n-form-item>
        <n-form-item required>
          <template #label>
            {{ $t('CLB 实例 ID') }}
            <InfoTip :text="$t('负载均衡实例 ID，在腾讯云 CLB 控制台查看，形如 lb-xxxxxxxx。')" />
          </template>
          <n-input v-model:value="targetForm.load_balancer_id" placeholder="lb-xxxxxxxx" />
        </n-form-item>
        <n-form-item required>
          <template #label>
            {{ $t('监听器 ID') }}
            <InfoTip :text="$t('要绑定证书的 HTTPS 监听器 ID，形如 lbl-xxxxxxxx。')" />
          </template>
          <n-input v-model:value="targetForm.listener_id" placeholder="lbl-xxxxxxxx" />
        </n-form-item>
      </template>

      <n-form-item :label="$t('启用')">
        <n-switch v-model:value="targetForm.enabled" />
      </n-form-item>
      <n-form-item>
        <template #label>
          {{ $t('保存后立即同步') }}
          <InfoTip :text="$t('仅在目标启用时生效：证书文件存在时把当前证书同步到该目标。')" />
        </template>
        <n-switch v-model:value="targetForm.sync" :disabled="!targetForm.enabled" />
      </n-form-item>
    </n-form>
    <template #footer>
      <n-space justify="end">
        <n-button @click="targetEditorOpen = false">{{ $t('取消') }}</n-button>
        <n-button type="primary" :loading="targetSaving" @click="saveTarget">{{ $t('保存') }}</n-button>
      </n-space>
    </template>
  </n-modal>

  <!-- 删除同步目标确认 -->
  <n-modal
    :show="targetToDelete !== null"
    preset="card"
    style="width: min(420px, calc(100vw - 24px))"
    :title="`删除同步目标：${targetToDelete?.kind_label ?? ''}`"
    @update:show="onTargetDeleteModalShow"
  >
    <n-el tag="p" class="modal-text">
      {{ $t('删除后不会再自动同步到该目标（') }}{{ targetToDelete?.summary ?? '' }}{{ $t('）；已部署到云平台的证书不受影响。') }}
    </n-el>
    <template #footer>
      <n-space justify="end">
        <n-button @click="targetToDelete = null">{{ $t('取消') }}</n-button>
        <n-button type="error" :loading="removingTarget" @click="confirmRemoveTarget">
          {{ $t('删除') }}
        </n-button>
      </n-space>
    </template>
  </n-modal>
</template>

<style scoped>
.target-toolbar {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 12px;
}

.target-summary {
  font-size: 12px;
  word-break: break-all;
  line-height: 1.6;
}

.sync-result-row {
  display: flex;
  flex-direction: column;
  gap: 2px;
  font-size: 12px;
  line-height: 1.6;
}

.modal-text {
  margin: 0 0 12px;
  line-height: 1.65;
}

.error-text {
  color: var(--fc-error);
  word-break: break-word;
}
</style>
