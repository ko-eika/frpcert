<script setup lang="ts">
import { ref } from 'vue'
import { useMessage } from 'naive-ui'
import { errorMessage, http } from '../../api/http'
import type { CertInfo, DomainView } from '../../api/types'
import { certStatusLabel, formatTime } from '../../utils/format'
import InfoTip from '../InfoTip.vue'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const message = useMessage()

const detailOpen = ref(false)
const detailLoading = ref(false)
const detailDomain = ref<DomainView | null>(null)
const detailCert = ref<CertInfo | null>(null)

function statusTagType(status: string): 'success' | 'warning' | 'error' | 'default' {
  if (status === 'valid') return 'success'
  if (status === 'expiring') return 'warning'
  if (status === 'expired' || status === 'error') return 'error'
  return 'default'
}

async function open(row: DomainView) {
  detailDomain.value = row
  detailCert.value = null
  detailOpen.value = true
  detailLoading.value = true
  try {
    const { data } = await http.get<CertInfo>(`/domains/${row.id}/cert`)
    detailCert.value = data
  } catch (error) {
    message.error(errorMessage(error, t('获取证书详情失败')))
    detailOpen.value = false
  } finally {
    detailLoading.value = false
  }
}

defineExpose({ open })
</script>

<template>
  <n-modal v-model:show="detailOpen" preset="card" style="width: min(580px, calc(100vw - 24px))">
    <template #header>
      <n-el tag="span" class="card-title">
        {{ $t('证书详情') }} {{ detailDomain?.domain ?? '' }}
        <InfoTip :text="$t('证书信息读取自 certs/&lt;域名&gt;/cert.pem；私钥不会通过任何接口返回。')" />
      </n-el>
    </template>
    <n-descriptions v-if="detailCert" :column="1" label-placement="left" size="small" bordered>
      <n-descriptions-item :label="$t('状态')">
        <n-tag size="small" :bordered="false" :type="statusTagType(detailCert.status)">
          {{ certStatusLabel(detailCert.status) }}
        </n-tag>
      </n-descriptions-item>
      <n-descriptions-item :label="$t('证书来源')">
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
      <n-descriptions-item :label="$t('颁发者')">{{ detailCert.issuer ?? '—' }}</n-descriptions-item>
      <n-descriptions-item :label="$t('生效时间')">
        {{ formatTime(detailCert.not_before) }}
      </n-descriptions-item>
      <n-descriptions-item :label="$t('到期时间')">
        {{ formatTime(detailCert.not_after) }}
      </n-descriptions-item>
      <n-descriptions-item :label="$t('剩余天数')">
        {{ detailCert.days_left === null ? '—' : `${detailCert.days_left} 天` }}
      </n-descriptions-item>
      <n-descriptions-item :label="$t('序列号')">{{ detailCert.serial ?? '—' }}</n-descriptions-item>
      <n-descriptions-item :label="detailCert.cert_source === 'upload' ? '上传时间' : '上次续签'">
        {{ formatTime(detailCert.last_renew_at) }}
      </n-descriptions-item>
      <n-descriptions-item v-if="detailCert.last_error" :label="$t('最后错误')">
        <n-el tag="span" class="error-text">{{ detailCert.last_error }}</n-el>
      </n-descriptions-item>
    </n-descriptions>
    <n-empty v-else-if="detailLoading" :description="$t('加载中…')" />
  </n-modal>
</template>

<style scoped>
.error-text {
  color: var(--fc-error);
  word-break: break-word;
}
</style>
