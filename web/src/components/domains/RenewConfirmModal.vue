<script setup lang="ts">
import { ref } from 'vue'
import { useMessage } from 'naive-ui'
import { errorMessage, http } from '../../api/http'
import type { DomainView } from '../../api/types'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const emit = defineEmits<{ renewed: [] }>()
const message = useMessage()

const renewTarget = ref<DomainView | null>(null)
const renewing = ref(false)

function open(row: DomainView) {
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
    message.success(t('已开始为 {0} 重新签发证书', [target.domain]))
    renewTarget.value = null
    emit('renewed')
  } catch (error) {
    message.error(errorMessage(error, t('触发续签失败')))
  } finally {
    renewing.value = false
  }
}

defineExpose({ open })
</script>

<template>
  <n-modal
    :show="renewTarget !== null"
    preset="card"
    style="width: min(460px, calc(100vw - 24px))"
    :title="`立即续签 ${renewTarget?.domain ?? ''}`"
    @update:show="onRenewModalShow"
  >
    <n-el tag="p" class="modal-text">
      {{ $t('将立即向 Let\'s Encrypt 重新签发一张证书（DNS-01 验证，只临时增删') }}
      <n-text code>_acme-challenge</n-text> {{ $t('的 TXT 记录），成功后自动重启 frpc。') }}
    </n-el>
    <n-el tag="p" class="modal-warn">{{ $t('Let\'s Encrypt 对同一域名有签发频率限制，非必要不要频繁续签。') }}</n-el>
    <template #footer>
      <n-space justify="end">
        <n-button @click="renewTarget = null">{{ $t('取消') }}</n-button>
        <n-button type="primary" :loading="renewing" @click="confirmRenew">{{ $t('确认续签') }}</n-button>
      </n-space>
    </template>
  </n-modal>
</template>

<style scoped>
.modal-text {
  margin: 0 0 12px;
  line-height: 1.65;
}

.modal-warn {
  margin: 0;
  line-height: 1.65;
  color: var(--fc-error);
}
</style>
