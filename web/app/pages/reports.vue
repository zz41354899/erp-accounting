<script setup lang="ts">
type Tab = 'trial-balance' | 'general-ledger' | 'subsidiary-ledger' | 'balance-sheet' | 'income-statement'
interface Line { code: string; name: string; amount: number }
interface Section { key: string; title: string; lines: Line[]; total: number }

const tabs: { key: Tab; label: string }[] = [
  { key: 'trial-balance', label: '試算表' }, { key: 'general-ledger', label: '總分類帳' }, { key: 'subsidiary-ledger', label: '明細分類帳' },
  { key: 'balance-sheet', label: '資產負債表' }, { key: 'income-statement', label: '損益表' },
]
const route = useRoute()
const tab = ref<Tab>((route.query.tab as Tab) || 'trial-balance')
const year = new Date().getFullYear()
const q = reactive({ from: `${year}-01-01`, to: today(), account: '', dim: '' })
const accounts = ref<Account[]>([])
const dimTypes = ref<DimensionType[]>([])
const dimValues = ref<DimensionValue[]>([])
const data = ref<any>(null)
const error = ref('')
const loading = ref(false)

const usesRange = computed(() => tab.value !== 'balance-sheet')
const usesDim = computed(() => tab.value !== 'balance-sheet')
const needsAccount = computed(() => tab.value === 'subsidiary-ledger')

function params(format?: string) {
  const p = new URLSearchParams()
  if (tab.value === 'balance-sheet') p.set('as_of', q.to)
  else { p.set('from', q.from); p.set('to', q.to) }
  if (q.account && (tab.value === 'subsidiary-ledger' || tab.value === 'general-ledger')) p.set('account', q.account)
  if (q.dim && usesDim.value) p.set('dim', q.dim)
  if (format) p.set('format', format)
  return p.toString()
}
const exportUrl = (f: string) => `/api/reports/${tab.value}?${params(f)}`

async function load() {
  error.value = ''; data.value = null
  if (needsAccount.value && !q.account) return
  loading.value = true
  try { data.value = await api(`/reports/${tab.value}?${params()}`) } catch (e) { error.value = (e as Error).message }
  loading.value = false
}

function sections(d: any): Section[] { return d ? Object.values(d).filter((v: any) => v && typeof v === 'object' && 'lines' in v && 'title' in v) as Section[] : [] }
const isSummary: Record<string, [string, string]> = {
  cost: ['gross_profit', '營業毛利'], expenses: ['operating_income', '營業利益（損失）'],
  non_operating_expense: ['income_before_tax', '稅前淨利（淨損）'], tax: ['net_income', '本期淨利（淨損）'],
}

onMounted(async () => {
  ;[accounts.value, dimTypes.value, dimValues.value] = await Promise.all([
    api<Account[]>('/accounts'), api<DimensionType[]>('/dimensions'), api<DimensionValue[]>('/dimensions/_all/values'),
  ])
  if (route.query.account) q.account = String(route.query.account)
  load()
})
watch(tab, () => load())
</script>

