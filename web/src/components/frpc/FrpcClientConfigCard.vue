<script setup lang="ts">
import { reactive, ref, onMounted } from 'vue'
import { useMessage } from 'naive-ui'
import { errorMessage, http } from '../../api/http'
import type { SettingsView } from '../../api/types'
import { useFrpcConfig } from '../../stores/frpc'
import InfoTip from '../InfoTip.vue'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const emit = defineEmits<{ saved: []; openConfig: [] }>()
const message = useMessage()
const { configLoading, loadConfig } = useFrpcConfig()

const settingsLoading = ref(true)
const saving = ref(false)
const loadError = ref('')
const showAdvanced = ref(true)
const form = reactive({
  server_addr: '',
  server_port: 7000 as number | null,
  auth_token: '',
  auth_token_set: false,
  login_fail_exit: false,
  user: '',
  protocol: 'tcp',
  pool_count: 0 as number | null,
  tcp_mux: true,
  heartbeat_interval: 30 as number | null,
  heartbeat_timeout: 90 as number | null,
  tls_enable: true,
  log_level: 'info',
  log_to: '',
  log_max_days: 3 as number | null,
  log_disable_print_color: false,
})

const protocolOptions = [
  { label: 'TCP（默认）', value: 'tcp' },
  { label: 'KCP', value: 'kcp' },
  { label: 'QUIC', value: 'quic' },
  { label: 'WebSocket', value: 'websocket' },
  { label: 'WSS', value: 'wss' },
]

const logLevelOptions = [
  { label: 'trace', value: 'trace' },
  { label: 'debug', value: 'debug' },
  { label: 'info（默认）', value: 'info' },
  { label: 'warn', value: 'warn' },
  { label: 'error', value: 'error' },
]

function fillForm(data: SettingsView) {
  form.server_addr = data.frps.server_addr
  form.server_port = data.frps.server_port
  form.auth_token = ''
  form.auth_token_set = data.frps.auth_token_set
  form.login_fail_exit = data.frps.login_fail_exit
  form.user = data.frpc.user
  form.protocol = data.frpc.transport.protocol
  form.pool_count = data.frpc.transport.pool_count
  form.tcp_mux = data.frpc.transport.tcp_mux
  form.heartbeat_interval = data.frpc.transport.heartbeat_interval
  form.heartbeat_timeout = data.frpc.transport.heartbeat_timeout
  form.tls_enable = data.frpc.transport.tls_enable
  form.log_level = data.frpc.log.level
  form.log_to = data.frpc.log.to
  form.log_max_days = data.frpc.log.max_days
  form.log_disable_print_color = data.frpc.log.disable_print_color
}

async function reloadSettings(showSpinner = true) {
  if (showSpinner) settingsLoading.value = true
  try {
    const { data } = await http.get<SettingsView>('/settings')
    fillForm(data)
    loadError.value = ''
  } catch (error) {
    loadError.value = errorMessage(error, t('加载设置失败'))
  } finally {
    if (showSpinner) settingsLoading.value = false
  }
}

async function saveConfig() {
  if (saving.value) return
  if (form.server_port === null) {
    message.warning(t('请填写 frps 控制端口'))
    return
  }
  if (
    form.pool_count === null ||
    form.heartbeat_interval === null ||
    form.heartbeat_timeout === null
  ) {
    message.warning(t('请填写完整的传输配置（连接池大小 / 心跳间隔 / 心跳超时）'))
    return
  }
  if (form.log_max_days === null) {
    message.warning(t('请填写日志保留天数'))
    return
  }
  saving.value = true
  try {
    const { data } = await http.put<SettingsView>('/settings', {
      frps: {
        server_addr: form.server_addr,
        server_port: form.server_port,
        auth_token: form.auth_token,
        login_fail_exit: form.login_fail_exit,
      },
      frpc: {
        user: form.user,
        transport: {
          protocol: form.protocol,
          pool_count: form.pool_count,
          tcp_mux: form.tcp_mux,
          heartbeat_interval: form.heartbeat_interval,
          heartbeat_timeout: form.heartbeat_timeout,
          tls_enable: form.tls_enable,
        },
        log: {
          level: form.log_level,
          to: form.log_to,
          max_days: form.log_max_days,
          disable_print_color: form.log_disable_print_color,
        },
      },
    })
    fillForm(data)
    message.success(t('客户端配置已保存，正在应用配置'))
    emit('saved')
  } catch (error) {
    message.error(errorMessage(error, t('保存客户端配置失败')))
  } finally {
    saving.value = false
  }
}

