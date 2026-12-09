<script setup lang="ts">
interface Item { sku: string; name: string; kind: string; unit: string; sale_price: number; stock_qty: number; unit_cost: number }
interface Doc { id: number; doc_no: string; doc_date: string; counterparty_name: string | null; payment: string; invoice_no: string | null; net: number; tax: number; total: number; cost_total?: number; deductible?: boolean; memo: string }

const items = ref<Item[]>([])
const sales = ref<Doc[]>([])
const purchases = ref<Doc[]>([])
const cps = ref<Counterparty[]>([])
const error = ref('')
const message = ref('')
const tab = ref<'sale' | 'purchase'>('sale')
const sblank = () => ({ item: '', qty: '', price: '' })
const pblank = () => ({ item: '', qty: '', amount: '' })
const sf = reactive({ date: today(), counterparty_code: '', payment: 'credit', invoice_no: '', memo: '', lines: [sblank()] })
const pf = reactive({ date: today(), counterparty_code: '', payment: 'credit', invoice_no: '', memo: '', lines: [pblank()] })
const vat = (n: number) => Math.round(n * 0.05 / MINOR_UNIT_SCALE) * MINOR_UNIT_SCALE
const sNet = computed(() => sf.lines.reduce((s, l) => s + Math.round((Number(l.qty) || 0) * toMinor(l.price || 0)), 0))
const pNet = computed(() => pf.lines.reduce((s, l) => s + toMinor(l.amount || 0), 0))
const pTax = computed(() => (pf.invoice_no ? vat(pNet.value) : 0))
const fmtQty = (q: number) => q.toLocaleString('zh-TW', { maximumFractionDigits: 3 })

