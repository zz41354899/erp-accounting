<script setup lang="ts">
import type { ImportColumn } from '~/components/ImportBox.vue'

interface Status { cutoff: string | null; done: boolean; clearing_code: string | null; clearing_balance: number; later_entries: number }
interface OpenItem { doc_no: string; kind: string; counterparty_code: string; counterparty_name: string; invoice_no: string | null; due_date: string; description: string; total: number }
interface BalanceRow { code: string; name: string; kind: string; normal_side: string; controlled: boolean; detail_balance: number }
interface Product { sku: string; name: string; stock_qty: number; stock_cost: number }

const { modules, active, refreshModules } = useModules()
const status = ref<Status | null>(null)
const company = reactive({ name: '', tax_id: '', tax_registration_no: '' })
const industry = ref('')
const cutoff = ref(`${new Date().getFullYear() - 1}-12-31`)
const accounts = ref<Account[]>([])
const cps = ref<Counterparty[]>([])
const products = ref<Product[]>([])
const items = ref<OpenItem[]>([])
const balances = ref<BalanceRow[]>([])
const entered = reactive<Record<string, { debit: string; credit: string }>>({})
const step = ref(1)
const error = ref('')
const message = ref('')
// 有庫存明細的產業模組（買賣業：商品；餐飲業：食材），共用 products、products.create、opening.stock 指令
const stockModule = computed(() => (['trading', 'restaurant', 'manufacturing'].includes(active.value?.info.code ?? '') ? active.value!.info.code : ''))
const isTrading = computed(() => !!stockModule.value)
const itemLabel = computed(() => ({ restaurant: '食材', manufacturing: '料件' } as Record<string, string>)[stockModule.value] ?? '商品')
const locked = computed(() => !!status.value?.done)

const steps = computed(() => [
  { n: 1, title: '公司與開帳日', sub: '公司資料、產業、基準日', done: !!status.value?.cutoff },
  { n: 2, title: '會計科目', sub: `${accounts.value.filter(a => a.is_postable).length} 個明細科目`, done: true },
  { n: 3, title: '客戶與廠商', sub: `${cps.value.length} 筆`, done: cps.value.length > 0 },
  ...(isTrading.value ? [{ n: 4, title: itemLabel.value, sub: `${products.value.length} 項`, done: products.value.length > 0 }] : []),
  { n: 5, title: '期初應收應付', sub: `${items.value.length} 張未結帳款`, done: items.value.length > 0 },
  ...(isTrading.value ? [{ n: 6, title: `期初${itemLabel.value === '食材' ? '食材' : '庫存'}`, sub: `${products.value.filter(p => p.stock_qty).length} 項有庫存`, done: products.value.some(p => p.stock_qty) }] : []),
  { n: 7, title: '期初餘額與完成', sub: locked.value ? '已完成開帳' : '核對後完成開帳', done: locked.value },
])

async function load() {
  const [st, c, acc, cp, it] = await Promise.all([
    api<Status>('/opening'), api<typeof company & { industry: string }>('/company'), api<Account[]>('/accounts'),
    api<Counterparty[]>('/counterparties'), api<OpenItem[]>('/opening/items'),
  ])
  status.value = st; accounts.value = acc; cps.value = cp; items.value = it
  Object.assign(company, { name: c.name, tax_id: c.tax_id, tax_registration_no: c.tax_registration_no }); industry.value = c.industry
  if (st.cutoff) cutoff.value = st.cutoff
  await refreshModules()
  products.value = isTrading.value ? await moduleApi<Product[]>(stockModule.value, 'products') : []
}
async function loadBalances() {
  balances.value = await api<BalanceRow[]>('/opening/balances')
  for (const b of balances.value) {
    entered[b.code] ??= { debit: '', credit: '' }
    if (b.controlled) {
      const v = b.detail_balance / MINOR_UNIT_SCALE
      entered[b.code] = { debit: v > 0 ? String(v) : '', credit: v < 0 ? String(-v) : '' }
    }
  }
}
async function run(fn: () => Promise<string | void>) {
  error.value = ''; message.value = ''
  try { const m = await fn(); if (m) message.value = m; await load() } catch (e) { error.value = (e as Error).message }
}

