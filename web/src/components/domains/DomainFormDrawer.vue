<script setup lang="ts">
import { computed, reactive, ref } from 'vue'
import { useMessage } from 'naive-ui'
import { errorMessage, http } from '../../api/http'
import type { CertSource, DnsProvider, DomainPayload, DomainView } from '../../api/types'
import InfoTip from '../InfoTip.vue'
import { useI18n } from 'vue-i18n'
const { t } = useI18n()

const emit = defineEmits<{ saved: [] }>()
const message = useMessage()

const drawerOpen = ref(false)
const editingId = ref<number | null>(null)
const saving = ref(false)
const form = reactive<DomainPayload>({
  domain: '',
  extra_domains: '',
  proxy_name: '',
  local_addr: '',
  host_header_rewrite: '',
  dns_provider: 'aliyun',
  enabled: true,
})

/** 自定义上传证书的文件读取（新增抽屉内） */
const certFileInput = ref<HTMLInputElement | null>(null)
const keyFileInput = ref<HTMLInputElement | null>(null)
const MAX_PEM_BYTES = 256 * 1024

const certSource = ref<CertSource>('acme')
const certPem = ref('')
const keyPem = ref('')
const certFileName = ref('')
const keyFileName = ref('')
const editingCertSource = ref<CertSource>('acme')
const switchToAcme = ref(false)

/** 只有该域名使用（或即将改回）自动签发时才需要选 DNS 服务商 */
const showDnsProvider = computed(() => {
  if (editingId.value === null) return certSource.value === 'acme'
  return editingCertSource.value === 'acme' || switchToAcme.value
})

const proxyNameTip = computed(() => {
  const fallback = editingId.value === null ? 'web-<ID>' : `web-${editingId.value}`
  return (
    `写入 frpc.toml 的 [[proxies]] name，frps 面板与日志里显示的代理名。\n` +
    `留空（或保持默认 ${fallback}）表示按域名 ID 自动生成；` +
    '自定义只能包含字母、数字、下划线、连字符和点，且不能是 web-<数字>，也不能与其它域名或自定义代理重名。'
  )
})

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
    certPem.value = text
    certFileName.value = file.name
  } else {
    keyPem.value = text
    keyFileName.value = file.name
  }
}

function resetCreateCertFields() {
  certSource.value = 'acme'
  certPem.value = ''
  keyPem.value = ''
  certFileName.value = ''
  keyFileName.value = ''
}

function openCreate() {
  editingId.value = null
  Object.assign(form, {
    domain: '',
    extra_domains: '',
    proxy_name: '',
    local_addr: '',
    host_header_rewrite: '',
    dns_provider: 'aliyun',
    enabled: true,
  })
  resetCreateCertFields()
  editingCertSource.value = 'acme'
  switchToAcme.value = false
  drawerOpen.value = true
}

function openEdit(row: DomainView) {
  editingId.value = row.id
  Object.assign(form, toPayload(row))
  resetCreateCertFields()
  editingCertSource.value = row.cert.cert_source
  switchToAcme.value = false
  drawerOpen.value = true
}

function toPayload(row: DomainView): DomainPayload {
  return {
    domain: row.domain,
    extra_domains: row.extra_domains,
    proxy_name: row.proxy_name,
    local_addr: row.local_addr,
    host_header_rewrite: row.host_header_rewrite,
    dns_provider: (row.dns_provider || 'aliyun') as DnsProvider,
    enabled: row.enabled,
  }
}

async function save() {
  if (saving.value) return
  if (!form.domain.trim()) {
    message.warning(t('请输入主域名'))
    return
  }
  if (!form.local_addr.trim()) {
    message.warning(t('请输入后端地址（host:port）'))
    return
  }
  if (editingId.value === null && certSource.value === 'upload') {
    if (!certPem.value.trim() || !keyPem.value.trim()) {
      message.warning(t('请选择证书链（PEM）与私钥（PEM）文件'))
      return
    }
  }
  saving.value = true
  try {
    const payload: DomainPayload = { ...form }
    if (editingId.value === null) {
      payload.cert_source = certSource.value
      if (certSource.value === 'upload') {
        payload.cert_pem = certPem.value
        payload.key_pem = keyPem.value
      }
      await http.post('/domains', payload)
      message.success(
        certSource.value === 'upload'
          ? '域名已添加，自定义证书已保存'
          : '域名已添加，证书签发已开始（已配置凭证时）',
      )
    } else {
      if (editingCertSource.value === 'upload' && switchToAcme.value) {
        payload.cert_source = 'acme'
      }
      await http.put(`/domains/${editingId.value}`, payload)
      message.success(
        editingCertSource.value === 'upload' && switchToAcme.value
          ? '已保存，证书方式改为自动签发'
          : '修改已保存',
      )
    }
    drawerOpen.value = false
    emit('saved')
  } catch (error) {
    message.error(errorMessage(error, t('保存失败')))
  } finally {
    saving.value = false
  }
}

defineExpose({ openCreate, openEdit })
</script>

