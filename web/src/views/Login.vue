<script setup lang="ts">
import { reactive, ref } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import {
  NButton,
  NCard,
  NEl,
  NForm,
  NFormItem,
  NInput,
  useMessage,
} from 'naive-ui'
import { errorMessage } from '../api/http'
import { useAuthStore } from '../stores/auth'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const auth = useAuthStore()
const router = useRouter()
const route = useRoute()
const message = useMessage()

const form = reactive({ username: 'admin', password: '' })
const loading = ref(false)

async function submit() {
  if (loading.value) return
  if (!form.username.trim() || !form.password) {
    message.warning(t('请输入用户名和密码'))
    return
  }
  loading.value = true
  try {
    await auth.login(form.username.trim(), form.password)
    message.success(t('登录成功'))
    const redirect = typeof route.query.redirect === 'string' ? route.query.redirect : '/'
    await router.replace(redirect)
  } catch (error) {
    message.error(errorMessage(error, t('登录失败')))
  } finally {
    loading.value = false
  }
}
</script>

<template>
  <n-el class="login-page">
    <n-el class="login-box">
      <n-el class="login-brand">
        <n-el class="brand-logo" aria-hidden="true">
          <svg viewBox="0 0 24 24" class="brand-svg">
            <path d="M12 3l7 3v5c0 4.4-2.9 8.3-7 9.5C7.9 19.3 5 15.4 5 11V6l7-3z" />
            <path d="M9.2 12.2l2 2 3.8-4" />
          </svg>
        </n-el>
        <n-el class="brand-name">FrpCert</n-el>
        <n-el class="brand-tag">{{ $t('域名 · 证书 · HTTPS 隧道管理') }}</n-el>
      </n-el>

      <n-card class="login-card" :bordered="false">
        <n-form label-placement="top" @submit.prevent="submit">
          <n-form-item :label="$t('用户名')">
            <n-input
              v-model:value="form.username"
              placeholder="admin"
              autocomplete="username"
              :input-props="{ autocapitalize: 'off', autocorrect: 'off' }"
            />
          </n-form-item>
          <n-form-item :label="$t('密码')">
            <n-input
              v-model:value="form.password"
              type="password"
              show-password-on="click"
              :placeholder="$t('管理员密码')"
              autocomplete="current-password"
            />
          </n-form-item>
          <n-button type="primary" block attr-type="submit" :loading="loading" style="margin-top: 4px">
            {{ $t('登录') }}
          </n-button>
        </n-form>
      </n-card>

      <n-el class="login-foot">{{ $t('FrpCert 管理面板') }}</n-el>
    </n-el>
  </n-el>
</template>

<style scoped>
.login-page {
  min-height: 100vh;
  min-height: 100dvh;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 24px;
  background:
    radial-gradient(900px 480px at 50% -10%, color-mix(in srgb, var(--fc-primary) 14%, transparent) 0%, transparent 70%),
    var(--fc-bg);
}

.login-box {
  width: 380px;
  max-width: 100%;
}

.login-brand {
  display: flex;
  flex-direction: column;
  align-items: center;
  margin-bottom: 22px;
}

.brand-logo {
  width: 48px;
  height: 48px;
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 14px;
  background: linear-gradient(135deg, var(--fc-primary-hover) 0%, var(--fc-primary-deep) 100%);
  box-shadow: 0 8px 20px color-mix(in srgb, var(--fc-primary) 28%, transparent);
}

.brand-svg {
  width: 27px;
  height: 27px;
  fill: none;
  stroke: var(--fc-surface);
  stroke-width: 1.9;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.brand-name {
  margin-top: 12px;
  font-size: 22px;
  font-weight: 700;
  letter-spacing: 0.4px;
  color: var(--fc-text);
}

.brand-tag {
  margin-top: 4px;
  font-size: 13px;
  color: var(--fc-text-tertiary);
}

.login-card {
  box-shadow: 0 12px 32px var(--fc-shadow);
}

.login-foot {
  margin-top: 18px;
  text-align: center;
  font-size: 12px;
  color: var(--fc-text-placeholder);
}
</style>
