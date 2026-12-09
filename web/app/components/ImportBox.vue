<script setup lang="ts">
// 從 Excel 或 CSV 匯入：下載範本 → 選檔 → 預覽 → 逐筆匯入並顯示結果。
export interface ImportColumn { key: string; label: string; required?: boolean; example?: string }
const props = defineProps<{ columns: ImportColumn[]; template: string; importRow: (row: Record<string, string>) => Promise<void> }>()
const emit = defineEmits<{ done: [] }>()

const rows = ref<Record<string, string>[]>([])
const results = ref<(string | null | undefined)[]>([])
const error = ref('')
const busy = ref(false)
const fileName = ref('')
const okCount = computed(() => results.value.filter(r => r === null).length)
const failCount = computed(() => results.value.filter(r => typeof r === 'string').length)

function downloadTemplate() {
  const esc = (s: string) => (/[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s)
  const csv = [props.columns.map(c => esc(c.label)).join(','), props.columns.map(c => esc(c.example ?? '')).join(',')].join('\r\n')
  const a = document.createElement('a')
  a.href = URL.createObjectURL(new Blob(['﻿' + csv], { type: 'text/csv' }))
  a.download = `${props.template}.csv`
  a.click()
  URL.revokeObjectURL(a.href)
}

async function pick(ev: Event) {
  const input = ev.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return
  error.value = ''; rows.value = []; results.value = []; fileName.value = file.name
  try {
    const res = await fetch(`/api/import/parse?name=${encodeURIComponent(file.name)}`, { method: 'POST', body: file, credentials: 'same-origin' })
    const j = await res.json()
    if (!res.ok) throw new Error(j.error ?? res.status)
    const headers: string[] = j.headers.map((h: string) => h.replace(/\s|（.*?）|\(.*?\)/g, ''))
    // 依標題對應欄位，標題對不上就依欄位順序
    const index = props.columns.map((c, i) => {
      const label = c.label.replace(/\s|（.*?）|\(.*?\)/g, '')
      const found = headers.findIndex(h => h === label || h === c.key)
      return found >= 0 ? found : i
    })
    rows.value = (j.rows as string[][]).map(r => Object.fromEntries(props.columns.map((c, i) => [c.key, (r[index[i]!] ?? '').trim()])))
    const missing = props.columns.filter(c => c.required && rows.value.some(r => !r[c.key]))
    if (missing.length) error.value = `有資料缺少必填欄位：${missing.map(c => c.label).join('、')}`
  } catch (e) { error.value = (e as Error).message }
}

async function run() {
  busy.value = true
  results.value = rows.value.map(() => undefined)
  for (const [i, r] of rows.value.entries()) {
    try { await props.importRow(r); results.value[i] = null } catch (e) { results.value[i] = (e as Error).message }
  }
  busy.value = false
  emit('done')
}
function clear() { rows.value = []; results.value = []; fileName.value = '' }
</script>

<template>
  <div class="import">
    <div class="row">
      <label class="btn ghost"><AppIcon name="download" :size="16" style="transform: rotate(180deg)" />選擇 Excel 或 CSV 檔
        <input type="file" accept=".xlsx,.xls,.ods,.csv,.txt" style="display: none" @change="pick">
      </label>
      <button class="btn ghost" @click="downloadTemplate"><AppIcon name="download" :size="16" />下載範本</button>
      <span class="muted hint">欄位：{{ columns.map(c => c.label + (c.required ? '' : '（選填）')).join('、') }}</span>
    </div>
    <p v-if="error" class="error">{{ error }}</p>
    <div v-if="rows.length" class="preview">
      <div class="row" style="justify-content: space-between; margin-bottom: .5rem">
        <span><strong>{{ fileName }}</strong> <span class="muted">共 {{ rows.length }} 筆</span>
          <template v-if="results.length && !busy"> · <span class="okc">成功 {{ okCount }}</span><template v-if="failCount"> · <span class="failc">失敗 {{ failCount }}</span></template></template>
        </span>
        <span class="row">
          <button class="btn ghost sm" @click="clear">清除</button>
          <button class="btn sm" :disabled="busy || !!results.length" @click="run">{{ busy ? '匯入中…' : `匯入 ${rows.length} 筆` }}</button>
        </span>
      </div>
      <div class="scroll">
        <table>
          <thead><tr><th>#</th><th v-for="c in columns" :key="c.key">{{ c.label }}</th><th>結果</th></tr></thead>
          <tbody>
            <tr v-for="(r, i) in rows" :key="i">
              <td class="muted">{{ i + 1 }}</td><td v-for="c in columns" :key="c.key">{{ r[c.key] }}</td>
              <td>
                <span v-if="results[i] === null" class="okc">✓</span>
                <span v-else-if="typeof results[i] === 'string'" class="failc">{{ results[i] }}</span>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>
  </div>
</template>

<style scoped>
.import { margin-top: .75rem; }
.hint { font-size: .8rem; }
.preview { margin-top: .9rem; border: 1px solid var(--border); border-radius: 12px; padding: .9rem; background: #fbfbfd; }
.scroll { max-height: 320px; overflow: auto; border-radius: 9px; background: #fff; }
.okc { color: var(--success); font-weight: 500; }
.failc { color: var(--danger); font-size: .82rem; }
</style>
