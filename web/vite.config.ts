import { fileURLToPath, URL } from 'node:url'
import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'
import Components from 'unplugin-vue-components/vite'
import { NaiveUiResolver } from 'unplugin-vue-components/resolvers'

// 开发模式：npm run dev，Vite 把 /api 代理到本机后端（cargo run -- serve）
export default defineConfig({
  plugins: [
    vue(),
    // Naive UI 组件按需自动引入：模板里直接写 n-xxx；hooks / 类型仍手动 import
    Components({
      dts: 'src/components.d.ts',
      resolvers: [NaiveUiResolver()],
    }),
  ],
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },
  // 相对 base：产物资源用相对路径引用，配合 index.html 里的 <base href>，
  // 同一份构建既能挂在根路径，也能挂在 BASE_PATH 子路径（nginx 按路径分流多个应用）。
  base: './',
  server: {
    port: 5173,
    proxy: {
      '/api': {
        target: 'http://127.0.0.1:8100',
        changeOrigin: true,
      },
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
  },
})
