<script setup lang="ts">
import { computed, h, onMounted, onUnmounted, reactive, ref } from 'vue'
import {
  NAlert,
  NButton,
  NCard,
  NCheckbox,
  NDataTable,
  NDescriptions,
  NDescriptionsItem,
  NDrawer,
  NDrawerContent,
  NEl,
  NEmpty,
  NForm,
  NFormItem,
  NInput,
  NInputNumber,
  NModal,
  NRadioButton,
  NRadioGroup,
  NSelect,
  NSpace,
  NSwitch,
  NTag,
  NText,
  useMessage,
} from 'naive-ui'
import type { DataTableColumns } from 'naive-ui'
import { errorMessage, http } from '../api/http'
import type {
  CertInfo,
  CertSource,
  DeploySyncResponse,
  DeployTargetKind,
  DeployTargetPayload,
  DeployTargetView,
  DnsProvider,
  DomainPayload,
  DomainView,
  TargetSyncResult,
} from '../api/types'
import CertStatusTag from '../components/CertStatusTag.vue'
import InfoTip from '../components/InfoTip.vue'

const message = useMessage()
const domains = ref<DomainView[]>([])
const loading = ref(false)
const loadError = ref('')
let timer: number | undefined
let fastTimers: number[] = []

const summary = computed(() => {
  const counts = { valid: 0, expiring: 0, bad: 0, issuing: 0, missing: 0, enabled: 0 }
  for (const row of domains.value) {
    if (row.enabled) counts.enabled += 1
    switch (row.cert.status) {
      case 'valid':
        counts.valid += 1
        break
      case 'expiring':
        counts.expiring += 1
        break
      case 'expired':
      case 'error':
        counts.bad += 1
        break
      case 'issuing':
        counts.issuing += 1
        break
      default:
        counts.missing += 1
    }
  }
  return { ...counts, total: domains.value.length }
})

async function refresh(silent = false) {
  if (!silent) loading.value = true
  try {
    const { data } = await http.get<DomainView[]>('/domains')
    domains.value = data
    loadError.value = ''
  } catch (error) {
    loadError.value = errorMessage(error, '加载域名列表失败')
  } finally {
    loading.value = false
  }
}

/** 刚触发签发/续签后，短时间内多刷几次，让「签发中 → 有效/错误」尽快显示出来。 */
function scheduleFastRefresh() {
  for (const delay of [1000, 3000, 7000]) {
    fastTimers.push(window.setTimeout(() => void refresh(true), delay))
  }
}

function formatTime(iso: string | null | undefined): string {
  if (!iso) return '—'
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return iso
  const pad = (value: number) => String(value).padStart(2, '0')
  return (
    `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ` +
    `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`
  )
}

function certStatusLabel(status: string): string {
  switch (status) {
    case 'valid':
      return '有效'
    case 'expiring':
      return '即将过期'
    case 'expired':
      return '已过期'
    case 'error':
      return '错误'
    case 'issuing':
      return '签发中'
    default:
      return '未签发'
  }
}

// ── 新增 / 编辑抽屉 ───────────────────────────────────────────────

const drawerOpen = ref(false)
const editingId = ref<number | null>(null)
const saving = ref(false)
const form = reactive<DomainPayload>({
  domain: '',
  extra_domains: '',
  proxy_name: '',
  local_addr: '',
  host_header_rewrite: '',
  dns_provider: 'aliyun',
  enabled: true,
})

function dnsProviderLabel(value: string | undefined): string {
  return value === 'tencent' ? '腾讯云 DNSPod' : '阿里云云解析'
}

// ── 自定义上传证书（新增抽屉 / 上传弹窗共用文件读取）───────────────

const certFileInput = ref<HTMLInputElement | null>(null)
const keyFileInput = ref<HTMLInputElement | null>(null)
const uploadCertFileInput = ref<HTMLInputElement | null>(null)
const uploadKeyFileInput = ref<HTMLInputElement | null>(null)
const MAX_PEM_BYTES = 256 * 1024

const certSource = ref<CertSource>('acme')
const certPem = ref('')
const keyPem = ref('')
const certFileName = ref('')
const keyFileName = ref('')
const editingCertSource = ref<CertSource>('acme')
const switchToAcme = ref(false)

/** 只有该域名使用（或即将改回）自动签发时才需要选 DNS 服务商 */
const showDnsProvider = computed(() => {
  if (editingId.value === null) return certSource.value === 'acme'
  return editingCertSource.value === 'acme' || switchToAcme.value
})

const proxyNameTip = computed(() => {
  const fallback = editingId.value === null ? 'web-<ID>' : `web-${editingId.value}`
  return (
    `写入 frpc.toml 的 [[proxies]] name，frps 面板与日志里显示的代理名。\n` +
    `留空（或保持默认 ${fallback}）表示按域名 ID 自动生成；` +
    '自定义只能包含字母、数字、下划线、连字符和点，且不能是 web-<数字>，也不能与其它域名或自定义代理重名。'
  )
})

