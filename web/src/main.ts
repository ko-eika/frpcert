import { createApp } from 'vue'
import { createPinia } from 'pinia'
import App from './App.vue'
import router from './router'
import { setUnauthorizedHandler } from './api/http'
import { useAuthStore } from './stores/auth'
import { cssVarsFor } from './theme'
import './style.css'

// 主题 token 写入 <html>（与 style.css 的 :root 默认值一致，供手写 CSS 消费）
const root = document.documentElement
for (const [name, value] of Object.entries(cssVarsFor())) {
  root.style.setProperty(name, value)
}

const app = createApp(App)
const pinia = createPinia()
app.use(pinia)
app.use(router)

// 任何接口返回 401：清空登录态并回到登录页
setUnauthorizedHandler(() => {
  const auth = useAuthStore(pinia)
  auth.clear()
  if (router.currentRoute.value.name !== 'login') {
    void router.replace({ name: 'login' })
  }
})

app.mount('#app')
