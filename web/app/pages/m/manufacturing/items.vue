<script setup lang="ts">
import type { ImportColumn } from '~/components/ImportBox.vue'
interface Item { id: number; sku: string; name: string; kind: string; unit: string; sale_price: number; std_hours: number; stock_qty: number; stock_cost: number; unit_cost: number }
interface StdCost { code: string; name: string; unit: string; sale_price: number; material: number; labor: number; overhead: number; total: number; margin_bp: number | null; has_bom: boolean }
interface BomLine { material: string; material_name?: string; unit?: string; qty: number | string }

const items = ref<Item[]>([])
const std = ref<StdCost[]>([])
const error = ref('')
const message = ref('')
const tab = ref<'items' | 'bom' | 'rates' | 'count'>('items')
const nf = reactive({ kind: 'material', code: '', name: '', unit: '', sale_price: '', std_hours: '' })
const rf = reactive({ labor_rate: '', overhead_rate: '' })
const product = ref('')
const bom = ref<BomLine[]>([])
const hours = ref('')
const price = ref('')
const counted = reactive<Record<string, string>>({})
const countDate = ref(today())
const mats = computed(() => items.value.filter(i => i.kind === 'material'))
const fins = computed(() => items.value.filter(i => i.kind === 'finished'))
const bomCost = computed(() => bom.value.reduce((s, l) => s + (Number(l.qty) || 0) * (mats.value.find(m => m.sku === l.material)?.unit_cost ?? 0), 0))
const convCost = computed(() => (Number(hours.value) || 0) * ((toMinor(rf.labor_rate || 0)) + toMinor(rf.overhead_rate || 0)))
const fmtQty = (q: number) => q.toLocaleString('zh-TW', { maximumFractionDigits: 3 })
const pct = (bp: number | null) => (bp === null ? '—' : `${(bp / 100).toFixed(1)}%`)