// 步驟 1
const companyName = useState('company-name', () => '')
const saveCompany = () => run(async () => {
  await api('/company', { method: 'PUT', body: company })
  companyName.value = company.name
  if (industry.value && industry.value !== active.value?.info.code) await api(`/modules/${industry.value}/activate`, { method: 'POST' })
  if (!status.value?.cutoff || status.value.cutoff !== cutoff.value) await api('/opening/cutoff', { method: 'POST', body: { date: cutoff.value } })
  step.value = 2
  return '已儲存公司資料與開帳基準日'
})

// 步驟 2：科目
const kindMap: Record<string, string> = { 資產: 'asset', 負債: 'liability', 權益: 'equity', 業主權益: 'equity', 收入: 'revenue', 收益: 'revenue', 費用: 'expense', 成本: 'expense', 費損: 'expense' }
const accountCols: ImportColumn[] = [
  { key: 'code', label: '科目代碼', required: true, example: '1105' },
  { key: 'name', label: '科目名稱', required: true, example: '零用金' },
  { key: 'kind', label: '類別', example: '資產' },
  { key: 'parent', label: '上層科目代碼', example: '1100' },
]
async function importAccount(r: Record<string, string>) {
  if (accounts.value.some(a => a.code === r.code)) {
    await api(`/accounts/${encodeURIComponent(r.code!)}`, { method: 'PATCH', body: { name: r.name } })
    return
  }
  const kind = r.kind ? (kindMap[r.kind] ?? r.kind) : null
  await api('/accounts', { method: 'POST', body: { code: r.code, name: r.name, kind, parent_code: r.parent || null } })
}

// 步驟 3：客戶廠商
const cpKind: Record<string, string> = { 客戶: 'customer', 廠商: 'vendor', 供應商: 'vendor', 兩者: 'both', 都是: 'both', 客戶及廠商: 'both' }
const cpCols: ImportColumn[] = [
  { key: 'code', label: '代碼', required: true, example: 'C001' },
  { key: 'name', label: '名稱', required: true, example: '大安商行' },
  { key: 'tax_id', label: '統一編號', example: '12345670' },
  { key: 'kind', label: '類別', example: '客戶' },
]
async function importCp(r: Record<string, string>) {
  await api('/counterparties', { method: 'POST', body: { id: 0, code: r.code, name: r.name, tax_id: r.tax_id || null, kind: cpKind[r.kind ?? ''] ?? (r.kind || 'both') } })
}

// 步驟 4：商品
const productCols: ImportColumn[] = [
  { key: 'sku', label: '編號', required: true, example: 'A001' },
  { key: 'name', label: '名稱', required: true, example: '原子筆' },
  { key: 'unit', label: '單位', example: '支' },
  { key: 'price', label: '建議售價（未稅）', example: '25' },
]
async function importProduct(r: Record<string, string>) {
  await moduleApi(stockModule.value, 'products.create', { sku: r.sku, name: r.name, unit: r.unit || '個', sale_price: toMinor(r.price || 0) })
}