<template>
  <div>
    <h1>報表</h1>
    <div class="row tabs">
      <button v-for="t in tabs" :key="t.key" class="tab" :class="{ active: tab === t.key }" @click="tab = t.key">{{ t.label }}</button>
    </div>
    <div class="card row" style="margin-bottom: 1rem">
      <template v-if="usesRange">
        <label>從 <input v-model="q.from" type="date"></label>
        <label>到 <input v-model="q.to" type="date"></label>
      </template>
      <label v-else>截至 <input v-model="q.to" type="date"></label>
      <select v-if="tab === 'subsidiary-ledger' || tab === 'general-ledger'" v-model="q.account">
        <option value="">{{ tab === 'general-ledger' ? '全部科目' : '選擇科目' }}</option>
        <option v-for="a in accounts.filter(a => a.is_postable)" :key="a.code" :value="a.code">{{ a.code }} {{ a.name }}</option>
      </select>
      <select v-if="usesDim && dimTypes.length" v-model="q.dim">
        <option value="">不篩選維度</option>
        <optgroup v-for="t in dimTypes" :key="t.code" :label="t.name">
          <option v-for="v in dimValues.filter(v => v.type_code === t.code)" :key="v.code" :value="`${t.code}:${v.code}`">{{ v.name }}</option>
        </optgroup>
      </select>
      <button class="btn" @click="load">查詢</button>
      <span style="flex: 1" />
      <a class="btn ghost" :href="exportUrl('xlsx')">匯出 Excel</a>
      <a class="btn ghost" :href="exportUrl('csv')">匯出 CSV</a>
    </div>
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="needsAccount && !q.account" class="muted">請先選擇科目。</p>
    <p v-if="loading" class="muted">讀取中…</p>

    <div v-if="data" class="card">
      <!-- 試算表 -->
      <table v-if="tab === 'trial-balance'">
        <thead><tr><th>代碼</th><th>科目</th><th class="num">期初餘額</th><th class="num">本期借方</th><th class="num">本期貸方</th><th class="num">期末借餘</th><th class="num">期末貸餘</th></tr></thead>
        <tbody>
          <tr v-for="l in data.lines" :key="l.code">
            <td>{{ l.code }}</td>
            <td><NuxtLink :to="`/reports?tab=subsidiary-ledger&account=${l.code}`" @click="q.account = l.code; tab = 'subsidiary-ledger'">{{ l.name }}</NuxtLink></td>
            <td class="num">{{ formatMoney(l.opening) }}</td><td class="num">{{ formatMoney(l.debit) }}</td><td class="num">{{ formatMoney(l.credit) }}</td>
            <td class="num">{{ l.closing_debit ? formatMoney(l.closing_debit) : '' }}</td><td class="num">{{ l.closing_credit ? formatMoney(l.closing_credit) : '' }}</td>
          </tr>
          <tr class="total">
            <td /><td>合計</td><td /><td class="num">{{ formatMoney(data.total_debit) }}</td><td class="num">{{ formatMoney(data.total_credit) }}</td>
            <td class="num">{{ formatMoney(data.total_closing_debit) }}</td><td class="num">{{ formatMoney(data.total_closing_credit) }}</td>
          </tr>
        </tbody>
      </table>

      <!-- 總分類帳 -->
      <template v-else-if="tab === 'general-ledger'">
        <div v-for="a in data" :key="a.code" style="margin-bottom: 1.25rem">
          <strong>{{ a.code }} {{ a.name }}</strong>
          <table>
            <thead><tr><th>期間</th><th class="num">借方</th><th class="num">貸方</th><th class="num">餘額</th></tr></thead>
            <tbody>
              <tr><td class="muted">期初</td><td /><td /><td class="num">{{ formatMoney(a.opening) }}</td></tr>
              <tr v-for="m in a.months" :key="m.period"><td>{{ m.period }}</td><td class="num">{{ formatMoney(m.debit) }}</td><td class="num">{{ formatMoney(m.credit) }}</td><td class="num">{{ formatMoney(m.balance) }}</td></tr>
              <tr class="total"><td>合計</td><td class="num">{{ formatMoney(a.debit) }}</td><td class="num">{{ formatMoney(a.credit) }}</td><td class="num">{{ formatMoney(a.closing) }}</td></tr>
            </tbody>
          </table>
        </div>
        <p v-if="!data.length" class="muted">期間內沒有資料</p>
      </template>

      <!-- 明細分類帳 -->
      <template v-else-if="tab === 'subsidiary-ledger'">
        <strong>{{ data.code }} {{ data.name }}</strong>
        <table>
          <thead><tr><th>日期</th><th>傳票號碼</th><th>摘要</th><th>備註</th><th class="num">借方</th><th class="num">貸方</th><th class="num">餘額</th></tr></thead>
          <tbody>
            <tr><td /><td /><td class="muted">期初餘額</td><td /><td /><td /><td class="num">{{ formatMoney(data.opening) }}</td></tr>
            <tr v-for="(l, i) in data.lines" :key="i">
              <td>{{ l.date }}</td><td>{{ l.entry_no }}</td><td>{{ l.description }}</td><td>{{ l.memo }}</td>
              <td class="num">{{ l.debit ? formatMoney(l.debit) : '' }}</td><td class="num">{{ l.credit ? formatMoney(l.credit) : '' }}</td><td class="num">{{ formatMoney(l.balance) }}</td>
            </tr>
            <tr class="total"><td /><td /><td>合計</td><td /><td class="num">{{ formatMoney(data.debit) }}</td><td class="num">{{ formatMoney(data.credit) }}</td><td class="num">{{ formatMoney(data.closing) }}</td></tr>
          </tbody>
        </table>
      </template>

      <!-- 資產負債表、損益表 -->
      <template v-else>
        <table>
          <tbody>
            <template v-for="s in sections(data)" :key="s.key">
              <tr class="section"><td colspan="3">{{ s.title }}</td></tr>
              <tr v-for="l in s.lines" :key="l.code + l.name"><td style="padding-left: 1.5rem">{{ l.code }}</td><td>{{ l.name }}</td><td class="num">{{ formatMoney(l.amount) }}</td></tr>
              <tr class="total"><td /><td>{{ s.title }}合計</td><td class="num">{{ formatMoney(s.total) }}</td></tr>
              <tr v-if="tab === 'income-statement' && isSummary[s.key]" class="grand"><td /><td>{{ isSummary[s.key]![1] }}</td><td class="num">{{ formatMoney(data[isSummary[s.key]![0]]) }}</td></tr>
            </template>
            <tr v-if="tab === 'balance-sheet'" class="grand"><td /><td>負債及權益合計</td><td class="num">{{ formatMoney(data.total_liabilities_and_equity) }}</td></tr>
          </tbody>
        </table>
        <p v-if="tab === 'balance-sheet'" :class="data.balanced ? 'ok' : 'error'">{{ data.balanced ? '資產 = 負債 + 權益' : '資產負債不平衡，請檢查' }}</p>
      </template>
    </div>
  </div>
</template>

<style scoped>
.tabs { margin-bottom: 1rem; gap: .4rem; }
.tab { background: #fff; border: 1px solid var(--border); border-radius: 999px; padding: .4rem 1rem; cursor: pointer; font: inherit; }
.tab.active { background: var(--primary); color: #fff; border-color: var(--primary); }
tr.total td { font-weight: 600; background: #f8fafc; }
tr.section td { font-weight: 700; padding-top: 1rem; }
tr.grand td { font-weight: 700; background: var(--primary-soft); }
a.btn { text-decoration: none; display: inline-block; }
</style>