async function load() {
  ;[items.value, sales.value, purchases.value, cps.value] = await Promise.all([
    moduleApi<Item[]>('manufacturing', 'items'), moduleApi<Doc[]>('manufacturing', 'sales'), moduleApi<Doc[]>('manufacturing', 'purchases'), api<Counterparty[]>('/counterparties'),
  ])
}
async function run(fn: () => Promise<string>) {
  error.value = ''; message.value = ''
  try { message.value = await fn(); await load() } catch (e) { error.value = (e as Error).message }
}
function setItem(l: { item: string; price: string }) {
  const it = items.value.find(i => i.sku === l.item)
  if (it && !l.price) l.price = String(it.sale_price / MINOR_UNIT_SCALE)
}
const sell = () => run(async () => {
  const r = await moduleApi<{ doc_no: string }>('manufacturing', 'sales.create', {
    date: sf.date, counterparty_code: sf.counterparty_code || null, payment: sf.payment, invoice_no: sf.invoice_no || null, memo: sf.memo,
    lines: sf.lines.filter(l => l.item && Number(l.qty) > 0).map(l => ({ item: l.item, qty: Number(l.qty), unit_price: toMinor(l.price || 0) })),
  })
  sf.lines = [sblank()]; sf.invoice_no = ''; sf.memo = ''
  return `已開立銷貨 ${r.doc_no}`
})
const buy = () => run(async () => {
  const r = await moduleApi<{ doc_no: string }>('manufacturing', 'purchases.create', {
    date: pf.date, counterparty_code: pf.counterparty_code || null, payment: pf.payment, invoice_no: pf.invoice_no || null, memo: pf.memo,
    lines: pf.lines.filter(l => l.item && Number(l.qty) > 0).map(l => ({ item: l.item, qty: Number(l.qty), amount: toMinor(l.amount || 0) })),
  })
  pf.lines = [pblank()]; pf.invoice_no = ''; pf.memo = ''
  return `已記錄進貨 ${r.doc_no}`
})
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="進貨與銷貨" subtitle="原料進貨記入原料存貨；產品銷貨自動結轉銷貨成本，賒帳的單據會出現在應收應付" icon="receipt" />
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>

    <div class="row tabs">
      <button class="tab" :class="{ active: tab === 'sale' }" @click="tab = 'sale'">銷貨</button>
      <button class="tab" :class="{ active: tab === 'purchase' }" @click="tab = 'purchase'">原料進貨</button>
    </div>

    <div v-if="tab === 'sale'" class="card">
      <strong>開立銷貨</strong>
      <div class="row" style="margin-top: .5rem">
        <input v-model="sf.date" type="date">
        <select v-model="sf.counterparty_code"><option value="">不指定客戶（現銷）</option><option v-for="c in cps.filter(c => c.kind !== 'vendor')" :key="c.code" :value="c.code">{{ c.code }} {{ c.name }}</option></select>
        <select v-model="sf.payment"><option value="credit">賒銷（月結）</option><option value="cash">現金</option></select>
        <input v-model="sf.invoice_no" placeholder="發票號碼" style="width: 160px">
        <input v-model="sf.memo" placeholder="備註" style="flex: 1">
      </div>
      <table style="margin-top: .75rem">
        <thead><tr><th>產品</th><th class="num">庫存</th><th class="num">數量</th><th class="num">未稅單價</th><th class="num">金額</th><th class="num">估計成本</th><th /></tr></thead>
        <tbody>
          <tr v-for="(l, i) in sf.lines" :key="i">
            <td><select v-model="l.item" style="min-width: 200px" @change="setItem(l)"><option value="">選擇產品</option><option v-for="p in items" :key="p.sku" :value="p.sku">{{ p.name }}{{ p.kind === 'material' ? '（原料）' : '' }}</option></select></td>
            <td class="num muted">{{ fmtQty(items.find(p => p.sku === l.item)?.stock_qty ?? 0) }}</td>
            <td class="num"><input v-model="l.qty" type="number" step="0.001" style="width: 100px"></td>
            <td class="num"><input v-model="l.price" type="number" style="width: 110px"></td>
            <td class="num">{{ formatMoney(Math.round((Number(l.qty) || 0) * toMinor(l.price || 0))) }}</td>
            <td class="num muted">{{ formatMoney(Math.round((Number(l.qty) || 0) * (items.find(p => p.sku === l.item)?.unit_cost ?? 0))) }}</td>
            <td><button v-if="sf.lines.length > 1" class="btn ghost sm" @click="sf.lines.splice(i, 1)">刪除</button></td>
          </tr>
          <tr><td><button class="btn ghost sm" @click="sf.lines.push(sblank())">＋ 產品</button></td><td /><td /><td class="num">未稅</td><td class="num">{{ formatMoney(sNet) }}</td><td /><td /></tr>
          <tr><td /><td /><td /><td class="num">稅額 5%</td><td class="num">{{ formatMoney(vat(sNet)) }}</td><td /><td /></tr>
          <tr><td /><td /><td /><td class="num"><strong>合計</strong></td><td class="num"><strong>{{ formatMoney(sNet + vat(sNet)) }}</strong></td><td /><td /></tr>
        </tbody>
      </table>
      <div class="row" style="margin-top: .75rem"><button class="btn" :disabled="!sNet || (sf.payment === 'credit' && !sf.counterparty_code)" @click="sell">開立並過帳</button></div>
      <table v-if="sales.length" style="margin-top: 1.2rem">
        <thead><tr><th>單號</th><th>日期</th><th>客戶</th><th>收款</th><th>發票</th><th class="num">未稅</th><th class="num">稅額</th><th class="num">銷貨成本</th><th class="num">毛利</th></tr></thead>
        <tbody>
          <tr v-for="s in sales" :key="s.id">
            <td>{{ s.doc_no }}</td><td>{{ s.doc_date }}</td><td>{{ s.counterparty_name ?? '現銷' }}</td><td>{{ s.payment === 'cash' ? '現金' : '賒銷' }}</td><td>{{ s.invoice_no ?? '' }}</td>
            <td class="num">{{ formatMoney(s.net) }}</td><td class="num">{{ formatMoney(s.tax) }}</td><td class="num">{{ formatMoney(s.cost_total ?? 0) }}</td><td class="num">{{ formatMoney(s.net - (s.cost_total ?? 0)) }}</td>
          </tr>
        </tbody>
      </table>
    </div>

    <div v-else class="card">
      <strong>原料進貨</strong>
      <div class="row" style="margin-top: .5rem">
        <input v-model="pf.date" type="date">
        <select v-model="pf.counterparty_code"><option value="">不指定廠商</option><option v-for="c in cps.filter(c => c.kind !== 'customer')" :key="c.code" :value="c.code">{{ c.code }} {{ c.name }}</option></select>
        <select v-model="pf.payment"><option value="credit">賒帳（月結）</option><option value="cash">現金</option></select>
        <input v-model="pf.invoice_no" placeholder="發票號碼（沒有可空白）" style="width: 190px">
        <input v-model="pf.memo" placeholder="備註" style="flex: 1">
      </div>
      <table style="margin-top: .75rem">
        <thead><tr><th>料件</th><th class="num">數量</th><th class="num">金額（未稅）</th><th class="num">單價</th><th /></tr></thead>
        <tbody>
          <tr v-for="(l, i) in pf.lines" :key="i">
            <td><select v-model="l.item" style="min-width: 220px"><option value="">選擇原料</option><option v-for="m in items" :key="m.sku" :value="m.sku">{{ m.name }}（{{ m.unit }}）{{ m.kind === 'finished' ? '・製成品' : '' }}</option></select></td>
            <td class="num"><input v-model="l.qty" type="number" step="0.001" style="width: 110px"></td>
            <td class="num"><input v-model="l.amount" type="number" style="width: 130px"></td>
            <td class="num muted">{{ Number(l.qty) > 0 ? formatMoney(Math.round(toMinor(l.amount || 0) / Number(l.qty))) : '' }}</td>
            <td><button v-if="pf.lines.length > 1" class="btn ghost sm" @click="pf.lines.splice(i, 1)">刪除</button></td>
          </tr>
          <tr><td><button class="btn ghost sm" @click="pf.lines.push(pblank())">＋ 料件</button></td><td class="num">未稅</td><td class="num">{{ formatMoney(pNet) }}</td><td /><td /></tr>
          <tr><td /><td class="num">稅額</td><td class="num">{{ formatMoney(pTax) }}</td><td /><td /></tr>
          <tr><td /><td class="num"><strong>合計</strong></td><td class="num"><strong>{{ formatMoney(pNet + pTax) }}</strong></td><td /><td /></tr>
        </tbody>
      </table>
      <p class="muted" style="font-size: .82rem">有發票號碼時自動計算 5% 進項稅額並可扣抵；沒有發票時金額全部記入原料成本。</p>
      <div class="row" style="margin-top: .75rem"><button class="btn" :disabled="!pNet || (pf.payment === 'credit' && !pf.counterparty_code)" @click="buy">記錄並過帳</button></div>
      <table v-if="purchases.length" style="margin-top: 1.2rem">
        <thead><tr><th>單號</th><th>日期</th><th>廠商</th><th>付款</th><th>發票</th><th class="num">未稅</th><th class="num">稅額</th><th class="num">合計</th></tr></thead>
        <tbody>
          <tr v-for="p in purchases" :key="p.id">
            <td>{{ p.doc_no }}</td><td>{{ p.doc_date }}</td><td>{{ p.counterparty_name ?? '—' }}</td><td>{{ p.payment === 'cash' ? '現金' : '賒帳' }}</td><td>{{ p.invoice_no ?? '無' }}</td>
            <td class="num">{{ formatMoney(p.net) }}</td><td class="num">{{ formatMoney(p.tax) }}</td><td class="num">{{ formatMoney(p.total) }}</td>
          </tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