// 步驟 5：期初應收應付
const itemKind: Record<string, string> = { 應收: 'receivable', 應付: 'payable', receivable: 'receivable', payable: 'payable' }
const itemCols: ImportColumn[] = [
  { key: 'kind', label: '應收或應付', required: true, example: '應收' },
  { key: 'cp', label: '客戶廠商代碼', required: true, example: 'C001' },
  { key: 'invoice_no', label: '發票號碼', example: 'AB12345678' },
  { key: 'invoice_date', label: '單據日期', example: '2025-11-30' },
  { key: 'due_date', label: '到期日', example: '2026-01-31' },
  { key: 'amount', label: '未收付金額（含稅）', required: true, example: '10500' },
  { key: 'memo', label: '備註', example: '' },
]
const newItem = reactive({ kind: 'receivable', cp: '', invoice_no: '', invoice_date: '', due_date: '', amount: '', memo: '' })
async function addItem(r: Record<string, string>) {
  const kind = itemKind[r.kind ?? '']
  if (!kind) throw new Error('類別請填「應收」或「應付」')
  await api('/opening/items', {
    method: 'POST',
    body: {
      kind, counterparty_code: r.cp, invoice_no: r.invoice_no || null, invoice_date: r.invoice_date || null,
      due_date: r.due_date || null, amount: toMinor(String(r.amount).replace(/,/g, '')), memo: r.memo ?? '',
    },
  })
}
const addOne = () => run(async () => {
  await addItem({ ...newItem })
  Object.assign(newItem, { invoice_no: '', invoice_date: '', due_date: '', amount: '', memo: '' })
  return '已新增'
})
const arTotal = computed(() => items.value.filter(i => i.kind === 'receivable').reduce((s, i) => s + i.total, 0))
const apTotal = computed(() => items.value.filter(i => i.kind === 'payable').reduce((s, i) => s + i.total, 0))

// 步驟 6：期初庫存
const stockCols: ImportColumn[] = [
  { key: 'sku', label: '編號', required: true, example: 'A001' },
  { key: 'qty', label: '數量', required: true, example: '100' },
  { key: 'cost', label: '單位成本（未稅）', required: true, example: '12.5' },
]
const stockRows = ref<{ sku: string; qty: string; cost: string }[]>([{ sku: '', qty: '', cost: '' }])
const stockTotal = computed(() => stockRows.value.reduce((s, r) => s + toMinor(r.cost || 0) * (Number(r.qty) || 0), 0))
async function importStock(r: Record<string, string>) {
  await moduleApi(stockModule.value, 'opening.stock', { lines: [{ sku: r.sku, qty: Number(r.qty), unit_cost: toMinor(r.cost || 0) }] })
}
const saveStock = () => run(async () => {
  const lines = stockRows.value.filter(r => r.sku && r.qty).map(r => ({ sku: r.sku, qty: Number(r.qty), unit_cost: toMinor(r.cost || 0) }))
  const r = await moduleApi<{ doc_no: string }>(stockModule.value, 'opening.stock', { lines })
  stockRows.value = [{ sku: '', qty: '', cost: '' }]
  return `已建立期初庫存 ${r.doc_no}`
})

// 步驟 7：期初試算表
const balCols: ImportColumn[] = [
  { key: 'code', label: '科目代碼', required: true, example: '1103' },
  { key: 'debit', label: '借方', example: '200000' },
  { key: 'credit', label: '貸方', example: '' },
]
async function importBalance(r: Record<string, string>) {
  const b = balances.value.find(x => x.code === r.code)
  if (!b) throw new Error('不是資產、負債、權益的明細科目')
  if (b.controlled) throw new Error('有明細帳，金額由明細決定')
  entered[b.code] = { debit: (r.debit ?? '').replace(/,/g, ''), credit: (r.credit ?? '').replace(/,/g, '') }
}
const totals = computed(() => {
  let d = 0, c = 0
  for (const b of balances.value) { d += toMinor(entered[b.code]?.debit || 0); c += toMinor(entered[b.code]?.credit || 0) }
  return { d, c, diff: d - c }
})
const groups = computed(() => (['asset', 'liability', 'equity'] as const).map(k => ({ kind: k, rows: balances.value.filter(b => b.kind === k) })))
const finalize = () => run(async () => {
  const lines = balances.value
    .map(b => ({ account_code: b.code, debit: toMinor(entered[b.code]?.debit || 0), credit: toMinor(entered[b.code]?.credit || 0) }))
    .filter(l => l.debit || l.credit)
  const r = await api<{ entry_no: string | null }>('/opening/finalize', { method: 'POST', body: { lines } })
  return r.entry_no ? `開帳完成，開帳傳票 ${r.entry_no}` : '開帳完成'
})