async function readPemFile(event: Event, target: 'cert' | 'key', scope: 'create' | 'upload') {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  if (file.size > MAX_PEM_BYTES) {
    message.warning(`${target === 'cert' ? '证书' : '私钥'}文件过大（上限 256 KB）`)
    return
  }
  const text = await file.text()
  if (scope === 'create') {
    if (target === 'cert') {
      certPem.value = text
      certFileName.value = file.name
    } else {
      keyPem.value = text
      keyFileName.value = file.name
    }
  } else {
    if (target === 'cert') {
      uploadCertPem.value = text
      uploadCertFileName.value = file.name
    } else {
      uploadKeyPem.value = text
      uploadKeyFileName.value = file.name
    }
  }
}

function resetCreateCertFields() {
  certSource.value = 'acme'
  certPem.value = ''
  keyPem.value = ''
  certFileName.value = ''
  keyFileName.value = ''
}

function openCreate() {
  editingId.value = null
  Object.assign(form, {
    domain: '',
    extra_domains: '',
    proxy_name: '',
    local_addr: '',
    host_header_rewrite: '',
    dns_provider: 'aliyun',
    enabled: true,
  })
  resetCreateCertFields()
  editingCertSource.value = 'acme'
  switchToAcme.value = false
  drawerOpen.value = true
}

function openEdit(row: DomainView) {
  editingId.value = row.id
  Object.assign(form, toPayload(row))
  resetCreateCertFields()
  editingCertSource.value = row.cert.cert_source
  switchToAcme.value = false
  drawerOpen.value = true
}

function toPayload(row: DomainView): DomainPayload {
  return {
    domain: row.domain,
    extra_domains: row.extra_domains,
    proxy_name: row.proxy_name,
    local_addr: row.local_addr,
    host_header_rewrite: row.host_header_rewrite,
    dns_provider: (row.dns_provider || 'aliyun') as DnsProvider,
    enabled: row.enabled,
  }
}

async function save() {
  if (saving.value) return
  if (!form.domain.trim()) {
    message.warning('请输入主域名')
    return
  }
  if (!form.local_addr.trim()) {
    message.warning('请输入后端地址（host:port）')
    return
  }
  if (editingId.value === null && certSource.value === 'upload') {
    if (!certPem.value.trim() || !keyPem.value.trim()) {
      message.warning('请选择证书链（PEM）与私钥（PEM）文件')
      return
    }
  }
  saving.value = true
  try {
    const payload: DomainPayload = { ...form }
    if (editingId.value === null) {
      payload.cert_source = certSource.value
      if (certSource.value === 'upload') {
        payload.cert_pem = certPem.value
        payload.key_pem = keyPem.value
      }
      await http.post('/domains', payload)
      message.success(
        certSource.value === 'upload'
          ? '域名已添加，自定义证书已保存'
          : '域名已添加，证书签发已开始（已配置凭证时）',
      )
    } else {
      if (editingCertSource.value === 'upload' && switchToAcme.value) {
        payload.cert_source = 'acme'
      }
      await http.put(`/domains/${editingId.value}`, payload)
      message.success(
        editingCertSource.value === 'upload' && switchToAcme.value
          ? '已保存，证书方式改为自动签发'
          : '修改已保存',
      )
    }
    drawerOpen.value = false
    await refresh(true)
    scheduleFastRefresh()
  } catch (error) {
    message.error(errorMessage(error, '保存失败'))
  } finally {
    saving.value = false
  }
}

// ── 上传 / 替换自定义证书 ─────────────────────────────────────────

const uploadTarget = ref<DomainView | null>(null)
const uploadCertPem = ref('')
const uploadKeyPem = ref('')
const uploadCertFileName = ref('')
const uploadKeyFileName = ref('')
const uploading = ref(false)

function askUpload(row: DomainView) {
  uploadTarget.value = row
  uploadCertPem.value = ''
  uploadKeyPem.value = ''
  uploadCertFileName.value = ''
  uploadKeyFileName.value = ''
}

function onUploadModalShow(show: boolean) {
  if (!show) uploadTarget.value = null
}

async function confirmUpload() {
  const target = uploadTarget.value
  if (!target || uploading.value) return
  if (!uploadCertPem.value.trim() || !uploadKeyPem.value.trim()) {
    message.warning('请选择证书链（PEM）与私钥（PEM）文件')
    return
  }
  uploading.value = true
  try {
    await http.put(`/domains/${target.id}/cert`, {
      cert_pem: uploadCertPem.value,
      key_pem: uploadKeyPem.value,
    })
    message.success(`已上传 ${target.domain} 的自定义证书`)
    uploadTarget.value = null
    await refresh(true)
    scheduleFastRefresh()
  } catch (error) {
    message.error(errorMessage(error, '上传证书失败'))
  } finally {
    uploading.value = false
  }
}

// ── 启用开关 ─────────────────────────────────────────────────────

async function toggleEnabled(row: DomainView, enabled: boolean) {
  try {
    await http.put(`/domains/${row.id}`, { ...toPayload(row), enabled })
    message.success(enabled ? `已启用 ${row.domain}` : `已停用 ${row.domain}`)
  } catch (error) {
    message.error(errorMessage(error, '切换启用状态失败'))
  } finally {
    await refresh(true)
  }
}

// ── 立即续签 ─────────────────────────────────────────────────────

const renewTarget = ref<DomainView | null>(null)
const renewing = ref(false)

function askRenew(row: DomainView) {
  renewTarget.value = row
}

function onRenewModalShow(show: boolean) {
  if (!show) renewTarget.value = null
}

