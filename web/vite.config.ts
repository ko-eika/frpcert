import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

// 开发模式：npm run dev，Vite 把 /api 代理到本机后端（cargo run -- serve）
export default defineConfig({
  plugins: [vue()],
  // 相对 base：产物资源用相对路径引用，配合 index.html 里的 <base href>，
  // 同一份构建既能挂在根路径，也能挂在 BASE_PATH 子路径（nginx 按路径分流多个应用）。
  base: './',
  server: {
    port: 5173,
    proxy: {
      '/api': {
        target: 'http://127.0.0.1:8090',
        changeOrigin: true,
      },
    },
  },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
  },
})