onMounted(() => {
  void reloadSettings()
})

defineExpose({ reloadSettings })
</script>

<template>
  <n-card :loading="settingsLoading">
    <template #header>
      <n-el tag="span" class="card-title">
        {{ $t('frpc 客户端配置') }}
        <InfoTip
          :text="$t('对应 frpc.toml 的全局配置：frps 连接、认证、传输与日志。\n保存后自动执行 frpc verify → 备份 frpc.toml.bak → 原子替换；若同时只改了代理会热重载，否则重启 frpc。\n也可以点右上角「frpc.toml」直接查看 / 编辑整份配置并解析回此表单。')"
        />
      </n-el>
    </template>
    <template #header-extra>
      <n-el class="card-actions">
        <n-button
          quaternary
          size="small"
          :loading="configLoading"
          :title="$t('查看 / 编辑 frpc.toml')"
          @click="emit('openConfig')"
        >
          frpc.toml
        </n-button>
        <n-button quaternary size="small" :loading="configLoading" @click="loadConfig()">
          {{ $t('刷新') }}
        </n-button>
      </n-el>
    </template>

    <n-alert v-if="loadError" type="error" :title="loadError" style="margin-bottom: 14px" />

    <n-form label-placement="top" @submit.prevent="saveConfig">
      <n-el class="section">
        <n-el class="section-title">
          {{ $t('连接 frps') }}
          <InfoTip
            :text="$t('serverPort 是 frpc → frps 的控制端口；HTTPS 访问端口由 frps 服务端的 vhostHTTPSPort（通常 443）决定。\n每个域名的后端地址请到「域名管理」填写 localAddr。')"
          />
        </n-el>
        <n-el class="form-grid">
          <n-form-item>
            <template #label>
              {{ $t('服务器地址（serverAddr）') }}
              <InfoTip :text="$t('frps 的域名或 IP，不带协议和端口')" />
            </template>
            <n-input v-model:value="form.server_addr" :placeholder="$t('frps.example.com 或 IP')" />
          </n-form-item>
          <n-form-item>
            <template #label>
              {{ $t('控制端口（serverPort）') }}
              <InfoTip :text="$t('frps 的 bindPort，默认 7000')" />
            </template>
            <n-input-number
              v-model:value="form.server_port"
              :min="1"
              :max="65535"
              :show-button="false"
              style="width: 100%"
            />
          </n-form-item>
        </n-el>
        <n-el class="form-grid two">
          <n-form-item>
            <template #label>
              {{ $t('认证 token（auth.token）') }}
              <InfoTip :text="$t('token 只写不读；配置展示与复制里会脱敏为 &lt;redacted&gt;')" />
            </template>
            <n-input
              v-model:value="form.auth_token"
              type="password"
              show-password-on="click"
              :placeholder="form.auth_token_set ? '已设置，留空表示不修改' : '未设置'"
              autocomplete="new-password"
            />
          </n-form-item>
          <n-form-item>
            <template #label>
              {{ $t('用户名（user，可选）') }}
              <InfoTip text="设置后代理名会变为 {user}.web-&lt;id&gt;，多客户端共用 frps 时便于区分" />
            </template>
            <n-input v-model:value="form.user" :placeholder="$t('例如 team-a，留空表示不设置')" />
          </n-form-item>
        </n-el>

        <n-el class="option-row">
          <n-el class="option-main">
            <n-el class="option-title">
              {{ $t('连接 frps 失败时退出') }} <n-text code>loginFailExit</n-text>
              <InfoTip
                :text="$t('关闭（推荐）：首次连接失败后 frpc 会持续重试，由 FrpCert 守护进程管理。\n开启：首次连接失败即退出，守护进程会按退避策略重启。')"
              />
            </n-el>
          </n-el>
          <n-switch v-model:value="form.login_fail_exit" />
        </n-el>
      </n-el>

      <n-el class="section-divider"></n-el>

      <n-el class="section">
        <n-el class="section-head">
          <n-el class="section-title">
            {{ $t('传输与日志（高级）') }}
            <InfoTip :text="$t('对应 frpc.toml 的 transport.* 与 log.*；只有非默认值才会写入配置文件。')" />
          </n-el>
          <n-button quaternary size="tiny" @click="showAdvanced = !showAdvanced">
            {{ showAdvanced ? '收起' : '展开' }}
          </n-button>
        </n-el>

        <template v-if="showAdvanced">
          <n-el class="form-grid two even">
            <n-form-item>
              <template #label>
                {{ $t('传输协议（transport.protocol）') }}
                <InfoTip :text="$t('需与 frps 的 transport.protocol 一致；默认 tcp')" />
              </template>
              <n-select v-model:value="form.protocol" :options="protocolOptions" />
            </n-form-item>
            <n-form-item>
              <template #label>
                {{ $t('连接池大小（transport.poolCount）') }}
                <InfoTip :text="$t('默认 0（不启用连接池）')" />
              </template>
              <n-input-number
                v-model:value="form.pool_count"
                :min="0"
                :max="1000"
                :show-button="false"
                style="width: 100%"
              />
            </n-form-item>
          </n-el>
          <n-el class="form-grid two even">
            <n-form-item>
              <template #label>
                {{ $t('心跳间隔（transport.heartbeatInterval）') }}
                <InfoTip :text="$t('单位秒，默认 30；-1 表示禁用（启用 tcpMux 时可按官方建议关闭）')" />
              </template>
              <n-input-number
                v-model:value="form.heartbeat_interval"
                :min="-1"
                :max="3600"
                :show-button="false"
                style="width: 100%"
              />
            </n-form-item>
            <n-form-item>
              <template #label>
                {{ $t('心跳超时（transport.heartbeatTimeout）') }}
                <InfoTip :text="$t('单位秒，默认 90')" />
              </template>
              <n-input-number
                v-model:value="form.heartbeat_timeout"
                :min="1"
                :max="3600"
                :show-button="false"
                style="width: 100%"
              />
            </n-form-item>
          </n-el>

          <n-el class="option-grid">
            <n-el class="option-row compact">
              <n-el class="option-main">
                <n-el class="option-title">
                  {{ $t('启用 TLS') }} <n-text code>transport.tls.enable</n-text>
                  <InfoTip :text="$t('默认开启；关闭后 frpc 与 frps 之间不启用 TLS（仅建议内网调试时使用）。')" />
                </n-el>
              </n-el>
              <n-switch v-model:value="form.tls_enable" />
            </n-el>
            <n-el class="option-row compact">
              <n-el class="option-main">
                <n-el class="option-title">
                  {{ $t('TCP 多路复用') }} <n-text code>transport.tcpMux</n-text>
                  <InfoTip :text="$t('默认开启；关闭后每个代理使用独立的 TCP 连接。')" />
                </n-el>
              </n-el>
              <n-switch v-model:value="form.tcp_mux" />
            </n-el>
          </n-el>

          <n-el class="form-grid two even">
            <n-form-item>
              <template #label>
                {{ $t('日志级别（log.level）') }}
                <InfoTip :text="$t('默认 info；写入 frpc.toml 后重启 frpc 生效')" />
              </template>
              <n-select v-model:value="form.log_level" :options="logLevelOptions" />
            </n-form-item>
            <n-form-item>
              <template #label>
                {{ $t('日志保留天数（log.maxDays）') }}
                <InfoTip :text="$t('默认 3 天，只影响写入文件的日志')" />
              </template>
              <n-input-number
                v-model:value="form.log_max_days"
                :min="1"
                :max="365"
                :show-button="false"
                style="width: 100%"
              />
            </n-form-item>
          </n-el>
          <n-form-item>
            <template #label>
              {{ $t('日志文件（log.to，可选）') }}
              <InfoTip
                :text="$t('留空输出到控制台。\n相对路径相对 FrpCert 进程的工作目录；容器内建议写到数据目录下的绝对路径（如 /data/logs/frpc.log），并确保目录存在。')"
              />
            </template>
            <n-input
              v-model:value="form.log_to"
              :placeholder="$t('留空输出到控制台；例如 log/frpc.log 或 /data/logs/frpc.log')"
            />
          </n-form-item>
          <n-el class="option-row compact">
            <n-el class="option-main">
              <n-el class="option-title">
                {{ $t('禁用日志颜色') }} <n-text code>log.disablePrintColor</n-text>
                <InfoTip :text="$t('默认关闭；开启后日志不输出 ANSI 颜色（写入 log.disablePrintColor = true）。')" />
              </n-el>
            </n-el>
            <n-switch v-model:value="form.log_disable_print_color" />
          </n-el>
        </template>
        <n-el v-else class="advanced-summary">
          {{ $t('当前：协议') }} {{ form.protocol }} {{ $t('· 连接池') }} {{ form.pool_count ?? 0 }} ·
          {{ form.tls_enable ? 'TLS 开' : 'TLS 关' }} ·
          {{ form.tcp_mux ? 'tcpMux 开' : 'TCP 多路复用关' }} {{ $t('· 日志') }} {{ form.log_level
          }}{{ form.log_to ? ` → ${form.log_to}` : '' }}
        </n-el>
      </n-el>
    </n-form>

    <n-el class="card-footer">
      <n-el class="footer-actions">
        <n-button :disabled="settingsLoading" @click="reloadSettings()">{{ $t('重新加载') }}</n-button>
        <n-button type="primary" :loading="saving" :disabled="settingsLoading" @click="saveConfig">
          {{ $t('保存并应用') }}
        </n-button>
      </n-el>
    </n-el>
  </n-card>