async function confirmRenew() {
  const target = renewTarget.value
  if (!target || renewing.value) return
  renewing.value = true
  try {
    await http.post(`/domains/${target.id}/renew`)
    message.success(`已开始为 ${target.domain} 重新签发证书`)
    renewTarget.value = null
    await refresh(true)
    scheduleFastRefresh()
  } catch (error) {
    message.error(errorMessage(error, '触发续签失败'))
  } finally {
    renewing.value = false
  }
}

// ── 证书详情 ─────────────────────────────────────────────────────

const detailOpen = ref(false)
const detailLoading = ref(false)
const detailDomain = ref<DomainView | null>(null)
const detailCert = ref<CertInfo | null>(null)

async function openDetail(row: DomainView) {
  detailDomain.value = row
  detailCert.value = null
  detailOpen.value = true
  detailLoading.value = true
  try {
    const { data } = await http.get<CertInfo>(`/domains/${row.id}/cert`)
    detailCert.value = data
  } catch (error) {
    message.error(errorMessage(error, '获取证书详情失败'))
    detailOpen.value = false
  } finally {
    detailLoading.value = false
  }
}

// ── 删除确认 ─────────────────────────────────────────────────────

const deleteTarget = ref<DomainView | null>(null)
const deleteCerts = ref(false)
const deleting = ref(false)

function askDelete(row: DomainView) {
  deleteTarget.value = row
  deleteCerts.value = false
}

function onDeleteModalShow(show: boolean) {
  if (!show) deleteTarget.value = null
}

async function confirmDelete() {
  const target = deleteTarget.value
  if (!target || deleting.value) return
  deleting.value = true
  try {
    await http.delete(`/domains/${target.id}`, {
      params: { delete_certs: deleteCerts.value ? 1 : 0 },
    })
    message.success(`已删除 ${target.domain}`)
    deleteTarget.value = null
    await refresh(true)
  } catch (error) {
    message.error(errorMessage(error, '删除失败'))
  } finally {
    deleting.value = false
  }
}

// ── 证书同步目标（阿里云 / 腾讯云 CDN、SLB、CLB）────────────────────

const targetsDomain = ref<DomainView | null>(null)
const targets = ref<DeployTargetView[]>([])
const targetsLoading = ref(false)
const targetsError = ref('')
const syncingNow = ref(false)
const lastResults = ref<TargetSyncResult[]>([])

const targetKindOptions: { label: string; value: DeployTargetKind }[] = [
  { label: '阿里云 CDN', value: 'aliyun_cdn' },
  { label: '阿里云 SLB', value: 'aliyun_slb' },
  { label: '腾讯云 CDN', value: 'tencent_cdn' },
  { label: '腾讯云 CLB', value: 'tencent_clb' },
]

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
      return '已同步'
    case 'error':
      return '同步失败'
    default:
      return '待同步'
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
    targetsError.value = errorMessage(error, '加载同步目标失败')
  } finally {
    targetsLoading.value = false
  }
}

async function refreshTargets() {
  const domain = targetsDomain.value
  if (!domain) return
  await loadTargets(domain.id)
}

