<script setup lang="ts">
import { computed, h, onMounted, onUnmounted, ref } from 'vue'
import { NButton, NSpace, NSwitch, NTag, NText, useMessage } from 'naive-ui'
import type { DataTableColumns } from 'naive-ui'
import { errorMessage, http } from '../api/http'
import type { DomainPayload, DomainView } from '../api/types'
import CertDetailModal from '../components/domains/CertDetailModal.vue'
import DeleteDomainModal from '../components/domains/DeleteDomainModal.vue'
import DomainFormDrawer from '../components/domains/DomainFormDrawer.vue'
import DomainTargetsDrawer from '../components/domains/DomainTargetsDrawer.vue'
import RenewConfirmModal from '../components/domains/RenewConfirmModal.vue'
import UploadCertModal from '../components/domains/UploadCertModal.vue'
import CertStatusTag from '../components/CertStatusTag.vue'
import InfoTip from '../components/InfoTip.vue'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const message = useMessage()
const domains = ref<DomainView[]>([])
const loading = ref(false)
const loadError = ref('')
let timer: number | undefined
let fastTimers: number[] = []

const formDrawer = ref<InstanceType<typeof DomainFormDrawer> | null>(null)
const targetsDrawer = ref<InstanceType<typeof DomainTargetsDrawer> | null>(null)
const uploadModal = ref<InstanceType<typeof UploadCertModal> | null>(null)
const certDetailModal = ref<InstanceType<typeof CertDetailModal> | null>(null)
const renewModal = ref<InstanceType<typeof RenewConfirmModal> | null>(null)
const deleteModal = ref<InstanceType<typeof DeleteDomainModal> | null>(null)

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
    loadError.value = errorMessage(error, t('加载域名列表失败'))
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

/** 证书签发 / 上传 / 续签后：立即刷新并安排快速轮询 */
function refreshAfterCertChange() {
  void refresh(true)
  scheduleFastRefresh()
}

function dnsProviderLabel(value: string | undefined): string {
  return value === 'tencent' ? '腾讯云 DNSPod' : '阿里云云解析'
}

function toPayload(row: DomainView): DomainPayload {
  return {
    domain: row.domain,
    extra_domains: row.extra_domains,
    proxy_name: row.proxy_name,
    local_addr: row.local_addr,
    host_header_rewrite: row.host_header_rewrite,
    dns_provider: (row.dns_provider || 'aliyun') as DomainPayload['dns_provider'],
    enabled: row.enabled,
  }
}

async function toggleEnabled(row: DomainView, enabled: boolean) {
  try {
    await http.put(`/domains/${row.id}`, { ...toPayload(row), enabled })
    message.success(enabled ? t('已启用 {0}', [row.domain]) : t('已停用 {0}', [row.domain]))
  } catch (error) {
    message.error(errorMessage(error, t('切换启用状态失败')))
  } finally {
    await refresh(true)
  }
}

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
                  'overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--fc-error)',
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
              onClick: () => renewModal.value?.open(row),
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
            onClick: () => uploadModal.value?.open(row),
          },
          { default: () => '上传' },
        ),
        h(
          NButton,
          { size: 'tiny', onClick: () => certDetailModal.value?.open(row) },
          { default: () => '详情' },
        ),
        h(
          NButton,
          {
            size: 'tiny',
            title: '管理证书同步目标（阿里云 / 腾讯云 CDN、SLB、CLB）',
            onClick: () => void targetsDrawer.value?.open(row),
          },
          { default: () => '同步' },
        ),
        h(
          NButton,
          { size: 'tiny', onClick: () => formDrawer.value?.openEdit(row) },
          { default: () => '编辑' },
        ),
        h(
          NButton,
          { size: 'tiny', type: 'error', ghost: true, onClick: () => deleteModal.value?.open(row) },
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
          {{ $t('域名列表') }}
          <InfoTip
            :text="$t('每个域名会生成一个 frpc 的 HTTPS 代理（默认名 web-&lt;id&gt;，可在编辑里自定义代理名称），把 frps 收到的 HTTPS 流量转发到填写的后端地址。\n证书可由 FrpCert 自动签发（Let\'s Encrypt + 阿里云 / 腾讯云 DNS-01），也可以上传自己的证书；证书更新后可自动同步到阿里云 / 腾讯云 CDN、SLB、CLB。\n行内「同步」可管理该域名的证书同步目标。')"
          />
        </n-el>
      </template>
      <template #header-extra>
        <n-el class="card-actions">
          <n-button quaternary size="small" :loading="loading" @click="refresh()">{{ $t('刷新') }}</n-button>
          <n-button type="primary" @click="formDrawer?.openCreate()">{{ $t('新增域名') }}</n-button>
        </n-el>
      </template>

      <n-alert v-if="loadError" type="error" :title="loadError" style="margin-bottom: 16px" />

      <n-el v-if="domains.length > 0" class="summary-row">
        <n-el tag="span" class="chip"><i class="chip-dot ok"></i>{{ $t('有效') }} {{ summary.valid }}</n-el>
        <n-el tag="span" class="chip"><i class="chip-dot warn"></i>{{ $t('即将过期') }} {{ summary.expiring }}</n-el>
        <n-el tag="span" class="chip"><i class="chip-dot danger"></i>{{ $t('异常') }} {{ summary.bad }}</n-el>
        <n-el tag="span" v-if="summary.issuing > 0" class="chip">
          <i class="chip-dot info"></i>{{ $t('签发中') }} {{ summary.issuing }}
        </n-el>
        <n-el tag="span" v-if="summary.missing > 0" class="chip">
          <i class="chip-dot muted"></i>{{ $t('未签发') }} {{ summary.missing }}
        </n-el>
        <n-el tag="span" class="chip meta">{{ $t('共') }} {{ summary.total }} {{ $t('个 · 已启用') }} {{ summary.enabled }}</n-el>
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
          <n-empty :description="$t('还没有域名，点右上角「新增域名」开始')" />
        </template>
      </n-data-table>
    </n-card>

    <DomainFormDrawer ref="formDrawer" @saved="refreshAfterCertChange" />
    <DomainTargetsDrawer ref="targetsDrawer" @changed="refresh(true)" />
    <UploadCertModal ref="uploadModal" @uploaded="refreshAfterCertChange" />
    <CertDetailModal ref="certDetailModal" />
    <RenewConfirmModal ref="renewModal" @renewed="refreshAfterCertChange" />
    <DeleteDomainModal ref="deleteModal" @deleted="refresh(true)" />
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
  border: 1px solid var(--fc-border);
  border-radius: 999px;
  background: var(--fc-surface-soft);
  font-size: 12px;
  color: var(--fc-text-secondary);
}

.chip.meta {
  color: var(--fc-text-tertiary);
  background: transparent;
  border-style: dashed;
}

.chip-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--fc-border-strong);
}

.chip-dot.ok {
  background: var(--fc-primary);
}

.chip-dot.warn {
  background: var(--fc-warning);
}

.chip-dot.danger {
  background: var(--fc-error);
}

.chip-dot.info {
  background: var(--fc-info);
}

.chip-dot.muted {
  background: var(--fc-border-strong);
}
</style>
