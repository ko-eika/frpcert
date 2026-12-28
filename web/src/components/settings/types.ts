/** 设置页表单与展示类型（供 Settings.vue 与 components/settings/* 共用）。 */

export interface SettingsFormState {
  acme: { email: string; staging: boolean }
  renew: { days_before: number | null; check_interval_minutes: number | null }
  notify: { webhook_url: string; clear: boolean; retention_days: number | null }
  cloud: {
    aliyun: { key: string; secret: string; clear: boolean }
    tencent: { secret_id: string; secret_key: string; clear: boolean }
  }
}

export interface CloudStatusView {
  aliyun: { ready: boolean; partial: boolean; sourceText: string }
  tencent: { ready: boolean; partial: boolean; sourceText: string }
}

export interface SettingsSavedState {
  email: string
  staging: boolean
  days_before: number | null
  check_interval_minutes: number | null
  retention_days: number | null
}