// 新帳本
const showNewBook = ref(false)
const confirmText = ref('')
const newBookName = ref('')
const restarting = ref('')
async function newBook() {
  error.value = ''
  try {
    const r = await api<{ message: string }>('/books/new', { method: 'POST', body: { confirm: confirmText.value, company_name: newBookName.value } })
    restarting.value = r.message
  } catch (e) { error.value = (e as Error).message }
}

watch(step, s => { if (s === 7) loadBalances().catch(e => (error.value = e.message)) })
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="開帳精靈" subtitle="新公司開始使用衡帳：設定公司、匯入基本資料、搬入舊帳的期末餘額" icon="sparkle">
      <button class="btn ghost" @click="showNewBook = !showNewBook"><AppIcon name="layers" :size="16" />建立新帳本</button>
    </PageHeader>

    <div v-if="restarting" class="ok">{{ restarting }}</div>
    <div v-if="showNewBook && !restarting" class="card newbook">
      <strong>建立全新的空白帳本</strong>
      <p class="muted">適合從範例帳換成公司的真帳，或替另一家公司開帳。目前的帳本原封不動，之後可以從左下角的公司名稱切換回來。衡帳會自動重新啟動並開啟新視窗。</p>
      <div class="row">
        <input v-model="newBookName" placeholder="新公司名稱" style="width: 200px">
        <input v-model="confirmText" placeholder="請輸入「建立新帳本」確認" style="width: 240px">
        <button class="btn danger" :disabled="confirmText !== '建立新帳本'" @click="newBook">建立新帳本並重新啟動</button>
      </div>
    </div>

    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>
    <div v-if="status && status.later_entries > 0 && !locked" class="warn">
      這個帳本在基準日之後已經有 {{ status.later_entries }} 張傳票。如果這些是範例或測試資料，建議先「建立新帳本」再開帳。
    </div>

    <div class="wizard">
      <ol class="stepper">
        <li v-for="s in steps" :key="s.n" :class="{ current: step === s.n, done: s.done }" @click="step = s.n">
          <span class="step-num">{{ s.done && step !== s.n ? '✓' : steps.indexOf(s) + 1 }}</span>
          <div><div class="st">{{ s.title }}</div><div class="ss">{{ s.sub }}</div></div>
        </li>
      </ol>

      <section class="card panel">
        <!-- 1 公司 -->
        <template v-if="step === 1">
          <strong>公司與開帳日</strong>
          <p class="muted">開帳基準日是舊帳的最後一天（通常是上一年度 12 月 31 日），期初餘額都記在這一天，新交易從隔天開始記。輸入期初明細後就不能再改。</p>
          <div class="form">
            <label>公司名稱<input v-model="company.name" placeholder="例如 大安貿易有限公司"></label>
            <label>統一編號<input v-model="company.tax_id" maxlength="8" placeholder="8 碼"></label>
            <label>稅籍編號<input v-model="company.tax_registration_no" maxlength="9" placeholder="9 碼，401 申報用"></label>
            <label>產業
              <select v-model="industry"><option value="">只用會計核心</option><option v-for="m in modules" :key="m.info.code" :value="m.info.code">{{ m.info.name }}</option></select>
            </label>
            <label>開帳基準日<input v-model="cutoff" type="date" :disabled="locked || items.length > 0"></label>
          </div>
          <div class="actions"><button class="btn" :disabled="!company.name || !cutoff" @click="saveCompany">儲存，下一步</button></div>
        </template>

        <!-- 2 科目 -->
        <template v-else-if="step === 2">
          <strong>會計科目</strong>
          <p class="muted">已經內建依商業會計項目表編排的科目。可以匯入會計師給的科目表：代碼已存在就更新名稱，不存在就新增（需填類別或上層科目）。也可以到「會計科目」頁逐筆調整。</p>
          <ImportBox :columns="accountCols" template="科目範本" :import-row="importAccount" @done="load" />
          <div class="actions"><NuxtLink to="/accounts" class="btn ghost">查看科目表</NuxtLink><button class="btn" @click="step = 3">下一步</button></div>
        </template>

        <!-- 3 客戶廠商 -->
        <template v-else-if="step === 3">
          <strong>客戶與廠商</strong>
          <p class="muted">類別填「客戶」、「廠商」或「兩者」。統一編號會檢查檢查碼。</p>
          <ImportBox :columns="cpCols" template="客戶廠商範本" :import-row="importCp" @done="load" />
          <table v-if="cps.length" style="margin-top: 1rem">
            <thead><tr><th>代碼</th><th>名稱</th><th>統一編號</th><th>類別</th></tr></thead>
            <tbody><tr v-for="c in cps.slice(0, 8)" :key="c.code"><td>{{ c.code }}</td><td>{{ c.name }}</td><td>{{ c.tax_id }}</td><td>{{ { customer: '客戶', vendor: '廠商', both: '兩者' }[c.kind] }}</td></tr></tbody>
          </table>
          <p v-if="cps.length > 8" class="muted">…共 {{ cps.length }} 筆，完整清單在「應收應付」頁。</p>
          <div class="actions"><button class="btn" @click="step = isTrading ? 4 : 5">下一步</button></div>
        </template>

        <!-- 4 商品 -->
        <template v-else-if="step === 4">
          <strong>{{ itemLabel }}</strong>
          <p class="muted">先建立{{ itemLabel }}，下一步才能輸入期初庫存。{{ stockModule === 'restaurant' ? '菜單與食譜可以之後在「菜單與食譜」頁設定。' : stockModule === 'manufacturing' ? '這裡新增的料件預設為原料；製成品與物料清單請到「料件與 BOM」頁設定。' : '' }}</p>
          <ImportBox :columns="productCols" template="商品範本" :import-row="importProduct" @done="load" />
          <div class="actions"><NuxtLink :to="({ restaurant: '/m/restaurant/ingredients', manufacturing: '/m/manufacturing/items' } as Record<string, string>)[stockModule] ?? '/m/trading/products'" class="btn ghost">查看{{ itemLabel }}</NuxtLink><button class="btn" @click="step = 5">下一步</button></div>
        </template>

        <!-- 5 期初應收應付 -->
        <template v-else-if="step === 5">
          <strong>期初應收應付</strong>
          <p class="muted">基準日當天還沒收到、還沒付的帳款，每張發票一筆。之後可以在「應收應付」頁正常收付款沖帳，帳齡照原到期日計算，基準日前已逾期的帳款會直接列在逾期欄。</p>
          <div class="row" style="margin-top: .5rem">
            <select v-model="newItem.kind" :disabled="locked"><option value="receivable">應收</option><option value="payable">應付</option></select>
            <select v-model="newItem.cp" :disabled="locked"><option value="">客戶／廠商</option><option v-for="c in cps" :key="c.code" :value="c.code">{{ c.code }} {{ c.name }}</option></select>
            <input v-model="newItem.invoice_no" placeholder="發票號碼" style="width: 140px" :disabled="locked">
            <label class="muted">到期日 <input v-model="newItem.due_date" type="date" :disabled="locked"></label>
            <input v-model="newItem.amount" type="number" placeholder="金額（含稅）" style="width: 140px" :disabled="locked">
            <button class="btn" :disabled="locked || !newItem.cp || !newItem.amount" @click="addOne">新增</button>
          </div>
          <ImportBox v-if="!locked" :columns="itemCols" template="期初應收應付範本" :import-row="addItem" @done="load" />
          <div class="totals"><span>應收合計 <strong>{{ formatMoney(arTotal) }}</strong></span><span>應付合計 <strong>{{ formatMoney(apTotal) }}</strong></span></div>
          <table v-if="items.length">
            <thead><tr><th>單號</th><th>類別</th><th>對象</th><th>發票</th><th>到期日</th><th>說明</th><th class="num">金額</th></tr></thead>
            <tbody>
              <tr v-for="i in items" :key="i.doc_no">
                <td>{{ i.doc_no }}</td><td><span class="badge">{{ i.kind === 'receivable' ? '應收' : '應付' }}</span></td><td>{{ i.counterparty_name }}</td>
                <td>{{ i.invoice_no }}</td><td>{{ i.due_date }}</td><td class="muted">{{ i.description }}</td><td class="num">{{ formatMoney(i.total) }}</td>
              </tr>
            </tbody>
          </table>
          <div class="actions"><button class="btn" @click="step = isTrading ? 6 : 7">下一步</button></div>
        </template>

        <!-- 6 期初庫存 -->
        <template v-else-if="step === 6">
          <strong>期初{{ itemLabel === '食材' ? '食材' : '庫存' }}</strong>
          <p class="muted">基準日的盤點數量與單位成本，會成為移動平均成本的起點。期初庫存不開發票、不列入營業稅申報。每個{{ itemLabel }}只能輸入一次。{{ stockModule === 'restaurant' || stockModule === 'manufacturing' ? '數量可以有小數，例如 2.5 公斤。' : '' }}</p>
          <table style="margin-top: .5rem">
            <thead><tr><th>商品</th><th class="num">數量</th><th class="num">單位成本</th><th class="num">金額</th><th /></tr></thead>
            <tbody>
              <tr v-for="(r, i) in stockRows" :key="i">
                <td><select v-model="r.sku" style="min-width: 220px" :disabled="locked"><option value="">選擇{{ itemLabel }}</option><option v-for="p in products.filter(p => !p.stock_qty)" :key="p.sku" :value="p.sku">{{ p.sku }} {{ p.name }}</option></select></td>
                <td class="num"><input v-model="r.qty" type="number" style="width: 100px" :disabled="locked"></td>
                <td class="num"><input v-model="r.cost" type="number" style="width: 120px" :disabled="locked"></td>
                <td class="num">{{ formatMoney(toMinor(r.cost || 0) * (Number(r.qty) || 0)) }}</td>
                <td><button v-if="stockRows.length > 1" class="btn ghost sm" @click="stockRows.splice(i, 1)">刪除</button></td>
              </tr>
              <tr><td><button class="btn ghost sm" :disabled="locked" @click="stockRows.push({ sku: '', qty: '', cost: '' })">＋ 商品</button></td><td /><td class="num">合計</td><td class="num"><strong>{{ formatMoney(stockTotal) }}</strong></td><td /></tr>
            </tbody>
          </table>
          <div class="row" style="margin-top: .75rem"><button class="btn" :disabled="locked || !stockTotal" @click="saveStock">建立期初庫存</button></div>
          <ImportBox v-if="!locked" :columns="stockCols" template="期初庫存範本" :import-row="importStock" @done="load" />
          <table v-if="products.some(p => p.stock_qty)" style="margin-top: 1rem">
            <thead><tr><th>商品</th><th class="num">數量</th><th class="num">成本</th></tr></thead>
            <tbody><tr v-for="p in products.filter(p => p.stock_qty)" :key="p.sku"><td>{{ p.sku }} {{ p.name }}</td><td class="num">{{ p.stock_qty }}</td><td class="num">{{ formatMoney(p.stock_cost) }}</td></tr></tbody>
          </table>
          <div class="actions"><button class="btn" @click="step = 7">下一步</button></div>
        </template>

        <!-- 7 期初試算表 -->
        <template v-else-if="step === 7">
          <strong>期初餘額與完成開帳</strong>
          <p class="muted">照舊帳基準日的資產負債表（或結帳後試算表）填各科目餘額。有明細帳的科目（標示「明細」）金額由前面的步驟決定，這裡只核對。損益要先結轉到累積盈虧。借貸平衡才能完成，完成後開帳就鎖定。</p>
          <div v-if="locked" class="ok">已完成開帳。可以到 <NuxtLink :to="`/reports?tab=balance-sheet`">資產負債表</NuxtLink> 核對，接著就能開始記新的交易。</div>
          <ImportBox v-if="!locked" :columns="balCols" template="期初餘額範本" :import-row="importBalance" />
          <div class="totals sticky">
            <span>借方合計 <strong>{{ formatMoney(totals.d) }}</strong></span>
            <span>貸方合計 <strong>{{ formatMoney(totals.c) }}</strong></span>
            <span :class="totals.diff ? 'failc' : 'okc'">{{ totals.diff ? `差額 ${formatMoney(Math.abs(totals.diff))}` : '借貸平衡' }}</span>
            <button class="btn" :disabled="locked || !!totals.diff || !totals.d" @click="finalize">完成開帳</button>
          </div>
          <table>
            <thead><tr><th>科目</th><th class="num">借方</th><th class="num">貸方</th></tr></thead>
            <tbody>
              <template v-for="g in groups" :key="g.kind">
                <tr class="grand"><td colspan="3">{{ kindLabel[g.kind] }}</td></tr>
                <tr v-for="b in g.rows" :key="b.code">
                  <td>{{ b.code }} {{ b.name }} <span v-if="b.controlled" class="badge">明細</span></td>
                  <td class="num"><input v-if="entered[b.code]" v-model="entered[b.code]!.debit" type="number" class="amt" :disabled="locked || b.controlled"></td>
                  <td class="num"><input v-if="entered[b.code]" v-model="entered[b.code]!.credit" type="number" class="amt" :disabled="locked || b.controlled"></td>
                </tr>
              </template>
            </tbody>
          </table>
        </template>
      </section>
    </div>
  </div>
