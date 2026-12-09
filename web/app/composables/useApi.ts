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
export const MINOR_UNIT_SCALE: number = 100

export function formatMoney(minor: number): string {
  return (minor / MINOR_UNIT_SCALE).toLocaleString('zh-TW', {
    minimumFractionDigits: MINOR_UNIT_SCALE === 1 ? 0 : 2,
    maximumFractionDigits: MINOR_UNIT_SCALE === 1 ? 0 : 2,
  })
}

export function toMinor(major: string | number): number {
  return Math.round(Number(major) * MINOR_UNIT_SCALE)
}

export interface Account { id: number; code: string; name: string; kind: string; normal_side: string; parent_id: number | null; is_postable: boolean; is_active: boolean; extra: Record<string, unknown> }
export interface EntrySummary { id: number; status: 'draft' | 'posted'; entry_no: string | null; entry_date: string; description: string; source: string; reverses_id: number | null; reversed_by: number | null; amount: number }
export interface EntryLine { line_no: number; account_code: string; account_name: string; debit: number; credit: number; memo: string | null; dimensions: Record<string, string> }
export interface EntryDetail extends EntrySummary { extra: Record<string, unknown>; posted_at: string | null; lines: EntryLine[] }
export interface TrialBalanceRow { code: string; name: string; kind: string; debit: number; credit: number }
export interface Period { period: string; status: 'open' | 'closed'; closed_at: string | null }
export interface DimensionType { id: number; code: string; name: string }
export interface DimensionValue { id: number; type_code: string; code: string; name: string; is_active: boolean }
export interface FieldDef { id: number; entity: string; key: string; label: string; field_type: 'text' | 'number' | 'date' | 'bool' | 'select'; required: boolean; options: string[] }

export const kindLabel: Record<string, string> = { asset: '資產', liability: '負債', equity: '權益', revenue: '收入', expense: '費用' }
export const today = () => new Date().toLocaleDateString('sv-SE')
