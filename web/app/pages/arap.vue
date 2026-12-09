<script setup lang="ts">
interface Doc { id: number; doc_no: string; kind: string; counterparty_code: string; counterparty_name: string; doc_date: string; due_date: string; description: string; invoice_no: string | null; net: number; tax: number; total: number; settled: number; open: number; entry_no: string }
interface Aging { counterparty_code: string; counterparty_name: string; not_due: number; d1_30: number; d31_60: number; d61_90: number; over_90: number; total: number }
type Tab = 'receivable' | 'payable' | 'counterparties' | 'aging'

const tab = ref<Tab>('receivable')
const docs = ref<Doc[]>([])
const cps = ref<Counterparty[]>([])
const accounts = ref<Account[]>([])
const aging = ref<Aging[]>([])
const agingKind = ref<'receivable' | 'payable'>('receivable')
const asOf = ref(today())
const openOnly = ref(true)
const error = ref('')
const message = ref('')
const settling = ref<Doc | null>(null)
const settle = reactive({ date: today(), amount: '', account: '1103' })
const cp = reactive({ code: '', name: '', tax_id: '', kind: 'customer' })
const nd = reactive({ counterparty_code: '', doc_date: today(), due_date: today(), description: '', invoice_no: '', net: '', tax: '', offset: '' })

const kindLabel: Record<string, string> = { customer: '客戶', vendor: '廠商', both: '客戶兼廠商' }
const isDocTab = computed(() => tab.value === 'receivable' || tab.value === 'payable')
const cashAccounts = computed(() => accounts.value.filter(a => a.is_postable && a.code.startsWith('110')))
const offsetAccounts = computed(() => accounts.value.filter(a => a.is_postable && (tab.value === 'receivable' ? a.kind === 'revenue' : a.kind === 'expense' || a.kind === 'asset')))
const cpOptions = computed(() => cps.value.filter(c => c.kind === 'both' || c.kind === (tab.value === 'receivable' ? 'customer' : 'vendor')))

async function load() {
  error.value = ''
  try {
    ;[cps.value, accounts.value] = await Promise.all([api<Counterparty[]>('/counterparties'), api<Account[]>('/accounts')])
    if (isDocTab.value) docs.value = await api<Doc[]>(`/documents?kind=${tab.value}&open=${openOnly.value}`)
    if (tab.value === 'aging') aging.value = await api<Aging[]>(`/aging?kind=${agingKind.value}&as_of=${asOf.value}`)
  } catch (e) { error.value = (e as Error).message }
}
async function run(fn: () => Promise<string>) {
  error.value = ''; message.value = ''
  try { message.value = await fn(); await load() } catch (e) { error.value = (e as Error).message }
}
const addCp = () => run(async () => {
  await api('/counterparties', { method: 'POST', body: { ...cp, tax_id: cp.tax_id || null } })
  const n = cp.name; Object.assign(cp, { code: '', name: '', tax_id: '' }); return `已新增 ${n}`
})
const addDoc = () => run(async () => {
  const r = await api<Doc>('/documents', { method: 'POST', body: {
    kind: tab.value, counterparty_code: nd.counterparty_code, doc_date: nd.doc_date, due_date: nd.due_date, description: nd.description,
    invoice_no: nd.invoice_no || null, net: toMinor(nd.net), tax: toMinor(nd.tax || 0), offset_account_code: nd.offset,
  } })
  Object.assign(nd, { description: '', invoice_no: '', net: '', tax: '' })
  return `已開立 ${r.doc_no}，傳票 ${r.entry_no}`
})
const doSettle = () => run(async () => {
  const r = await api<Doc>(`/documents/${settling.value!.doc_no}/settle`, { method: 'POST', body: { settle_date: settle.date, amount: toMinor(settle.amount), cash_account_code: settle.account } })
  settling.value = null
  return `${r.doc_no} 已${tab.value === 'receivable' ? '收款' : '付款'}，未沖餘額 ${formatMoney(r.open)}`
})
function startSettle(d: Doc) { settling.value = d; settle.amount = String(d.open / MINOR_UNIT_SCALE) }
watch([tab, openOnly, agingKind, asOf], load)
onMounted(load)
</script>