</template>

<style scoped>
.wizard { display: grid; grid-template-columns: 250px 1fr; gap: 1.1rem; align-items: start; margin-top: .25rem; }
.stepper { list-style: none; margin: 0; padding: .5rem; background: #fff; border: 1px solid var(--border); border-radius: var(--radius); box-shadow: var(--shadow); position: sticky; top: 1rem; }
.stepper li { display: flex; gap: .7rem; align-items: center; padding: .65rem .6rem; border-radius: 10px; cursor: pointer; }
.stepper li:hover { background: #f8f9fc; }
.stepper li.current { background: var(--primary-soft); }
.step-num { width: 28px; height: 28px; border-radius: 50%; display: grid; place-items: center; font-size: .8rem; font-weight: 600; background: #eef0f5; color: var(--muted); flex-shrink: 0; }
.done .step-num { background: #d1fae5; color: #047857; }
.current .step-num { background: var(--primary); color: #fff; }
.st { font-size: .9rem; font-weight: 500; color: var(--text); }
.ss { font-size: .74rem; color: var(--muted); }
.panel { min-height: 420px; min-width: 0; }
.form { display: grid; grid-template-columns: repeat(auto-fit, minmax(230px, 1fr)); gap: .9rem 1rem; margin-top: 1rem; }
.form label { display: flex; flex-direction: column; gap: .35rem; font-size: .84rem; color: var(--muted); }
.actions { display: flex; justify-content: flex-end; gap: .5rem; margin-top: 1.4rem; padding-top: 1rem; border-top: 1px solid #eef0f5; }
.totals { display: flex; gap: 1.5rem; align-items: center; margin: 1rem 0 .75rem; font-size: .9rem; color: var(--muted); flex-wrap: wrap; }
.totals strong { color: var(--text); margin-left: .3rem; font-variant-numeric: tabular-nums; }
.totals.sticky { position: sticky; top: 0; z-index: 1; background: #fff; padding: .75rem 0; border-bottom: 1px solid #eef0f5; }
.totals .btn { margin-left: auto; }
.okc { color: var(--success); font-weight: 600; }
.failc { color: var(--danger); font-weight: 600; }
.amt { width: 140px; text-align: right; }
.panel td.num { white-space: nowrap; }
.warn { padding: .6rem .85rem; border-radius: 10px; font-size: .88rem; margin: .75rem 0; color: #92400e; background: #fffbeb; border: 1px solid #fde68a; }
.newbook { margin-bottom: 1.1rem; border-color: #fecaca; }
</style>
