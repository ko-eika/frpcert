<script setup lang="ts">
import type { SettingsView } from '../../api/types'
import type { CloudStatusView, SettingsFormState } from './types'

defineProps<{
  settings: SettingsView | null
  form: SettingsFormState
  cloudStatus: CloudStatusView | null
  loading: boolean
}>()
</script>

<template>
  <n-card :loading="loading && !settings">
    <template #header>
      <n-text class="card-title">{{ $t('云平台 API 凭证') }}</n-text>
    </template>

    <n-alert
      v-if="settings && !settings.env.cert_provider_ready"
      type="warning"
      :bordered="false"
      class="card-alert"
    >
      {{ $t('未配置凭证：自动签发与续签不可用。') }}
    </n-alert>

    <n-el class="provider-grid">
      <n-el class="cloud-provider">
        <n-el class="cloud-head">
          <n-el class="cloud-title">
            <n-text strong>{{ $t('阿里云') }}</n-text>
            <n-tag
              size="small"
              :bordered="false"
              :type="
                cloudStatus?.aliyun.ready
                  ? 'success'
                  : cloudStatus?.aliyun.partial
                    ? 'warning'
                    : 'default'
              "
            >
              {{
                cloudStatus?.aliyun.ready
                  ? '已配置'
                  : cloudStatus?.aliyun.partial
                    ? '只配置了一半'
                    : '未配置'
              }}
            </n-tag>
            <n-text v-if="cloudStatus?.aliyun.sourceText" depth="3" class="cloud-source">
              {{ cloudStatus.aliyun.sourceText }}
            </n-text>
          </n-el>
        </n-el>
        <n-form label-placement="top" class="cloud-form" :show-feedback="false">
          <n-el class="cloud-fields">
            <n-form-item label="AccessKey ID">
              <n-input
                v-model:value="form.cloud.aliyun.key"
                type="password"
                show-password-on="click"
                :disabled="form.cloud.aliyun.clear"
                :placeholder="settings?.env.ali_key_set ? '已配置（留空保持不变）' : '未配置'"
                clearable
              />
            </n-form-item>
            <n-form-item label="AccessKey Secret">
              <n-input
                v-model:value="form.cloud.aliyun.secret"
                type="password"
                show-password-on="click"
                :disabled="form.cloud.aliyun.clear"
                :placeholder="settings?.env.ali_secret_set ? '已配置（留空保持不变）' : '未配置'"
                clearable
              />
            </n-form-item>
          </n-el>
          <n-checkbox v-model:checked="form.cloud.aliyun.clear">
            {{ $t('清除已保存的阿里云凭证') }}
          </n-checkbox>
        </n-form>
      </n-el>

      <n-el class="cloud-provider">
        <n-el class="cloud-head">
          <n-el class="cloud-title">
            <n-text strong>{{ $t('腾讯云') }}</n-text>
            <n-tag
              size="small"
              :bordered="false"
              :type="
                cloudStatus?.tencent.ready
                  ? 'success'
                  : cloudStatus?.tencent.partial
                    ? 'warning'
                    : 'default'
              "
            >
              {{
                cloudStatus?.tencent.ready
                  ? '已配置'
                  : cloudStatus?.tencent.partial
                    ? '只配置了一半'
                    : '未配置'
              }}
            </n-tag>
            <n-text v-if="cloudStatus?.tencent.sourceText" depth="3" class="cloud-source">
              {{ cloudStatus.tencent.sourceText }}
            </n-text>
          </n-el>
        </n-el>
        <n-form label-placement="top" class="cloud-form" :show-feedback="false">
          <n-el class="cloud-fields">
            <n-form-item label="SecretId">
              <n-input
                v-model:value="form.cloud.tencent.secret_id"
                type="password"
                show-password-on="click"
                :disabled="form.cloud.tencent.clear"
                :placeholder="
                  settings?.env.tencent_secret_id_set ? '已配置（留空保持不变）' : '未配置'
                "
                clearable
              />
            </n-form-item>
            <n-form-item label="SecretKey">
              <n-input
                v-model:value="form.cloud.tencent.secret_key"
                type="password"
                show-password-on="click"
                :disabled="form.cloud.tencent.clear"
                :placeholder="
                  settings?.env.tencent_secret_key_set ? '已配置（留空保持不变）' : '未配置'
                "
                clearable
              />
            </n-form-item>
          </n-el>
          <n-checkbox v-model:checked="form.cloud.tencent.clear">
            {{ $t('清除已保存的腾讯云凭证') }}
          </n-checkbox>
        </n-form>
      </n-el>
    </n-el>
  </n-card>
</template>

<style scoped>
.card-alert {
  margin-bottom: 16px;
}

.provider-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 380px), 1fr));
  gap: 16px;
  align-items: start;
}

.cloud-provider {
  min-width: 0;
  padding: 14px 16px 16px;
  border: 1px solid var(--n-border-color, var(--fc-border-soft));
  border-radius: 10px;
  background: var(--n-body-color, var(--fc-surface-soft));
}

.cloud-head {
  margin-bottom: 10px;
}

.cloud-title {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  font-size: 14px;
  line-height: 1.4;
}

.cloud-source {
  font-size: 12px;
  font-weight: 400;
}

.cloud-fields {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
  margin-bottom: 4px;
}

@media (max-width: 640px) {
  .cloud-fields {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