</template>

<style scoped>
.card-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  justify-content: flex-end;
}

.section {
  display: flex;
  flex-direction: column;
}

.section-title {
  display: flex;
  align-items: center;
  font-size: 14px;
  font-weight: 600;
  color: var(--fc-text);
  margin-bottom: 12px;
}

.section-head {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
}

.option-title code {
  padding: 1px 4px;
  border-radius: 4px;
  background: var(--fc-neutral-overlay);
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 12px;
}

.section-divider {
  height: 1px;
  margin: 4px 0 16px;
  background: var(--fc-border-soft);
}

.form-grid {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 200px;
  gap: 0 16px;
}

.form-grid.two {
  grid-template-columns: minmax(0, 1.1fr) minmax(0, 1fr);
}

.form-grid.two.even {
  grid-template-columns: repeat(2, minmax(0, 1fr));
}

.option-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 20px;
  padding: 12px 14px;
  border: 1px solid var(--fc-border-soft);
  border-radius: 9px;
  background: var(--fc-surface-soft);
  margin-top: 4px;
}

.option-row.compact {
  align-items: flex-start;
  margin-top: 0;
  padding: 12px 14px;
  height: 100%;
}

.option-row.compact :deep(.n-switch) {
  margin-top: 2px;
}

.option-main {
  min-width: 0;
  flex: 1;
}

.option-title {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;
  font-size: 13px;
  font-weight: 500;
  color: var(--fc-text);
  line-height: 1.5;
}

.option-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 12px;
  margin-bottom: 16px;
}

.advanced-summary {
  padding: 10px 12px;
  border-radius: 8px;
  background: var(--fc-surface-muted);
  border: 1px solid var(--fc-border-soft);
  font-size: 12.5px;
  color: var(--fc-text-secondary);
  line-height: 1.6;
}

.card-footer {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 16px;
  flex-wrap: wrap;
  padding-top: 10px;
  margin-top: 4px;
  border-top: 1px solid var(--fc-divider);
}

.footer-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}

@media (max-width: 720px) {
  .form-grid,
  .form-grid.two,
  .form-grid.two.even,
  .option-grid {
    grid-template-columns: minmax(0, 1fr);
  }

  .option-row {
    align-items: flex-start;
  }
}
</style>
