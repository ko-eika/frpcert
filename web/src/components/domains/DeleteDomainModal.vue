<script setup lang="ts">
import { ref } from 'vue'
import { useMessage } from 'naive-ui'
import { errorMessage, http } from '../../api/http'
import type { DomainView } from '../../api/types'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const emit = defineEmits<{ deleted: [] }>()
const message = useMessage()

const deleteTarget = ref<DomainView | null>(null)
const deleteCerts = ref(false)
const deleting = ref(false)

function open(row: DomainView) {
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
    message.success(t('已删除 {0}', [target.domain]))
    deleteTarget.value = null
    emit('deleted')
  } catch (error) {
    message.error(errorMessage(error, t('删除失败')))
  } finally {
    deleting.value = false
  }
}

defineExpose({ open })
</script>

<template>
  <n-modal
    :show="deleteTarget !== null"
    preset="card"
    style="width: min(420px, calc(100vw - 24px))"
    :title="`删除域名 ${deleteTarget?.domain ?? ''}`"
    @update:show="onDeleteModalShow"
  >
    <n-el tag="p" class="modal-text">{{ $t('删除后该域名不再出现在 frpc 配置中，确定继续吗？') }}</n-el>
    <n-checkbox v-model:checked="deleteCerts">{{ $t('同时删除证书文件（不可恢复）') }}</n-checkbox>
    <template #footer>
      <n-space justify="end">
        <n-button @click="deleteTarget = null">{{ $t('取消') }}</n-button>
        <n-button type="error" :loading="deleting" @click="confirmDelete">{{ $t('删除') }}</n-button>
      </n-space>
    </template>
  </n-modal>
</template>

<style scoped>
.modal-text {
  margin: 0 0 12px;
  line-height: 1.65;
}
</style>
