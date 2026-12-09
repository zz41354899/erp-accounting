export interface ModuleEntry {
  info: { code: string; name: string; description: string; version: string }
  menu: { path: string; label: string; icon: string }[]
  active: boolean
}

// 產業模組清單（全站共用狀態，切換模組後呼叫 refreshModules 更新側欄）
export function useModules() {
  const modules = useState<ModuleEntry[]>('modules', () => [])
  const active = computed(() => modules.value.find(m => m.active) ?? null)
  async function refreshModules() {
    try { modules.value = await api<ModuleEntry[]>('/modules') } catch { /* 未登入時忽略 */ }
  }
  return { modules, active, refreshModules }
}

export function moduleApi<T>(module: string, command: string, body?: unknown, query?: Record<string, string>): Promise<T> {
  const q = query ? `?${new URLSearchParams(query)}` : ''
  return api<T>(`/m/${module}/${command}${q}`, body === undefined ? {} : { method: 'POST', body })
}

export interface Counterparty { id: number; code: string; name: string; tax_id: string | null; kind: string }
