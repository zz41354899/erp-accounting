<script setup lang="ts">
import type { ImportColumn } from '~/components/ImportBox.vue'
interface Ingredient { id: number; sku: string; name: string; unit: string; stock_qty: number; stock_cost: number; unit_cost: number }
interface Purchase { id: number; doc_no: string; doc_date: string; counterparty_name: string | null; payment: string; invoice_no: string | null; net: number; tax: number; deductible: boolean; total: number; memo: string }

const ingredients = ref<Ingredient[]>([])
const purchases = ref<Purchase[]>([])
const cps = ref<Counterparty[]>([])
const vatMode = ref('general')
const error = ref('')
const message = ref('')
const tab = ref<'purchase' | 'count' | 'list'>('purchase')
const nf = reactive({ code: '', name: '', unit: '公斤' })
const blank = () => ({ ingredient: '', qty: '', amount: '' })
const pf = reactive({ date: today(), counterparty_code: '', payment: 'cash', invoice_no: '', memo: '', lines: [blank()] })
const counted = reactive<Record<string, string>>({})
const countDate = ref(today())
const net = computed(() => pf.lines.reduce((s, l) => s + toMinor(l.amount || 0), 0))
const tax = computed(() => (pf.invoice_no && vatMode.value === 'general' ? Math.round(net.value * 0.05 / MINOR_UNIT_SCALE) * MINOR_UNIT_SCALE : 0))
const stockTotal = computed(() => ingredients.value.reduce((s, i) => s + i.stock_cost, 0))

