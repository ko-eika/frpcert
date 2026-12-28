import { i18n } from '../i18n'

/** 通用展示格式化工具（时间、证书状态文案）。 */

export function formatTime(iso: string | null | undefined): string {
  if (!iso) return '—'
  const date = new Date(iso)
  if (Number.isNaN(date.getTime())) return iso
  const pad = (value: number) => String(value).padStart(2, '0')
  return (
    `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ` +
    `${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`
  )
}

export function certStatusLabel(status: string): string {
  switch (status) {
    case 'valid':
      return i18n.global.t('有效')
    case 'expiring':
      return i18n.global.t('即将过期')
    case 'expired':
      return i18n.global.t('已过期')
    case 'error':
      return i18n.global.t('错误')
    case 'issuing':
      return i18n.global.t('签发中')
    default:
      return i18n.global.t('未签发')
  }
}
