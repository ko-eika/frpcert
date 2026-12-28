import { defineStore } from 'pinia'
import { http, setCsrfToken } from '../api/http'

interface SessionResponse {
  username: string
  csrf_token: string
}

export const useAuthStore = defineStore('auth', {
  state: () => ({
    username: '',
    csrfToken: '',
    loaded: false,
  }),
  getters: {
    authenticated: (state) => state.username !== '',
  },
  actions: {
    setSession(data: SessionResponse) {
      this.username = data.username
      this.csrfToken = data.csrf_token
      setCsrfToken(data.csrf_token)
    },
    clear() {
      this.username = ''
      this.csrfToken = ''
      setCsrfToken('')
    },
    /** 用 Cookie 恢复登录态；返回是否已登录。 */
    async fetchMe(): Promise<boolean> {
      try {
        const { data } = await http.get<SessionResponse>('/auth/me')
        this.setSession(data)
        return true
      } catch {
        this.clear()
        return false
      } finally {
        this.loaded = true
      }
    },
    async login(username: string, password: string) {
      const { data } = await http.post<SessionResponse>('/auth/login', { username, password })
      this.setSession(data)
      this.loaded = true
    },
    async logout() {
      try {
        await http.post('/auth/logout')
      } finally {
        this.clear()
      }
    },
  },
})
