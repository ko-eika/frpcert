<script setup lang="ts">
import { ref } from 'vue'
import { useMessage } from 'naive-ui'
import { errorMessage, http } from '../../api/http'
import type { DomainView } from '../../api/types'
import InfoTip from '../InfoTip.vue'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const emit = defineEmits<{ uploaded: [] }>()
const message = useMessage()

const uploadTarget = ref<DomainView | null>(null)
const uploadCertPem = ref('')
const uploadKeyPem = ref('')
const uploadCertFileName = ref('')
const uploadKeyFileName = ref('')
const uploadCertFileInput = ref<HTMLInputElement | null>(null)
const uploadKeyFileInput = ref<HTMLInputElement | null>(null)
const uploading = ref(false)
const MAX_PEM_BYTES = 256 * 1024

function open(row: DomainView) {
  uploadTarget.value = row
  uploadCertPem.value = ''
  uploadKeyPem.value = ''
  uploadCertFileName.value = ''
  uploadKeyFileName.value = ''
}

function onUploadModalShow(show: boolean) {
  if (!show) uploadTarget.value = null
}

async function readPemFile(event: Event, target: 'cert' | 'key') {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  if (file.size > MAX_PEM_BYTES) {
    message.warning(t('{0}文件过大（上限 256 KB）', [target === 'cert' ? '证书' : '私钥']))
    return
  }
  const text = await file.text()
  if (target === 'cert') {
    uploadCertPem.value = text
    uploadCertFileName.value = file.name
  } else {
    uploadKeyPem.value = text
    uploadKeyFileName.value = file.name
  }
}

async function confirmUpload() {
  const target = uploadTarget.value
  if (!target || uploading.value) return
  if (!uploadCertPem.value.trim() || !uploadKeyPem.value.trim()) {
    message.warning(t('请选择证书链（PEM）与私钥（PEM）文件'))
    return
  }
  uploading.value = true
  try {
    await http.put(`/domains/${target.id}/cert`, {
      cert_pem: uploadCertPem.value,
      key_pem: uploadKeyPem.value,
    })
    message.success(t('已上传 {0} 的自定义证书', [target.domain]))
    uploadTarget.value = null
    emit('uploaded')
  } catch (error) {
    message.error(errorMessage(error, t('上传证书失败')))
  } finally {
    uploading.value = false
  }
}

defineExpose({ open })
</script>

<template>
  <n-modal
    :show="uploadTarget !== null"
    preset="card"
    style="width: min(540px, calc(100vw - 24px))"
    @update:show="onUploadModalShow"
  >
    <template #header>
      <n-el tag="span" class="card-title">
        {{ $t('上传自定义证书') }} {{ uploadTarget?.domain ?? '' }}
        <InfoTip
          :text="$t('上传后会覆盖该域名当前的证书文件，并把证书方式切换为「自定义上传」——不会自动续签，到期前需要重新上传。\n证书 SAN 需覆盖主域名与附加域名（支持 *.example.com）；私钥支持 PKCS#8 / PKCS#1 / SEC1，并会校验证书与私钥是否匹配，校验失败不会改动现有证书。')"
        />
      </n-el>
    </template>
    <n-el class="upload-block">
      <n-el class="upload-label">{{ $t('证书链（PEM，叶子证书在前）') }}</n-el>
      <n-el class="upload-row">
        <n-button size="small" @click="uploadCertFileInput?.click()">{{ $t('选择证书文件') }}</n-button>
        <n-text :depth="3" class="upload-name">
          {{ uploadCertFileName || '未选择（.pem / .crt）' }}
        </n-text>
        <input
          ref="uploadCertFileInput"
          class="file-input"
          type="file"
          accept=".pem,.crt,.cer,.txt"
          @change="readPemFile($event, 'cert')"
        />
      </n-el>
    </n-el>
    <n-el class="upload-block">
      <n-el class="upload-label">{{ $t('私钥（PEM，PKCS#8 / PKCS#1 / SEC1）') }}</n-el>
      <n-el class="upload-row">
        <n-button size="small" @click="uploadKeyFileInput?.click()">{{ $t('选择私钥文件') }}</n-button>
        <n-text :depth="3" class="upload-name">
          {{ uploadKeyFileName || '未选择（.pem / .key）' }}
        </n-text>
        <input
          ref="uploadKeyFileInput"
          class="file-input"
          type="file"
          accept=".pem,.key,.txt"
          @change="readPemFile($event, 'key')"
        />
      </n-el>
    </n-el>
    <template #footer>
      <n-space justify="end">
        <n-button @click="uploadTarget = null">{{ $t('取消') }}</n-button>
        <n-button type="primary" :loading="uploading" @click="confirmUpload">{{ $t('上传并应用') }}</n-button>
      </n-space>
    </template>
  </n-modal>
</template>

<style scoped>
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
  color: var(--fc-text-secondary);
}
</style>