async function load() {
  ;[ingredients.value, purchases.value, cps.value] = await Promise.all([
    moduleApi<Ingredient[]>('restaurant', 'ingredients'), moduleApi<Purchase[]>('restaurant', 'purchases'), api<Counterparty[]>('/counterparties'),
  ])
  vatMode.value = (await moduleApi<{ vat_mode: string }>('restaurant', 'settings')).vat_mode
}
async function run(fn: () => Promise<string>) {
  error.value = ''; message.value = ''
  try { message.value = await fn(); await load() } catch (e) { error.value = (e as Error).message }
}
const addIngredient = () => run(async () => {
  await moduleApi('restaurant', 'ingredients.create', nf)
  const m = `已新增 ${nf.name}`; Object.assign(nf, { code: '', name: '' }); return m
})
const buy = () => run(async () => {
  const r = await moduleApi<{ doc_no: string }>('restaurant', 'purchases.create', {
    date: pf.date, counterparty_code: pf.counterparty_code || null, payment: pf.payment, invoice_no: pf.invoice_no || null, memo: pf.memo,
    lines: pf.lines.filter(l => l.ingredient && Number(l.qty) > 0).map(l => ({ ingredient: l.ingredient, qty: Number(l.qty), amount: toMinor(l.amount || 0) })),
  })
  pf.lines = [blank()]; pf.invoice_no = ''; pf.memo = ''
  return `已記錄進貨 ${r.doc_no}`
})
const doCount = () => run(async () => {
  const lines = ingredients.value.filter(i => counted[i.sku] !== undefined && counted[i.sku] !== '').map(i => ({ ingredient: i.sku, qty: Number(counted[i.sku]) }))
  const r = await moduleApi<{ doc_no: string; variance: number }>('restaurant', 'count.create', { date: countDate.value, lines })
  for (const k of Object.keys(counted)) counted[k] = ''
  return `盤點完成 ${r.doc_no}，${r.variance < 0 ? '盤損' : '盤盈'} ${formatMoney(Math.abs(r.variance))}`
})
const cols: ImportColumn[] = [
  { key: 'code', label: '食材代碼', required: true, example: 'BEEF' },
  { key: 'name', label: '食材名稱', required: true, example: '牛肋條' },
  { key: 'unit', label: '單位', example: '公斤' },
]
async function importRow(r: Record<string, string>) { await moduleApi('restaurant', 'ingredients.create', { code: r.code, name: r.name, unit: r.unit || '公斤' }) }
const fmtQty = (q: number) => q.toLocaleString('zh-TW', { maximumFractionDigits: 3 })
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="食材與進貨" subtitle="食材進貨（有沒有發票都可以）、庫存與平均成本、定期盤點" icon="package" />
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>

    <div class="row tabs">
      <button class="tab" :class="{ active: tab === 'purchase' }" @click="tab = 'purchase'">進貨</button>
      <button class="tab" :class="{ active: tab === 'count' }" @click="tab = 'count'">盤點</button>
      <button class="tab" :class="{ active: tab === 'list' }" @click="tab = 'list'">食材清單</button>
    </div>

    <div v-if="tab === 'purchase'" class="card">
      <strong>記錄進貨</strong>
      <p class="muted" style="font-size: .85rem">傳統市場買菜沒有發票也可以記，金額就是實付金額。{{ vatMode === 'general' ? '有發票時自動計算 5% 進項稅額。' : '小規模營業人：請輸入含稅實付金額，進項稅額不扣抵。' }}</p>
      <div class="row">
        <input v-model="pf.date" type="date">
        <select v-model="pf.counterparty_code"><option value="">不指定廠商（市場現購）</option><option v-for="c in cps.filter(c => c.kind !== 'customer')" :key="c.code" :value="c.code">{{ c.code }} {{ c.name }}</option></select>
        <select v-model="pf.payment"><option value="cash">現金</option><option value="credit">賒帳（月結）</option></select>
        <input v-model="pf.invoice_no" placeholder="發票號碼（沒有可空白）" style="width: 190px">
        <input v-model="pf.memo" placeholder="備註" style="flex: 1">
      </div>
      <table style="margin-top: .75rem">
        <thead><tr><th>食材</th><th class="num">數量</th><th class="num">金額（未稅）</th><th class="num">單價</th><th /></tr></thead>
        <tbody>
          <tr v-for="(l, i) in pf.lines" :key="i">
            <td><select v-model="l.ingredient" style="min-width: 220px"><option value="">選擇食材</option><option v-for="g in ingredients" :key="g.sku" :value="g.sku">{{ g.name }}（{{ g.unit }}）</option></select></td>
            <td class="num"><input v-model="l.qty" type="number" step="0.001" style="width: 110px"></td>
            <td class="num"><input v-model="l.amount" type="number" style="width: 130px"></td>
            <td class="num muted">{{ Number(l.qty) > 0 ? formatMoney(Math.round(toMinor(l.amount || 0) / Number(l.qty))) : '' }}</td>
            <td><button v-if="pf.lines.length > 1" class="btn ghost sm" @click="pf.lines.splice(i, 1)">刪除</button></td>
          </tr>
          <tr><td><button class="btn ghost sm" @click="pf.lines.push(blank())">＋ 食材</button></td><td class="num">未稅</td><td class="num">{{ formatMoney(net) }}</td><td /><td /></tr>
          <tr><td /><td class="num">稅額</td><td class="num">{{ formatMoney(tax) }}</td><td /><td /></tr>
          <tr><td /><td class="num"><strong>合計</strong></td><td class="num"><strong>{{ formatMoney(net + tax) }}</strong></td><td /><td /></tr>
        </tbody>
      </table>
      <div class="row" style="margin-top: .75rem"><button class="btn" :disabled="!net || (pf.payment === 'credit' && !pf.counterparty_code)" @click="buy">記錄並過帳</button></div>
      <table v-if="purchases.length" style="margin-top: 1.2rem">
        <thead><tr><th>單號</th><th>日期</th><th>廠商</th><th>付款</th><th>發票</th><th class="num">未稅</th><th class="num">稅額</th><th class="num">合計</th></tr></thead>
        <tbody>
          <tr v-for="p in purchases" :key="p.id">
            <td>{{ p.doc_no }}</td><td>{{ p.doc_date }}</td><td>{{ p.counterparty_name ?? '市場現購' }}</td><td>{{ p.payment === 'cash' ? '現金' : '賒帳' }}</td>
            <td>{{ p.invoice_no ?? '無' }}<span v-if="p.tax && !p.deductible" class="muted">（不扣抵）</span></td>
            <td class="num">{{ formatMoney(p.net) }}</td><td class="num">{{ formatMoney(p.tax) }}</td><td class="num">{{ formatMoney(p.total) }}</td>
          </tr>
        </tbody>
      </table>
    </div>

    <div v-else-if="tab === 'count'" class="card">
      <div class="row" style="justify-content: space-between">
        <strong>盤點</strong>
        <label class="muted">盤點日 <input v-model="countDate" type="date"></label>
      </div>
      <p class="muted" style="font-size: .85rem">填實際剩下的數量，沒填的食材不調整。帳上與實際的差額記入「存貨盤損（盈）」，建議每週或每月月底盤點一次。</p>
      <table>
        <thead><tr><th>食材</th><th class="num">帳上數量</th><th class="num">平均成本</th><th class="num">實際數量</th><th class="num">差異</th></tr></thead>
        <tbody>
          <tr v-for="g in ingredients" :key="g.sku">
            <td>{{ g.name }}</td><td class="num">{{ fmtQty(g.stock_qty) }} {{ g.unit }}</td><td class="num">{{ formatMoney(g.unit_cost) }}</td>
            <td class="num"><input v-model="counted[g.sku]" type="number" step="0.001" style="width: 110px"></td>
            <td class="num" :class="counted[g.sku] !== undefined && counted[g.sku] !== '' && Number(counted[g.sku]) < g.stock_qty ? 'loss' : ''">
              {{ counted[g.sku] !== undefined && counted[g.sku] !== '' ? fmtQty(Number(counted[g.sku]) - g.stock_qty) : '' }}
            </td>
          </tr>
        </tbody>
      </table>
      <div class="row" style="margin-top: .75rem"><button class="btn" @click="doCount">完成盤點並過帳</button></div>
    </div>

    <div v-else class="card">
      <strong>食材清單</strong>
      <table style="margin-top: .5rem">
        <thead><tr><th>代碼</th><th>食材</th><th>單位</th><th class="num">庫存數量</th><th class="num">庫存成本</th><th class="num">平均成本／單位</th></tr></thead>
        <tbody>
          <tr v-for="g in ingredients" :key="g.sku">
            <td>{{ g.sku }}</td><td>{{ g.name }}</td><td>{{ g.unit }}</td>
            <td class="num" :class="g.stock_qty < 0 ? 'loss' : ''">{{ fmtQty(g.stock_qty) }}</td><td class="num">{{ formatMoney(g.stock_cost) }}</td><td class="num">{{ formatMoney(g.unit_cost) }}</td>
          </tr>
          <tr class="grand"><td /><td>合計</td><td /><td /><td class="num">{{ formatMoney(stockTotal) }}</td><td /></tr>
        </tbody>
      </table>
      <p class="muted" style="font-size: .82rem">庫存成本合計應等於總帳「原料」科目。數量為負表示實際用量比食譜多，盤點後會調整。</p>
      <div class="row" style="margin-top: .75rem">
        <input v-model="nf.code" placeholder="代碼" style="width: 100px">
        <input v-model="nf.name" placeholder="食材名稱">
        <input v-model="nf.unit" placeholder="單位" style="width: 80px">
        <button class="btn" :disabled="!nf.code || !nf.name" @click="addIngredient">新增食材</button>
      </div>
      <ImportBox :columns="cols" template="食材範本" :import-row="importRow" @done="load" />
    </div>
  </div>
</template>

<style scoped>
.loss { color: var(--danger); }
</style>