async function load() {
  const [i, s, r] = await Promise.all([
    moduleApi<Item[]>('manufacturing', 'items'), moduleApi<StdCost[]>('manufacturing', 'std-costs'), moduleApi<{ labor_rate: number; overhead_rate: number }>('manufacturing', 'rates'),
  ])
  items.value = i; std.value = s
  rf.labor_rate = String(r.labor_rate / MINOR_UNIT_SCALE); rf.overhead_rate = String(r.overhead_rate / MINOR_UNIT_SCALE)
}
async function run(fn: () => Promise<string>) {
  error.value = ''; message.value = ''
  try { message.value = await fn(); await load() } catch (e) { error.value = (e as Error).message }
}
const add = () => run(async () => {
  await moduleApi('manufacturing', 'items.create', { code: nf.code, name: nf.name, kind: nf.kind, unit: nf.unit, sale_price: toMinor(nf.sale_price || 0), std_hours: Number(nf.std_hours) || 0 })
  const m = `已新增 ${nf.name}`; Object.assign(nf, { code: '', name: '', sale_price: '', std_hours: '' }); return m
})
async function pick(code: string) {
  product.value = code; tab.value = 'bom'
  const p = fins.value.find(f => f.sku === code)
  hours.value = String(p?.std_hours ?? ''); price.value = p ? String(p.sale_price / MINOR_UNIT_SCALE) : ''
  bom.value = await moduleApi<BomLine[]>('manufacturing', 'bom', undefined, { product: code })
  if (!bom.value.length) bom.value = [{ material: '', qty: '' }]
}
const saveBom = () => run(async () => {
  await moduleApi('manufacturing', 'bom.set', { product: product.value, lines: bom.value.filter(l => l.material && Number(l.qty) > 0).map(l => ({ material: l.material, qty: Number(l.qty) })) })
  await moduleApi('manufacturing', 'items.update', { code: product.value, std_hours: Number(hours.value) || 0, sale_price: toMinor(price.value || 0) })
  return '已儲存物料清單與標準工時'
})
const saveRates = () => run(async () => {
  await moduleApi('manufacturing', 'rates.set', { labor_rate: toMinor(rf.labor_rate || 0), overhead_rate: toMinor(rf.overhead_rate || 0) })
  return '已更新分攤率，之後的報工會用新的費率'
})
const doCount = () => run(async () => {
  const lines = items.value.filter(i => counted[i.sku] !== undefined && counted[i.sku] !== '').map(i => ({ item: i.sku, qty: Number(counted[i.sku]) }))
  const r = await moduleApi<{ doc_no: string; variance: number }>('manufacturing', 'count.create', { date: countDate.value, lines })
  for (const k of Object.keys(counted)) counted[k] = ''
  return `盤點完成 ${r.doc_no}，${r.variance < 0 ? '盤損' : '盤盈'} ${formatMoney(Math.abs(r.variance))}`
})
const cols: ImportColumn[] = [
  { key: 'code', label: '料號', required: true, example: 'WOOD' },
  { key: 'name', label: '名稱', required: true, example: '松木板材' },
  { key: 'kind', label: '類別（原料／製成品）', example: '原料' },
  { key: 'unit', label: '單位', example: '公斤' },
  { key: 'price', label: '未稅售價', example: '' },
  { key: 'hours', label: '標準工時', example: '' },
]
async function importRow(r: Record<string, string>) {
  const kind = /製成品|成品|finished/.test(r.kind ?? '') ? 'finished' : 'material'
  await moduleApi('manufacturing', 'items.create', { code: r.code, name: r.name, kind, unit: r.unit ?? '', sale_price: toMinor(r.price || 0), std_hours: Number(r.hours) || 0 })
}
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="料件與 BOM" subtitle="原料與製成品、物料清單、標準成本、人工與製造費用分攤率、盤點" icon="package" />
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>

    <div class="row tabs">
      <button class="tab" :class="{ active: tab === 'items' }" @click="tab = 'items'">料件</button>
      <button class="tab" :class="{ active: tab === 'bom' }" @click="tab = 'bom'">物料清單與標準成本</button>
      <button class="tab" :class="{ active: tab === 'rates' }" @click="tab = 'rates'">分攤率</button>
      <button class="tab" :class="{ active: tab === 'count' }" @click="tab = 'count'">盤點</button>
    </div>

    <template v-if="tab === 'items'">
      <div v-for="g in [{ k: 'finished', t: '製成品', list: fins }, { k: 'material', t: '原料', list: mats }]" :key="g.k" class="card">
        <strong>{{ g.t }}</strong>
        <table style="margin-top: .5rem">
          <thead><tr><th>料號</th><th>名稱</th><th>單位</th><th v-if="g.k === 'finished'" class="num">售價</th><th v-if="g.k === 'finished'" class="num">標準工時</th><th class="num">庫存</th><th class="num">庫存成本</th><th class="num">平均成本</th><th v-if="g.k === 'finished'" /></tr></thead>
          <tbody>
            <tr v-for="i in g.list" :key="i.sku">
              <td>{{ i.sku }}</td><td>{{ i.name }}</td><td>{{ i.unit }}</td>
              <td v-if="g.k === 'finished'" class="num">{{ formatMoney(i.sale_price) }}</td><td v-if="g.k === 'finished'" class="num">{{ fmtQty(i.std_hours) }} 小時</td>
              <td class="num">{{ fmtQty(i.stock_qty) }}</td><td class="num">{{ formatMoney(i.stock_cost) }}</td><td class="num">{{ formatMoney(i.unit_cost) }}</td>
              <td v-if="g.k === 'finished'"><button class="btn ghost sm" @click="pick(i.sku)">物料清單</button></td>
            </tr>
            <tr v-if="!g.list.length"><td colspan="9" class="muted">還沒有{{ g.t }}</td></tr>
            <tr v-else class="grand"><td /><td>合計</td><td /><td v-if="g.k === 'finished'" /><td v-if="g.k === 'finished'" /><td /><td class="num">{{ formatMoney(g.list.reduce((s, i) => s + i.stock_cost, 0)) }}</td><td /><td v-if="g.k === 'finished'" /></tr>
          </tbody>
        </table>
      </div>
      <div class="card">
        <strong>新增料件</strong>
        <div class="row" style="margin-top: .5rem">
          <select v-model="nf.kind"><option value="material">原料</option><option value="finished">製成品</option></select>
          <input v-model="nf.code" placeholder="料號" style="width: 110px">
          <input v-model="nf.name" placeholder="名稱">
          <input v-model="nf.unit" :placeholder="nf.kind === 'finished' ? '單位（個）' : '單位（公斤）'" style="width: 110px">
          <template v-if="nf.kind === 'finished'">
            <input v-model="nf.sale_price" type="number" placeholder="未稅售價" style="width: 120px">
            <input v-model="nf.std_hours" type="number" step="0.01" placeholder="標準工時" style="width: 110px">
          </template>
          <button class="btn" :disabled="!nf.code || !nf.name" @click="add">新增</button>
        </div>
        <ImportBox :columns="cols" template="料件範本" :import-row="importRow" @done="load" />
      </div>
    </template>

    <template v-else-if="tab === 'bom'">
      <div class="card">
        <div class="row">
          <strong>物料清單</strong>
          <select :value="product" style="min-width: 220px" @change="pick(($event.target as HTMLSelectElement).value)"><option value="">選擇製成品</option><option v-for="f in fins" :key="f.sku" :value="f.sku">{{ f.sku }} {{ f.name }}</option></select>
        </div>
        <template v-if="product">
          <p class="muted" style="font-size: .85rem">每生產 1 {{ fins.find(f => f.sku === product)?.unit }}需要的原料用量。修改後只影響之後開立的工單領料建議與標準成本。</p>
          <table>
            <thead><tr><th>原料</th><th class="num">用量</th><th class="num">平均成本</th><th class="num">原料成本</th><th /></tr></thead>
            <tbody>
              <tr v-for="(l, i) in bom" :key="i">
                <td><select v-model="l.material" style="min-width: 220px"><option value="">選擇原料</option><option v-for="m in mats" :key="m.sku" :value="m.sku">{{ m.name }}（{{ m.unit }}）</option></select></td>
                <td class="num"><input v-model="l.qty" type="number" step="0.001" style="width: 110px"></td>
                <td class="num muted">{{ formatMoney(mats.find(m => m.sku === l.material)?.unit_cost ?? 0) }}</td>
                <td class="num">{{ formatMoney(Math.round((Number(l.qty) || 0) * (mats.find(m => m.sku === l.material)?.unit_cost ?? 0))) }}</td>
                <td><button class="btn ghost sm" @click="bom.splice(i, 1)">刪除</button></td>
              </tr>
              <tr><td><button class="btn ghost sm" @click="bom.push({ material: '', qty: '' })">＋ 原料</button></td><td /><td class="num">原料</td><td class="num">{{ formatMoney(Math.round(bomCost)) }}</td><td /></tr>
              <tr><td /><td class="num"><input v-model="hours" type="number" step="0.01" style="width: 110px" title="標準工時"></td><td class="num">小時 × 費率</td><td class="num">{{ formatMoney(Math.round(convCost)) }}</td><td /></tr>
              <tr class="grand"><td /><td class="num"><input v-model="price" type="number" style="width: 110px" title="未稅售價"></td><td class="num">標準成本</td><td class="num">{{ formatMoney(Math.round(bomCost + convCost)) }}</td><td /></tr>
            </tbody>
          </table>
          <p class="muted" style="font-size: .8rem">第二列填標準工時，第三列填未稅售價。</p>
          <div class="row" style="margin-top: .75rem"><button class="btn" @click="saveBom">儲存</button></div>
        </template>
      </div>
      <div class="card">
        <strong>標準成本與毛利</strong>
        <table style="margin-top: .5rem">
          <thead><tr><th>製成品</th><th class="num">原料</th><th class="num">人工</th><th class="num">製造費用</th><th class="num">標準成本</th><th class="num">售價</th><th class="num">毛利率</th></tr></thead>
          <tbody>
            <tr v-for="s in std" :key="s.code" class="click" @click="pick(s.code)">
              <td>{{ s.name }} <span v-if="!s.has_bom" class="muted">（未設 BOM）</span></td>
              <td class="num">{{ formatMoney(s.material) }}</td><td class="num">{{ formatMoney(s.labor) }}</td><td class="num">{{ formatMoney(s.overhead) }}</td>
              <td class="num"><strong>{{ formatMoney(s.total) }}</strong></td><td class="num">{{ formatMoney(s.sale_price) }}</td>
              <td class="num" :class="(s.margin_bp ?? 0) < 1500 ? 'loss' : 'gain'">{{ pct(s.margin_bp) }}</td>
            </tr>
          </tbody>
        </table>
      </div>
    </template>

    <div v-else-if="tab === 'rates'" class="card">
      <strong>人工與製造費用分攤率</strong>
      <p class="muted" style="font-size: .88rem; max-width: 720px">報工時依工時把人工與製造費用計入工單。費率可以用「預計全年直接人工（或製造費用）÷ 預計全年直接工時」估算。
        實際的薪資、廠房租金、水電、機器折舊照常用一般傳票記到「直接人工」與「製造費用」科目，兩者的差額就是多（少）分攤，在成本分析頁可以看到。</p>
      <div class="row" style="margin-top: .5rem">
        <label>每工時直接人工 <input v-model="rf.labor_rate" type="number" style="width: 120px"> 元</label>
        <label>每工時製造費用 <input v-model="rf.overhead_rate" type="number" style="width: 120px"> 元</label>
        <button class="btn" @click="saveRates">儲存</button>
      </div>
    </div>

    <div v-else class="card">
      <div class="row" style="justify-content: space-between">
        <strong>盤點</strong>
        <label class="muted">盤點日 <input v-model="countDate" type="date"></label>
      </div>
      <p class="muted" style="font-size: .85rem">填實際數量，沒填的料件不調整。差額記入「存貨盤損（盈）」。</p>
      <table>
        <thead><tr><th>料件</th><th>類別</th><th class="num">帳上數量</th><th class="num">平均成本</th><th class="num">實際數量</th><th class="num">差異</th></tr></thead>
        <tbody>
          <tr v-for="g in items" :key="g.sku">
            <td>{{ g.name }}</td><td class="muted">{{ g.kind === 'finished' ? '製成品' : '原料' }}</td><td class="num">{{ fmtQty(g.stock_qty) }} {{ g.unit }}</td><td class="num">{{ formatMoney(g.unit_cost) }}</td>
            <td class="num"><input v-model="counted[g.sku]" type="number" step="0.001" style="width: 110px"></td>
            <td class="num" :class="counted[g.sku] && Number(counted[g.sku]) < g.stock_qty ? 'loss' : ''">{{ counted[g.sku] ? fmtQty(Number(counted[g.sku]) - g.stock_qty) : '' }}</td>
          </tr>
        </tbody>
      </table>
      <div class="row" style="margin-top: .75rem"><button class="btn" @click="doCount">完成盤點並過帳</button></div>
    </div>
  </div>
</template>

<style scoped>
.loss { color: var(--danger); }
.gain { color: #047857; }
.click { cursor: pointer; }
.click:hover td { background: #f7f8fb; }
</style>