<template>
  <n-drawer v-model:show="drawerOpen" width="min(480px, 100vw)" placement="right">
    <n-drawer-content :title="editingId === null ? '新增域名' : '编辑域名'" closable>
      <n-form label-placement="top" @submit.prevent="save">
        <n-form-item required>
          <template #label>
            {{ $t('主域名') }}
            <InfoTip :text="$t('证书的主域名，例如 app.example.com；同一域名只能添加一次。')" />
          </template>
          <n-input v-model:value="form.domain" placeholder="app.example.com" />
        </n-form-item>

        <n-form-item>
          <template #label>
            {{ $t('附加域名（选填）') }}
            <InfoTip :text="$t('逗号分隔，会作为证书的附加 SAN；可含泛域名 *.example.com。')" />
          </template>
          <n-input
            v-model:value="form.extra_domains"
            placeholder="*.example.com, www.example.com"
          />
        </n-form-item>

        <n-form-item required>
          <template #label>
            {{ $t('后端地址') }}
            <InfoTip :text="$t('frpc 的 https2http 插件转发到的本机地址（host:port）。')" />
          </template>
          <n-input v-model:value="form.local_addr" placeholder="127.0.0.1:8080" />
        </n-form-item>

        <n-form-item>
          <template #label>
            {{ $t('代理名称（选填）') }}
            <InfoTip :text="proxyNameTip" />
          </template>
          <n-input
            v-model:value="form.proxy_name"
            :placeholder="
              editingId === null ? '留空则自动生成 web-<ID>' : `留空则自动生成 web-${editingId}`
            "
          />
        </n-form-item>

        <n-form-item>
          <template #label>
            {{ $t('Host 改写（选填）') }}
            <InfoTip :text="$t('留空则不改写 Host；填写后 frpc 会把请求头 Host 改成该值。')" />
          </template>
          <n-input v-model:value="form.host_header_rewrite" :placeholder="$t('留空则不改写 Host')" />
        </n-form-item>

        <n-form-item v-if="editingId === null">
          <template #label>
            {{ $t('证书方式') }}
            <InfoTip
              :text="
                certSource === 'upload'
                  ? '使用自己上传的证书链与私钥，不会自动续签，到期前需重新上传。\n证书链 PEM 需叶子证书在前（可含中间证书），SAN 必须覆盖主域名与附加域名（支持 *.example.com）；私钥支持 PKCS#8 / PKCS#1 / SEC1，并会校验证书与私钥是否匹配。'
                  : '保存后按「系统设置」的策略自动申请证书（需先在「系统设置 → 云平台 API 凭证」配置所选 DNS 服务商的凭证）。'
              "
            />
          </template>
          <n-space vertical style="width: 100%">
            <n-radio-group v-model:value="certSource" size="small">
              <n-radio-button value="acme">{{ $t('自动签发（Let\'s Encrypt）') }}</n-radio-button>
              <n-radio-button value="upload">{{ $t('自定义上传') }}</n-radio-button>
            </n-radio-group>
            <template v-if="certSource === 'upload'">
              <n-el class="upload-row">
                <n-button size="small" @click="certFileInput?.click()">{{ $t('选择证书文件') }}</n-button>
                <n-text :depth="3" class="upload-name">
                  {{ certFileName || '未选择（PEM / CRT）' }}
                </n-text>
                <input
                  ref="certFileInput"
                  class="file-input"
                  type="file"
                  accept=".pem,.crt,.cer,.txt"
                  @change="readPemFile($event, 'cert')"
                />
              </n-el>
              <n-el class="upload-row">
                <n-button size="small" @click="keyFileInput?.click()">{{ $t('选择私钥文件') }}</n-button>
                <n-text :depth="3" class="upload-name">
                  {{ keyFileName || '未选择（PEM / KEY）' }}
                </n-text>
                <input
                  ref="keyFileInput"
                  class="file-input"
                  type="file"
                  accept=".pem,.key,.txt"
                  @change="readPemFile($event, 'key')"
                />
              </n-el>
            </template>
          </n-space>
        </n-form-item>

        <n-form-item v-if="editingId !== null && editingCertSource === 'upload'">
          <template #label>
            {{ $t('证书方式') }}
            <InfoTip :text="$t('当前使用自定义上传证书，不会自动续签；可在列表点「上传」重新上传。')" />
          </template>
          <n-checkbox v-model:checked="switchToAcme">{{ $t('保存时改为自动签发（Let\'s Encrypt）') }}</n-checkbox>
        </n-form-item>

        <n-form-item v-if="showDnsProvider">
          <template #label>
            {{ $t('DNS 服务商') }}
            <InfoTip
              :text="$t('自动签发（DNS-01 验证）时用于临时增删 _acme-challenge TXT 记录的服务商。\n阿里云云解析需要阿里云 RAM AK/SK（仅 DNS 权限）；腾讯云 DNSPod 需要腾讯云 SecretId / SecretKey——在「系统设置 → 云平台 API 凭证」里填写（也可用 .env 兜底）。\n仅影响证书签发，与行内「同步」里部署证书的云平台无关。')"
            />
          </template>
          <n-radio-group v-model:value="form.dns_provider" size="small">
            <n-radio-button value="aliyun">{{ $t('阿里云云解析') }}</n-radio-button>
            <n-radio-button value="tencent">{{ $t('腾讯云 DNSPod') }}</n-radio-button>
          </n-radio-group>
        </n-form-item>

        <n-form-item :label="$t('启用')">
          <n-switch v-model:value="form.enabled" />
        </n-form-item>
      </n-form>
      <template #footer>
        <n-space justify="end">
          <n-button @click="drawerOpen = false">{{ $t('取消') }}</n-button>
          <n-button type="primary" :loading="saving" @click="save">{{ $t('保存') }}</n-button>
        </n-space>
      </template>
    </n-drawer-content>
  </n-drawer>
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
</style>
