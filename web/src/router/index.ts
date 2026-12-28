import { watch } from 'vue'
import { createRouter, createWebHistory } from 'vue-router'
import { i18n } from '../i18n'
import { useAuthStore } from '../stores/auth'

const router = createRouter({
  history: createWebHistory(),
  routes: [
    {
      path: '/login',
      name: 'login',
      component: () => import('../views/Login.vue'),
      meta: { public: true, title: '登录' },
    },
    {
      path: '/',
      component: () => import('../layouts/MainLayout.vue'),
      children: [
        {
          path: '',
          name: 'overview',
          component: () => import('../views/Overview.vue'),
          meta: { title: '首页', desc: 'frpc 运行概况、域名证书统计与最近事件' },
        },
        {
          path: 'frpc',
          name: 'frpc',
          component: () => import('../views/Frpc.vue'),
          meta: {
            title: '穿透服务',
            desc: 'frpc 进程与版本、frps 连接设置、自定义代理，以及生成的 frpc.toml',
          },
        },
        {
          path: 'domains',
          name: 'domains',
          component: () => import('../views/Domains.vue'),
          meta: {
            title: '域名管理',
            desc: '管理通过 frpc 反代的域名、后端地址与证书（自动签发或自定义上传）',
          },
        },
        {
          path: 'nginx',
          name: 'nginx',
          component: () => import('../views/Nginx.vue'),
          meta: {
            title: '反代服务',
            desc: '可选的内置 nginx：按域名与路径反代到本机 / 局域网服务、TCP 端口代理，以及托管 nginx 版本与下载源',
          },
        },
        {
          path: 'settings',
          name: 'settings',
          component: () => import('../views/Settings.vue'),
          meta: { title: '系统设置', desc: 'ACME 账户与证书自动续签策略' },
        },
        {
          path: 'events',
          name: 'events',
          component: () => import('../views/Events.vue'),
          meta: { title: '日志列表', desc: '配置应用、证书签发与 frpc 运行事件' },
        },
        {
          path: 'help',
          name: 'help',
          component: () => import('../views/Help.vue'),
          meta: { title: '使用帮助', desc: '上手步骤、页面导览、证书与 frpc 说明、常见问题' },
        },
      ],
    },
    { path: '/:pathMatch(.*)*', redirect: '/' },
  ],
})

router.beforeEach(async (to) => {
  const auth = useAuthStore()
  if (!auth.loaded) {
    await auth.fetchMe()
  }
  if (to.meta.public) {
    if (auth.authenticated && to.name === 'login') {
      return { name: 'overview' }
    }
    return true
  }
  if (!auth.authenticated) {
    return {
      name: 'login',
      query: to.fullPath && to.fullPath !== '/' ? { redirect: to.fullPath } : undefined,
    }
  }
  return true
})

function applyDocumentTitle() {
  const route = router.currentRoute.value
  const raw = typeof route.meta.title === 'string' ? route.meta.title : ''
  const title = raw ? i18n.global.t(raw) : ''
  document.title = title ? `${title} - FrpCert` : 'FrpCert'
}

router.afterEach(applyDocumentTitle)
// 切换语言时（路由未变）同步刷新标题
watch(i18n.global.locale, applyDocumentTitle)

export default router
