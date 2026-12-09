// 呼叫本機 Rust API。驗證靠啟動時換到的 HttpOnly cookie，前端不需處理 token。
export async function api<T>(path: string, opts: { method?: string; body?: unknown } = {}): Promise<T> {
  const res = await fetch(`/api${path}`, {
    method: opts.method ?? 'GET',
    headers: opts.body ? { 'Content-Type': 'application/json' } : undefined,
    body: opts.body ? JSON.stringify(opts.body) : undefined,
    credentials: 'same-origin',
  })
  if (!res.ok) {
    let msg = `${res.status}`
    try { msg = (await res.json()).error ?? msg } catch { /* not json */ }
    throw new Error(msg)
  }
  return res.json() as Promise<T>
}

// 金額單位待定（元或分），與後端 MINOR_UNIT_SCALE 保持一致。
export const MINOR_UNIT_SCALE = 100

export function formatMoney(minor: number): string {
  return (minor / MINOR_UNIT_SCALE).toLocaleString('zh-TW', {
    minimumFractionDigits: MINOR_UNIT_SCALE === 1 ? 0 : 2,
    maximumFractionDigits: MINOR_UNIT_SCALE === 1 ? 0 : 2,
  })
}

export function toMinor(major: string | number): number {
  return Math.round(Number(major) * MINOR_UNIT_SCALE)
}

export interface Account { id: number; code: string; name: string; kind: string; parent_id: number | null; is_postable: boolean }
export interface EntrySummary { id: number; entry_no: string; entry_date: string; description: string; source: string; amount: number }
export interface TrialBalanceRow { code: string; name: string; kind: string; debit: number; credit: number }
export interface Period { period: string; status: 'open' | 'closed'; closed_at: string | null }
