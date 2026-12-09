<script setup lang="ts">
type Kind = 'purchase' | 'sale' | 'purchase_return' | 'sales_return'
interface Product { sku: string; name: string; sale_price: number; stock_qty: number }
interface Doc { id: number; doc_no: string; kind: Kind; doc_date: string; counterparty_name: string | null; payment: string; ref_doc_no: string | null; invoice_format: string; invoice_no: string | null; tax_type: string; net: number; tax: number; total: number; cost_total: number; entry_no: string; arap_doc_no: string | null }
interface DocLine { line_no: number; sku: string; name: string; qty: number; unit_price: number; amount: number; cost_amount: number }

const kinds: Record<Kind, string> = { sale: '銷貨', purchase: '進貨', sales_return: '銷貨退回', purchase_return: '進貨退出' }
const formats: Record<Kind, [string, string][]> = {
  sale: [['35', '35 電子發票／三聯式收銀機'], ['31', '31 三聯式'], ['32', '32 二聯式']],
  purchase: [['21', '21 三聯式／電子計算機'], ['25', '25 電子發票／三聯式收銀機'], ['22', '22 二聯式／其他憑證']],
  sales_return: [['33', '33 三聯式銷貨退回'], ['34', '34 二聯式銷貨退回']],
  purchase_return: [['23', '23 三聯式進貨退出'], ['24', '24 二聯式進貨退出']],
}
const docs = ref<Doc[]>([])
const products = ref<Product[]>([])
const cps = ref<Counterparty[]>([])
const filter = ref<'' | Kind>('')
const error = ref('')
const message = ref('')
const detail = ref<{ document: Doc; lines: DocLine[] } | null>(null)
const blankLine = () => ({ sku: '', qty: 1, price: '' })
const f = reactive({
  kind: 'sale' as Kind, date: today(), counterparty_code: '', payment: 'cash', credit_days: 30, ref_doc_no: '',
  invoice_no: '', invoice_format: '', tax_type: '1', deduction_code: '1', lines: [blankLine()],
})

const isSales = computed(() => f.kind === 'sale' || f.kind === 'sales_return')
const isReturn = computed(() => f.kind.endsWith('return'))
const net = computed(() => f.lines.reduce((s, l) => s + toMinor(l.price || 0) * (Number(l.qty) || 0), 0))
const tax = computed(() => (f.tax_type === '1' ? Math.round(net.value * 0.05 / MINOR_UNIT_SCALE) * MINOR_UNIT_SCALE : 0))
const refOptions = computed(() => docs.value.filter(d => d.kind === (f.kind === 'sales_return' ? 'sale' : 'purchase')))
const cpOptions = computed(() => cps.value.filter(c => c.kind === 'both' || c.kind === (isSales.value ? 'customer' : 'vendor')))

