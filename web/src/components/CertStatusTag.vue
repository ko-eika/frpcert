<script setup lang="ts">
import { computed } from 'vue'
import { NTag } from 'naive-ui'
import type { CertStatus } from '../api/types'

const props = defineProps<{ status: CertStatus }>()

const meta = computed<{ type: 'default' | 'success' | 'warning' | 'error' | 'info'; label: string }>(
  () => {
    switch (props.status) {
      case 'valid':
        return { type: 'success', label: '有效' }
      case 'expiring':
        return { type: 'warning', label: '即将过期' }
      case 'expired':
        return { type: 'error', label: '已过期' }
      case 'error':
        return { type: 'error', label: '错误' }
      case 'issuing':
        return { type: 'info', label: '签发中' }
      default:
        return { type: 'default', label: '未签发' }
    }
  },
)
</script>

<template>
  <n-tag size="small" :type="meta.type" :bordered="false">{{ meta.label }}</n-tag>
</template>