async function openTargets(row: DomainView) {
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
      message.warning('请填写加速域名')
      return null
    }
    return { domain }
  }
  if (kind === 'aliyun_slb') {
    const region_id = targetForm.region_id.trim()
    const load_balancer_id = targetForm.load_balancer_id.trim()
    const port = targetForm.listener_port
    if (!region_id) {
      message.warning('请填写地域 ID（例如 cn-hangzhou）')
      return null
    }
    if (!load_balancer_id) {
      message.warning('请填写 SLB 实例 ID（例如 lb-xxxxxxxx）')
      return null
    }
    if (port === null || !Number.isInteger(port) || port < 1 || port > 65535) {
      message.warning('HTTPS 监听端口需为 1 - 65535 的整数')
      return null
    }
    return { region_id, load_balancer_id, listener_port: port }
  }
  const region = targetForm.region.trim()
  const load_balancer_id = targetForm.load_balancer_id.trim()
  const listener_id = targetForm.listener_id.trim()
  if (!region) {
    message.warning('请填写地域（例如 ap-guangzhou）')
    return null
  }
  if (!load_balancer_id) {
    message.warning('请填写 CLB 实例 ID（例如 lb-xxxxxxxx）')
    return null
  }
  if (!listener_id) {
    message.warning('请填写监听器 ID（例如 lbl-xxxxxxxx）')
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
      message.success('同步目标已添加')
    } else {
      await http.put(`/domains/${domain.id}/targets/${editingTargetId.value}`, payload)
      message.success('同步目标已保存')
    }
    targetEditorOpen.value = false
    await loadTargets(domain.id)
  } catch (error) {
    message.error(errorMessage(error, '保存同步目标失败'))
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
    message.error(errorMessage(error, '切换同步目标状态失败'))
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
    message.success('同步目标已删除')
    targetToDelete.value = null
    await loadTargets(domain.id)
  } catch (error) {
    message.error(errorMessage(error, '删除同步目标失败'))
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
      message.info('没有启用的同步目标')
    } else {
      const okCount = data.results.filter((item) => item.ok).length
      if (okCount === data.results.length) {
        message.success(`已同步 ${okCount} 个目标`)
      } else {
        message.warning(`同步完成：成功 ${okCount} 个，失败 ${data.results.length - okCount} 个`)
      }
    }
    void refresh(true)
  } catch (error) {
    message.error(errorMessage(error, '触发同步失败'))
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
                  'overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: #d03050',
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

// ── 表格列 ───────────────────────────────────────────────────────

const columns: DataTableColumns<DomainView> = [
  {
    title: '域名',
    key: 'domain',
    minWidth: 200,
    render: (row) =>
      h('div', [
        h(NText, { strong: true }, { default: () => row.domain }),
        h(
          NText,
          { depth: 3, style: 'display: block; font-size: 12px' },
          {
            default: () =>
              `代理名 ${row.proxy_name}` +
              (row.cert.cert_source === 'upload'
                ? ''
                : ` · DNS ${dnsProviderLabel(row.dns_provider)}`),
          },
        ),
        row.extra_domains
          ? h(
              'div',
              { class: 'extra-domains' },
              row.extra_domains
                .split(',')
                .filter(Boolean)
                .map((name) =>
                  h(
                    NTag,
                    { size: 'small', bordered: false, key: name },
                    { default: () => name },
                  ),
                ),
            )
          : null,
      ]),
  },
  {
    title: '后端地址',
    key: 'local_addr',
    minWidth: 160,
    render: (row) =>
      h('div', [
        h('div', row.local_addr),
        row.host_header_rewrite
          ? h(
              NText,
              { depth: 3, style: 'font-size: 12px' },
              { default: () => `Host → ${row.host_header_rewrite}` },
            )
          : null,
      ]),
  },
  {
    title: '证书状态',
    key: 'cert',
    width: 160,
    render: (row) =>
      h('div', [
        h(CertStatusTag, { status: row.cert.status }),
        row.cert.cert_source === 'upload'
          ? h(
              'div',
              { style: 'margin-top: 4px' },
              h(
                NTag,
                { size: 'tiny', bordered: false, type: 'info' },
                { default: () => '自定义上传' },
              ),
            )
          : null,
        row.cert.last_error
          ? h(
              NText,
              {
                depth: 3,
                title: row.cert.last_error,
                style:
                  'display: block; margin-top: 4px; font-size: 12px; max-width: 150px; ' +
                  'overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: #d03050',
              },
              { default: () => row.cert.last_error },
            )
          : null,
      ]),
  },
  {
    title: '剩余天数',
    key: 'days_left',
    width: 92,
    render: (row) => (row.cert.days_left === null ? '—' : `${row.cert.days_left} 天`),
  },
  {
    title: '启用',
    key: 'enabled',
    width: 72,
    render: (row) =>
      h(NSwitch, {
        value: row.enabled,
        size: 'small',
        onUpdateValue: (value: boolean) => void toggleEnabled(row, value),
      }),
  },
  {
    title: '操作',
    key: 'actions',
    width: 360,
    render: (row) => {
      const buttons: ReturnType<typeof h>[] = []
      if (row.cert.cert_source !== 'upload') {
        buttons.push(
          h(
            NButton,
            {
              size: 'tiny',
              type: 'primary',
              ghost: true,
              disabled: row.cert.status === 'issuing',
              onClick: () => askRenew(row),
            },
            { default: () => '续签' },
          ),
        )
      }
      buttons.push(
        h(
          NButton,
          {
            size: 'tiny',
            title:
              row.cert.cert_source === 'upload'
                ? '重新上传自定义证书'
                : '上传自定义证书（切换为自定义上传）',
            onClick: () => askUpload(row),
          },
          { default: () => '上传' },
        ),
        h(NButton, { size: 'tiny', onClick: () => openDetail(row) }, { default: () => '详情' }),
        h(
          NButton,
          {
            size: 'tiny',
            title: '管理证书同步目标（阿里云 / 腾讯云 CDN、SLB、CLB）',
            onClick: () => openTargets(row),
          },
          { default: () => '同步' },
        ),
        h(NButton, { size: 'tiny', onClick: () => openEdit(row) }, { default: () => '编辑' }),
        h(
          NButton,
          { size: 'tiny', type: 'error', ghost: true, onClick: () => askDelete(row) },
          { default: () => '删除' },
        ),
      )
      return h(NSpace, { size: 6, wrap: true }, { default: () => buttons })
    },
  },
]

onMounted(() => {
  void refresh()
  timer = window.setInterval(() => void refresh(true), 15000)
})

onUnmounted(() => {
  if (timer !== undefined) window.clearInterval(timer)
  for (const handle of fastTimers) window.clearTimeout(handle)
  fastTimers = []
})
</script>

<template>
  <n-el class="page">
    <n-card>
      <template #header>
        <n-el tag="span" class="card-title">
          域名列表
          <InfoTip
            text="每个域名会生成一个 frpc 的 HTTPS 代理（默认名 web-&lt;id&gt;，可在编辑里自定义代理名称），把 frps 收到的 HTTPS 流量转发到填写的后端地址。&#10;证书可由 FrpCert 自动签发（Let's Encrypt + 阿里云 / 腾讯云 DNS-01），也可以上传自己的证书；证书更新后可自动同步到阿里云 / 腾讯云 CDN、SLB、CLB。&#10;行内「同步」可管理该域名的证书同步目标。"
          />
        </n-el>
      </template>
      <template #header-extra>
        <n-el class="card-actions">
          <n-button quaternary size="small" :loading="loading" @click="refresh()">刷新</n-button>
          <n-button type="primary" @click="openCreate">新增域名</n-button>
        </n-el>
      </template>

      <n-alert v-if="loadError" type="error" :title="loadError" style="margin-bottom: 16px" />

      <n-el v-if="domains.length > 0" class="summary-row">
        <n-el tag="span" class="chip"><i class="chip-dot ok"></i>有效 {{ summary.valid }}</n-el>
        <n-el tag="span" class="chip"><i class="chip-dot warn"></i>即将过期 {{ summary.expiring }}</n-el>
        <n-el tag="span" class="chip"><i class="chip-dot danger"></i>异常 {{ summary.bad }}</n-el>
        <n-el tag="span" v-if="summary.issuing > 0" class="chip">
          <i class="chip-dot info"></i>签发中 {{ summary.issuing }}
        </n-el>
        <n-el tag="span" v-if="summary.missing > 0" class="chip">
          <i class="chip-dot muted"></i>未签发 {{ summary.missing }}
        </n-el>
        <n-el tag="span" class="chip meta">共 {{ summary.total }} 个 · 已启用 {{ summary.enabled }}</n-el>
      </n-el>

      <n-data-table
        :columns="columns"
        :data="domains"
        :loading="loading"
        :row-key="(row: DomainView) => row.id"
        :bordered="false"
        size="small"
      >
        <template #empty>
          <n-empty description="还没有域名，点右上角「新增域名」开始" />
        </template>
      </n-data-table>
    </n-card>

    <!-- 新增 / 编辑 -->
    <n-drawer v-model:show="drawerOpen" :width="480" placement="right">
      <n-drawer-content :title="editingId === null ? '新增域名' : '编辑域名'" closable>
        <n-form label-placement="top" @submit.prevent="save">
          <n-form-item required>
            <template #label>
              主域名
              <InfoTip text="证书的主域名，例如 app.example.com；同一域名只能添加一次。" />
            </template>
            <n-input v-model:value="form.domain" placeholder="app.example.com" />
          </n-form-item>

          <n-form-item>
            <template #label>
              附加域名（选填）
              <InfoTip text="逗号分隔，会作为证书的附加 SAN；可含泛域名 *.example.com。" />
            </template>
            <n-input
              v-model:value="form.extra_domains"
              placeholder="*.example.com, www.example.com"
            />
          </n-form-item>

          <n-form-item required>
            <template #label>
              后端地址
              <InfoTip text="frpc 的 https2http 插件转发到的本机地址（host:port）。" />
            </template>
            <n-input v-model:value="form.local_addr" placeholder="127.0.0.1:8080" />
          </n-form-item>

          <n-form-item>
            <template #label>
              代理名称（选填）
              <InfoTip :text="proxyNameTip" />
            </template>
            <n-input
              v-model:value="form.proxy_name"
              :placeholder="editingId === null ? '留空则自动生成 web-<ID>' : `留空则自动生成 web-${editingId}`"
            />
          </n-form-item>

          <n-form-item>
            <template #label>
              Host 改写（选填）
              <InfoTip text="留空则不改写 Host；填写后 frpc 会把请求头 Host 改成该值。" />
            </template>
            <n-input v-model:value="form.host_header_rewrite" placeholder="留空则不改写 Host" />
          </n-form-item>

          <n-form-item v-if="editingId === null">
            <template #label>
              证书方式
              <InfoTip
                :text="
                  certSource === 'upload'
                    ? '使用自己上传的证书链与私钥，不会自动续签，到期前需重新上传。\n证书链 PEM 需叶子证书在前（可含中间证书），SAN 必须覆盖主域名与附加域名（支持 *.example.com）；私钥支持 PKCS#8 / PKCS#1 / SEC1，并会校验证书与私钥是否匹配。'
                    : '保存后按「系统设置」的策略自动申请证书（需先在「系统设置 → 云平台 API 凭证」配置所选 DNS 服务商的凭证）。'
                "
              />
            </template>
            <n-space vertical style="width: 100%">
              <n-radio-group v-model:value="certSource" size="small">
                <n-radio-button value="acme">自动签发（Let's Encrypt）</n-radio-button>
                <n-radio-button value="upload">自定义上传</n-radio-button>
              </n-radio-group>
              <template v-if="certSource === 'upload'">
                <n-el class="upload-row">
                  <n-button size="small" @click="certFileInput?.click()">选择证书文件</n-button>
                  <n-text :depth="3" class="upload-name">
                    {{ certFileName || '未选择（PEM / CRT）' }}
                  </n-text>
                  <input
                    ref="certFileInput"
                    class="file-input"
                    type="file"
                    accept=".pem,.crt,.cer,.txt"
                    @change="readPemFile($event, 'cert', 'create')"
                  />
                </n-el>
                <n-el class="upload-row">
                  <n-button size="small" @click="keyFileInput?.click()">选择私钥文件</n-button>
                  <n-text :depth="3" class="upload-name">
                    {{ keyFileName || '未选择（PEM / KEY）' }}
                  </n-text>
                  <input
                    ref="keyFileInput"
                    class="file-input"
                    type="file"
                    accept=".pem,.key,.txt"
                    @change="readPemFile($event, 'key', 'create')"
                  />
                </n-el>
              </template>
            </n-space>
          </n-form-item>

          <n-form-item v-if="editingId !== null && editingCertSource === 'upload'">
            <template #label>
              证书方式
              <InfoTip text="当前使用自定义上传证书，不会自动续签；可在列表点「上传」重新上传。" />
            </template>
            <n-checkbox v-model:checked="switchToAcme">保存时改为自动签发（Let's Encrypt）</n-checkbox>
          </n-form-item>

          <n-form-item v-if="showDnsProvider">
            <template #label>
              DNS 服务商
              <InfoTip
                text="自动签发（DNS-01 验证）时用于临时增删 _acme-challenge TXT 记录的服务商。&#10;阿里云云解析需要阿里云 RAM AK/SK（仅 DNS 权限）；腾讯云 DNSPod 需要腾讯云 SecretId / SecretKey——在「系统设置 → 云平台 API 凭证」里填写（也可用 .env 兜底）。&#10;仅影响证书签发，与行内「同步」里部署证书的云平台无关。"
              />
            </template>
            <n-radio-group v-model:value="form.dns_provider" size="small">
              <n-radio-button value="aliyun">阿里云云解析</n-radio-button>
              <n-radio-button value="tencent">腾讯云 DNSPod</n-radio-button>
            </n-radio-group>
          </n-form-item>

          <n-form-item label="启用">
            <n-switch v-model:value="form.enabled" />
          </n-form-item>
        </n-form>
        <template #footer>
          <n-space justify="end">
            <n-button @click="drawerOpen = false">取消</n-button>
            <n-button type="primary" :loading="saving" @click="save">保存</n-button>
          </n-space>
        </template>
      </n-drawer-content>
    </n-drawer>

    <!-- 证书同步目标 -->
    <n-drawer
      :show="targetsDomain !== null"
      :width="760"
      placement="right"
      @update:show="onTargetsDrawerShow"
    >
      <n-drawer-content
        :title="`证书同步目标 · ${targetsDomain?.domain ?? ''}`"
        closable
      >
        <n-alert type="info" :bordered="false" style="margin-bottom: 12px">
          证书签发、续签或上传成功后，会自动把最新证书同步到下面启用的目标；也可以点「立即同步」手动触发。
          阿里云目标需要阿里云 AK/SK，腾讯云目标需要腾讯云 SecretId / SecretKey；在
          <router-link to="/settings" style="text-decoration: underline">系统设置 → 云平台 API 凭证</router-link>
          里填写并保存后立即生效（也可用 .env 兜底）。
        </n-alert>
        <n-el class="target-toolbar">
          <n-space :size="8" align="center">
            <n-button size="small" type="primary" @click="openCreateTarget">新增同步目标</n-button>
            <n-button
              size="small"
              :loading="syncingNow"
              :disabled="targets.length === 0"
              @click="syncTargetsNow"
            >
              立即同步
            </n-button>
            <n-button size="small" quaternary :loading="targetsLoading" @click="refreshTargets">
              刷新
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
          <template #header>最近一次手动同步结果</template>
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
            <n-empty description="还没有同步目标；新增后会在证书更新时自动同步" />
          </template>
        </n-data-table>
      </n-drawer-content>
    </n-drawer>

    <!-- 新增 / 编辑同步目标 -->
    <n-modal
      :show="targetEditorOpen"
      preset="card"
      style="width: 520px"
      :title="editingTargetId === null ? '新增同步目标' : '编辑同步目标'"
      @update:show="(show: boolean) => (targetEditorOpen = show)"
    >
      <n-form label-placement="top" @submit.prevent="saveTarget">
        <n-form-item label="目标类型" required>
          <n-select v-model:value="targetForm.kind" :options="targetKindOptions" />
        </n-form-item>
        <n-form-item>
          <template #label>
            名称（选填）
            <InfoTip text="仅用于列表识别，例如「主站 CDN」。" />
          </template>
          <n-input v-model:value="targetForm.name" placeholder="例如：主站 CDN" />
        </n-form-item>

        <template v-if="targetForm.kind === 'aliyun_cdn' || targetForm.kind === 'tencent_cdn'">
          <n-form-item required>
            <template #label>
              加速域名
              <InfoTip text="已在对应云平台接入 CDN 的加速域名，例如 cdn.example.com。" />
            </template>
            <n-input v-model:value="targetForm.domain" placeholder="cdn.example.com" />
          </n-form-item>
        </template>

        <template v-else-if="targetForm.kind === 'aliyun_slb'">
          <n-form-item required>
            <template #label>
              地域 ID
              <InfoTip text="SLB 实例所在地域 ID，例如 cn-hangzhou、cn-shanghai。" />
            </template>
            <n-input v-model:value="targetForm.region_id" placeholder="cn-hangzhou" />
          </n-form-item>
          <n-form-item required>
            <template #label>
              SLB 实例 ID
              <InfoTip text="负载均衡实例 ID，在阿里云 SLB 控制台查看，形如 lb-xxxxxxxx。" />
            </template>
            <n-input v-model:value="targetForm.load_balancer_id" placeholder="lb-xxxxxxxx" />
          </n-form-item>
          <n-form-item required>
            <template #label>
              HTTPS 监听端口
              <InfoTip text="要绑定证书的 HTTPS 监听端口，例如 443；同步时会自动创建或替换服务器证书并设置到该监听。" />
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
              地域
              <InfoTip text="CLB 实例所在地域，例如 ap-guangzhou、ap-shanghai。" />
            </template>
            <n-input v-model:value="targetForm.region" placeholder="ap-guangzhou" />
          </n-form-item>
          <n-form-item required>
            <template #label>
              CLB 实例 ID
              <InfoTip text="负载均衡实例 ID，在腾讯云 CLB 控制台查看，形如 lb-xxxxxxxx。" />
            </template>
            <n-input v-model:value="targetForm.load_balancer_id" placeholder="lb-xxxxxxxx" />
          </n-form-item>
          <n-form-item required>
            <template #label>
              监听器 ID
              <InfoTip text="要绑定证书的 HTTPS 监听器 ID，形如 lbl-xxxxxxxx。" />
            </template>
            <n-input v-model:value="targetForm.listener_id" placeholder="lbl-xxxxxxxx" />
          </n-form-item>
        </template>

        <n-form-item label="启用">
          <n-switch v-model:value="targetForm.enabled" />
        </n-form-item>
        <n-form-item>
          <template #label>
            保存后立即同步
            <InfoTip text="仅在目标启用时生效：证书文件存在时把当前证书同步到该目标。" />
          </template>
          <n-switch v-model:value="targetForm.sync" :disabled="!targetForm.enabled" />
        </n-form-item>
      </n-form>
      <template #footer>
        <n-space justify="end">
          <n-button @click="targetEditorOpen = false">取消</n-button>
          <n-button type="primary" :loading="targetSaving" @click="saveTarget">保存</n-button>
        </n-space>
      </template>
    </n-modal>

    <!-- 删除同步目标确认 -->
    <n-modal
      :show="targetToDelete !== null"
      preset="card"
      style="width: 420px"
      :title="`删除同步目标：${targetToDelete?.kind_label ?? ''}`"
      @update:show="onTargetDeleteModalShow"
    >
      <n-el tag="p" class="modal-text">
        删除后不会再自动同步到该目标（{{ targetToDelete?.summary ?? '' }}）；已部署到云平台的证书不受影响。
      </n-el>
      <template #footer>
        <n-space justify="end">
          <n-button @click="targetToDelete = null">取消</n-button>
          <n-button type="error" :loading="removingTarget" @click="confirmRemoveTarget">
            删除
          </n-button>
        </n-space>
      </template>
    </n-modal>

    <!-- 立即续签确认 -->
    <n-modal
      :show="renewTarget !== null"
      preset="card"
      style="width: 460px"
      :title="`立即续签 ${renewTarget?.domain ?? ''}`"
      @update:show="onRenewModalShow"
    >
      <n-el tag="p" class="modal-text">
        将立即向 Let's Encrypt 重新签发一张证书（DNS-01 验证，只临时增删
        <n-text code>_acme-challenge</n-text> 的 TXT 记录），成功后自动重启 frpc。
      </n-el>
      <n-el tag="p" class="modal-warn">Let's Encrypt 对同一域名有签发频率限制，非必要不要频繁续签。</n-el>
      <template #footer>
        <n-space justify="end">
          <n-button @click="renewTarget = null">取消</n-button>
          <n-button type="primary" :loading="renewing" @click="confirmRenew">确认续签</n-button>
        </n-space>
      </template>
    </n-modal>

    <!-- 证书详情 -->
    <n-modal v-model:show="detailOpen" preset="card" style="width: 580px">
      <template #header>
        <n-el tag="span" class="card-title">
          证书详情 {{ detailDomain?.domain ?? '' }}
          <InfoTip text="证书信息读取自 certs/&lt;域名&gt;/cert.pem；私钥不会通过任何接口返回。" />
        </n-el>
      </template>
      <n-descriptions
        v-if="detailCert"
        :column="1"
        label-placement="left"
        size="small"
        bordered
      >
        <n-descriptions-item label="状态">
          <n-tag
            size="small"
            :bordered="false"
            :type="
              detailCert.status === 'valid'
                ? 'success'
                : detailCert.status === 'expiring'
                  ? 'warning'
                  : detailCert.status === 'expired' || detailCert.status === 'error'
                    ? 'error'
                    : 'default'
            "
          >
            {{ certStatusLabel(detailCert.status) }}
          </n-tag>
        </n-descriptions-item>
        <n-descriptions-item label="证书来源">
          {{
            detailCert.cert_source === 'upload'
              ? '自定义上传（不自动续签）'
              : "自动签发（Let's Encrypt）"
          }}
        </n-descriptions-item>
        <n-descriptions-item label="SAN">
          <n-space :size="4" style="flex-wrap: wrap">
            <n-tag v-for="name in detailCert.san" :key="name" size="small" :bordered="false">
              {{ name }}
            </n-tag>
          </n-space>
        </n-descriptions-item>
        <n-descriptions-item label="颁发者">{{ detailCert.issuer ?? '—' }}</n-descriptions-item>
        <n-descriptions-item label="生效时间">
          {{ formatTime(detailCert.not_before) }}
        </n-descriptions-item>
        <n-descriptions-item label="到期时间">
          {{ formatTime(detailCert.not_after) }}
        </n-descriptions-item>
        <n-descriptions-item label="剩余天数">
          {{ detailCert.days_left === null ? '—' : `${detailCert.days_left} 天` }}
        </n-descriptions-item>
        <n-descriptions-item label="序列号">{{ detailCert.serial ?? '—' }}</n-descriptions-item>
        <n-descriptions-item :label="detailCert.cert_source === 'upload' ? '上传时间' : '上次续签'">
          {{ formatTime(detailCert.last_renew_at) }}
        </n-descriptions-item>
        <n-descriptions-item v-if="detailCert.last_error" label="最后错误">
          <n-el tag="span" class="error-text">{{ detailCert.last_error }}</n-el>
        </n-descriptions-item>
      </n-descriptions>
      <n-empty v-else-if="detailLoading" description="加载中…" />
    </n-modal>

    <!-- 上传 / 替换自定义证书 -->
    <n-modal
      :show="uploadTarget !== null"
      preset="card"
      style="width: 540px"
      @update:show="onUploadModalShow"
    >
      <template #header>
        <n-el tag="span" class="card-title">
          上传自定义证书 {{ uploadTarget?.domain ?? '' }}
          <InfoTip
            text="上传后会覆盖该域名当前的证书文件，并把证书方式切换为「自定义上传」——不会自动续签，到期前需要重新上传。&#10;证书 SAN 需覆盖主域名与附加域名（支持 *.example.com）；私钥支持 PKCS#8 / PKCS#1 / SEC1，并会校验证书与私钥是否匹配，校验失败不会改动现有证书。"
          />
        </n-el>
      </template>
      <n-el class="upload-block">
        <n-el class="upload-label">证书链（PEM，叶子证书在前）</n-el>
        <n-el class="upload-row">
          <n-button size="small" @click="uploadCertFileInput?.click()">选择证书文件</n-button>
          <n-text :depth="3" class="upload-name">
            {{ uploadCertFileName || '未选择（.pem / .crt）' }}
          </n-text>
          <input
            ref="uploadCertFileInput"
            class="file-input"
            type="file"
            accept=".pem,.crt,.cer,.txt"
            @change="readPemFile($event, 'cert', 'upload')"
          />
        </n-el>
      </n-el>
      <n-el class="upload-block">
        <n-el class="upload-label">私钥（PEM，PKCS#8 / PKCS#1 / SEC1）</n-el>
        <n-el class="upload-row">
          <n-button size="small" @click="uploadKeyFileInput?.click()">选择私钥文件</n-button>
          <n-text :depth="3" class="upload-name">
            {{ uploadKeyFileName || '未选择（.pem / .key）' }}
          </n-text>
          <input
            ref="uploadKeyFileInput"
            class="file-input"
            type="file"
            accept=".pem,.key,.txt"
            @change="readPemFile($event, 'key', 'upload')"
          />
        </n-el>
      </n-el>
      <template #footer>
        <n-space justify="end">
          <n-button @click="uploadTarget = null">取消</n-button>
          <n-button type="primary" :loading="uploading" @click="confirmUpload">上传并应用</n-button>
        </n-space>
      </template>
    </n-modal>

    <!-- 删除确认 -->
    <n-modal
      :show="deleteTarget !== null"
      preset="card"
      style="width: 420px"
      :title="`删除域名 ${deleteTarget?.domain ?? ''}`"
      @update:show="onDeleteModalShow"
    >
      <n-el tag="p" class="modal-text">删除后该域名不再出现在 frpc 配置中，确定继续吗？</n-el>
      <n-checkbox v-model:checked="deleteCerts">同时删除证书文件（不可恢复）</n-checkbox>
      <template #footer>
        <n-space justify="end">
          <n-button @click="deleteTarget = null">取消</n-button>
          <n-button type="error" :loading="deleting" @click="confirmDelete">删除</n-button>
        </n-space>
      </template>
    </n-modal>
  </n-el>
</template>

<style scoped>
.extra-domains {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  margin-top: 4px;
}

.card-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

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

.file-input {
  display: none;
}

.upload-row {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}

.upload-name {
  font-size: 12px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.upload-block {
  margin-bottom: 12px;
}

.upload-label {
  margin-bottom: 6px;
  font-size: 13px;
  color: #4e5969;
}

.modal-text {
  margin: 0 0 12px;
  line-height: 1.65;
}

.modal-warn {
  margin: 0;
  line-height: 1.65;
  color: #d03050;
}

.error-text {
  color: #d03050;
  word-break: break-word;
}

.summary-row {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  margin-bottom: 14px;
}

.chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 3px 10px;
  border: 1px solid #e5e8ed;
  border-radius: 999px;
  background: #fafbfc;
  font-size: 12px;
  color: #4e5969;
}

.chip.meta {
  color: #86909c;
  background: transparent;
  border-style: dashed;
}

.chip-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: #c9cdd4;
}

.chip-dot.ok {
  background: #18a058;
}

.chip-dot.warn {
  background: #f0a020;
}

.chip-dot.danger {
  background: #d03050;
}

.chip-dot.info {
  background: #2080f0;
}

.chip-dot.muted {
  background: #c9cdd4;
}
</style>