async function load() {
  const q: Record<string, string> = filter.value ? { kind: filter.value } : {}
  ;[docs.value, products.value, cps.value] = await Promise.all([
    moduleApi<Doc[]>('trading', 'documents', undefined, q), moduleApi<Product[]>('trading', 'products'), api<Counterparty[]>('/counterparties'),
  ])
}
function onKind() { f.invoice_format = ''; f.ref_doc_no = ''; f.lines = [blankLine()] }
function onSku(l: { sku: string; price: string }) {
  const p = products.value.find(p => p.sku === l.sku)
  if (p && !l.price && f.kind === 'sale') l.price = String(p.sale_price / MINOR_UNIT_SCALE)
}
async function submit() {
  error.value = ''; message.value = ''
  try {
    const r = await moduleApi<{ doc_no: string }>('trading', 'documents.create', {
      kind: f.kind, date: f.date, counterparty_code: f.counterparty_code || null, payment: f.payment, credit_days: f.credit_days,
      ref_doc_no: f.ref_doc_no || null, invoice_no: f.invoice_no || null, invoice_format: f.invoice_format || null,
      tax_type: f.tax_type, deduction_code: isSales.value ? null : f.deduction_code,
      lines: f.lines.filter(l => l.sku).map(l => ({ sku: l.sku, qty: Number(l.qty), unit_price: toMinor(l.price || 0) })),
    })
    message.value = `已開立 ${r.doc_no}`
    f.lines = [blankLine()]; f.invoice_no = ''
    await load()
  } catch (e) { error.value = (e as Error).message }
}
async function open(d: Doc) { detail.value = await moduleApi('trading', 'documents.get', undefined, { doc_no: d.doc_no }) }
watch(filter, load)
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="進銷貨" subtitle="開立進貨、銷貨與退貨單據，自動過帳與結轉成本" icon="receipt" />
    <div class="card">
      <div class="row">
        <select v-model="f.kind" @change="onKind"><option v-for="(l, k) in kinds" :key="k" :value="k">{{ l }}</option></select>
        <input v-model="f.date" type="date">
        <select v-model="f.counterparty_code">
          <option value="">{{ isSales ? '零售客戶（不指定）' : '選擇廠商' }}</option>
          <option v-for="c in cpOptions" :key="c.code" :value="c.code">{{ c.code }} {{ c.name }}</option>
        </select>
        <select v-model="f.payment"><option value="cash">現金</option><option value="credit">賒帳</option></select>
        <label v-if="f.payment === 'credit' && !isReturn">天數 <input v-model.number="f.credit_days" type="number" style="width: 70px"></label>
        <select v-if="isReturn" v-model="f.ref_doc_no">
          <option value="">原單號</option>
          <option v-for="d in refOptions" :key="d.doc_no" :value="d.doc_no">{{ d.doc_no }} {{ d.counterparty_name ?? '' }} {{ formatMoney(d.total) }}</option>
        </select>
      </div>
      <div class="row" style="margin-top: .5rem">
        <select v-model="f.invoice_format"><option value="">發票格式（自動）</option><option v-for="[v, l] in formats[f.kind]" :key="v" :value="v">{{ l }}</option></select>
        <input v-if="!isReturn" v-model="f.invoice_no" placeholder="發票號碼，例如 AB12345678" style="width: 200px">
        <select v-model="f.tax_type"><option value="1">應稅 5%</option><option value="2">零稅率</option><option value="3">免稅</option></select>
        <select v-if="!isSales" v-model="f.deduction_code">
          <option value="1">1 可扣抵進貨及費用</option><option value="2">2 可扣抵固定資產</option><option value="3">3 不可扣抵進貨及費用</option><option value="4">4 不可扣抵固定資產</option>
        </select>
      </div>
      <table style="margin-top: .75rem">
        <thead><tr><th>商品</th><th class="num">數量</th><th class="num">未稅單價</th><th class="num">金額</th><th /></tr></thead>
        <tbody>
          <tr v-for="(l, i) in f.lines" :key="i">
            <td>
              <select v-model="l.sku" style="min-width: 220px" @change="onSku(l)">
                <option value="">選擇商品</option>
                <option v-for="p in products" :key="p.sku" :value="p.sku">{{ p.sku }} {{ p.name }}（庫存 {{ p.stock_qty }}）</option>
              </select>
            </td>
            <td class="num"><input v-model.number="l.qty" type="number" min="1" style="width: 90px"></td>
            <td class="num"><input v-model="l.price" type="number" min="0" style="width: 120px"></td>
            <td class="num">{{ formatMoney(toMinor(l.price || 0) * (Number(l.qty) || 0)) }}</td>
            <td><button v-if="f.lines.length > 1" class="btn ghost sm" @click="f.lines.splice(i, 1)">刪除</button></td>
          </tr>
          <tr><td><button class="btn ghost sm" @click="f.lines.push(blankLine())">＋ 品項</button></td><td /><td class="num">未稅</td><td class="num">{{ formatMoney(net) }}</td><td /></tr>
          <tr><td /><td /><td class="num">稅額</td><td class="num">{{ formatMoney(tax) }}</td><td /></tr>
          <tr><td /><td /><td class="num"><strong>合計</strong></td><td class="num"><strong>{{ formatMoney(net + tax) }}</strong></td><td /></tr>
        </tbody>
      </table>
      <div class="row" style="margin-top: .75rem">
        <button class="btn" :disabled="!net" @click="submit">開立並過帳</button>
        <span class="muted">單據成立後不能修改，錯誤請開退貨單。銷貨會自動結轉成本，賒帳會自動產生應收應付。</span>
      </div>
      <p v-if="error" class="error">{{ error }}</p>
      <p v-if="message" class="ok">{{ message }}</p>
    </div>

    <div v-if="detail" class="card" style="margin-top: 1rem; border-color: var(--primary)">
      <div class="row" style="justify-content: space-between">
        <strong>{{ detail.document.doc_no }} {{ kinds[detail.document.kind] }} {{ detail.document.counterparty_name ?? '零售客戶' }}</strong>
        <button class="btn ghost sm" @click="detail = null">關閉</button>
      </div>
      <p class="muted" style="font-size: .85rem">
        發票 {{ detail.document.invoice_format }} {{ detail.document.invoice_no ?? '（無）' }} · 傳票 {{ detail.document.entry_no }}
        <template v-if="detail.document.arap_doc_no"> · {{ detail.document.arap_doc_no }}</template>
        <template v-if="detail.document.ref_doc_no"> · 原單 {{ detail.document.ref_doc_no }}</template>
      </p>
      <table>
        <thead><tr><th>商品</th><th class="num">數量</th><th class="num">單價</th><th class="num">金額</th><th class="num">成本</th></tr></thead>
        <tbody>
          <tr v-for="l in detail.lines" :key="l.line_no"><td>{{ l.sku }} {{ l.name }}</td><td class="num">{{ l.qty }}</td><td class="num">{{ formatMoney(l.unit_price) }}</td><td class="num">{{ formatMoney(l.amount) }}</td><td class="num">{{ formatMoney(l.cost_amount) }}</td></tr>
        </tbody>
      </table>
    </div>

    <div class="card" style="margin-top: 1rem">
      <div class="row" style="justify-content: space-between">
        <strong>單據清單</strong>
        <select v-model="filter"><option value="">全部</option><option v-for="(l, k) in kinds" :key="k" :value="k">{{ l }}</option></select>
      </div>
      <table style="margin-top: .5rem">
        <thead><tr><th>單號</th><th>日期</th><th>類別</th><th>對象</th><th>付款</th><th>發票</th><th class="num">未稅</th><th class="num">稅額</th><th class="num">合計</th></tr></thead>
        <tbody>
          <tr v-for="d in docs" :key="d.id" class="clickable" @click="open(d)">
            <td>{{ d.doc_no }}</td><td>{{ d.doc_date }}</td><td>{{ kinds[d.kind] }}</td><td>{{ d.counterparty_name ?? '零售客戶' }}</td>
            <td>{{ d.payment === 'cash' ? '現金' : '賒帳' }}</td><td>{{ d.invoice_no }}</td>
            <td class="num">{{ formatMoney(d.net) }}</td><td class="num">{{ formatMoney(d.tax) }}</td><td class="num">{{ formatMoney(d.total) }}</td>
          </tr>
          <tr v-if="!docs.length"><td colspan="9" class="muted">尚無單據</td></tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
