<script setup lang="ts">
import {
  NEl,
  NTooltip,
} from 'naive-ui'

/**
 * 图标 + 悬浮说明：把页面上冗长的解释文字收进一个「?」图标里，
 * 鼠标悬停（或键盘聚焦）时再显示，避免页面被说明文字撑乱。
 */
const props = withDefaults(
  defineProps<{
    text: string
    size?: number
    placement?:
      | 'top'
      | 'top-start'
      | 'top-end'
      | 'bottom'
      | 'bottom-start'
      | 'bottom-end'
      | 'right'
      | 'left'
  }>(),
  { size: 15, placement: 'top' },
)
</script>

<template>
  <n-tooltip trigger="hover" :placement="props.placement" :style="{ maxWidth: '340px' }">
    <template #trigger>
      <n-el tag="span" class="info-tip" tabindex="0" role="note" :aria-label="props.text">
        <svg
          viewBox="0 0 24 24"
          :width="props.size"
          :height="props.size"
          aria-hidden="true"
          focusable="false"
        >
          <circle cx="12" cy="12" r="9" />
          <path d="M12 11.2v5.3" />
          <path d="M12 7.7h.01" />
        </svg>
      </n-el>
    </template>
    <n-el tag="span" class="info-tip-text">{{ props.text }}</n-el>
  </n-tooltip>
</template>

<style scoped>
.info-tip {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  color: var(--fc-text-placeholder);
  cursor: help;
  vertical-align: middle;
  line-height: 1;
  transition: color 0.15s ease;
}

.info-tip:hover,
.info-tip:focus-visible {
  color: var(--fc-primary);
  outline: none;
}

.info-tip svg {
  display: block;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.8;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.info-tip-text {
  display: block;
  font-size: 12.5px;
  line-height: 1.65;
  white-space: pre-line;
}
</style>