<template>
  <div>
    <h1>應收應付</h1>
    <div class="row tabs">
      <button v-for="[k, l] in [['receivable', '應收帳款'], ['payable', '應付帳款'], ['aging', '帳齡分析'], ['counterparties', '客戶廠商']]" :key="k" class="tab" :class="{ active: tab === k }" @click="tab = k as Tab">{{ l }}</button>
    </div>
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>

    <template v-if="isDocTab">
      <div class="card">
        <strong>手動開立{{ tab === 'receivable' ? '應收' : '應付' }}單</strong>
        <p class="muted" style="font-size: .85rem">一般進銷貨請在產業模組的進銷貨頁開單，會自動產生應收應付；這裡用於其他收入或費用的賒帳。</p>
        <div class="row">
          <select v-model="nd.counterparty_code"><option value="">往來對象</option><option v-for="c in cpOptions" :key="c.code" :value="c.code">{{ c.code }} {{ c.name }}</option></select>
          <label>日期 <input v-model="nd.doc_date" type="date"></label>
          <label>到期 <input v-model="nd.due_date" type="date"></label>
          <input v-model="nd.description" placeholder="摘要">
        </div>
        <div class="row" style="margin-top: .5rem">
          <select v-model="nd.offset"><option value="">{{ tab === 'receivable' ? '收入科目' : '費用或資產科目' }}</option><option v-for="a in offsetAccounts" :key="a.code" :value="a.code">{{ a.code }} {{ a.name }}</option></select>
          <input v-model="nd.net" type="number" placeholder="未稅金額" style="width: 130px">
          <input v-model="nd.tax" type="number" placeholder="稅額" style="width: 100px">
          <input v-model="nd.invoice_no" placeholder="發票號碼（選填）" style="width: 150px">
          <button class="btn" :disabled="!nd.counterparty_code || !nd.offset || !nd.net || !nd.description" @click="addDoc">開立</button>
        </div>
      </div>

      <div v-if="settling" class="card" style="margin-top: 1rem; border-color: var(--primary)">
        <strong>{{ tab === 'receivable' ? '收款' : '付款' }}：{{ settling.doc_no }} {{ settling.counterparty_name }}（未沖 {{ formatMoney(settling.open) }}）</strong>
        <div class="row" style="margin-top: .5rem">
          <input v-model="settle.date" type="date">
          <input v-model="settle.amount" type="number" style="width: 140px">
          <select v-model="settle.account"><option v-for="a in cashAccounts" :key="a.code" :value="a.code">{{ a.code }} {{ a.name }}</option></select>
          <button class="btn" @click="doSettle">確定</button>
          <button class="btn ghost" @click="settling = null">取消</button>
        </div>
      </div>

      <div class="card" style="margin-top: 1rem">
        <div class="row" style="justify-content: space-between">
          <strong>{{ tab === 'receivable' ? '應收' : '應付' }}單據</strong>
          <label><input v-model="openOnly" type="checkbox"> 只顯示未沖清</label>
        </div>
        <table style="margin-top: .5rem">
          <thead><tr><th>單號</th><th>往來對象</th><th>日期</th><th>到期</th><th>摘要</th><th>發票</th><th class="num">金額</th><th class="num">已沖</th><th class="num">未沖</th><th /></tr></thead>
          <tbody>
            <tr v-for="d in docs" :key="d.id">
              <td>{{ d.doc_no }}</td><td>{{ d.counterparty_name }}</td><td>{{ d.doc_date }}</td>
              <td :class="{ error: d.open > 0 && d.due_date < today() }">{{ d.due_date }}</td>
              <td>{{ d.description }}</td><td>{{ d.invoice_no }}</td>
              <td class="num">{{ formatMoney(d.total) }}</td><td class="num">{{ formatMoney(d.settled) }}</td><td class="num"><strong>{{ formatMoney(d.open) }}</strong></td>
              <td><button v-if="d.open > 0" class="btn ghost sm" @click="startSettle(d)">{{ tab === 'receivable' ? '收款' : '付款' }}</button></td>
            </tr>
            <tr v-if="!docs.length"><td colspan="10" class="muted">沒有單據</td></tr>
          </tbody>
        </table>
      </div>
    </template>

    <div v-else-if="tab === 'aging'" class="card">
      <div class="row">
        <select v-model="agingKind"><option value="receivable">應收</option><option value="payable">應付</option></select>
        <label>截至 <input v-model="asOf" type="date"></label>
      </div>
      <table style="margin-top: .75rem">
        <thead><tr><th>往來對象</th><th class="num">未到期</th><th class="num">逾期 1–30 天</th><th class="num">31–60 天</th><th class="num">61–90 天</th><th class="num">90 天以上</th><th class="num">合計</th></tr></thead>
        <tbody>
          <tr v-for="a in aging" :key="a.counterparty_code">
            <td>{{ a.counterparty_name }}</td>
            <td class="num">{{ formatMoney(a.not_due) }}</td><td class="num">{{ formatMoney(a.d1_30) }}</td><td class="num">{{ formatMoney(a.d31_60) }}</td>
            <td class="num">{{ formatMoney(a.d61_90) }}</td><td class="num error">{{ a.over_90 ? formatMoney(a.over_90) : '0.00' }}</td><td class="num"><strong>{{ formatMoney(a.total) }}</strong></td>
          </tr>
          <tr v-if="!aging.length"><td colspan="7" class="muted">沒有未沖帳款</td></tr>
        </tbody>
      </table>
    </div>

    <template v-else>
      <div class="card">
        <strong>新增客戶或廠商</strong>
        <div class="row" style="margin-top: .5rem">
          <input v-model="cp.code" placeholder="代碼，例如 C001" style="width: 130px">
          <input v-model="cp.name" placeholder="名稱">
          <input v-model="cp.tax_id" placeholder="統一編號（選填）" maxlength="8" style="width: 150px">
          <select v-model="cp.kind"><option v-for="(l, k) in kindLabel" :key="k" :value="k">{{ l }}</option></select>
          <button class="btn" :disabled="!cp.code || !cp.name" @click="addCp">新增</button>
        </div>
      </div>
      <div class="card" style="margin-top: 1rem">
        <table>
          <thead><tr><th>代碼</th><th>名稱</th><th>統一編號</th><th>類別</th></tr></thead>
          <tbody>
            <tr v-for="c in cps" :key="c.id"><td>{{ c.code }}</td><td>{{ c.name }}</td><td>{{ c.tax_id }}</td><td>{{ kindLabel[c.kind] }}</td></tr>
          </tbody>
        </table>
      </div>
    </template>
  </div>
</template>

<style scoped>
.tabs { margin-bottom: 1rem; gap: .4rem; }
.tab { background: #fff; border: 1px solid var(--border); border-radius: 999px; padding: .4rem 1rem; cursor: pointer; font: inherit; }
.tab.active { background: var(--primary); color: #fff; border-color: var(--primary); }
</style>
