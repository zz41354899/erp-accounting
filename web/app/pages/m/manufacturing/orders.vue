<script setup lang="ts">
interface Item { sku: string; name: string; kind: string; unit: string; stock_qty: number; unit_cost: number }
interface Order {
  id: number; wo_no: string; product_code: string; product_name: string; unit: string; planned_qty: number; open_date: string; status: string
  closed_date: string | null; good_qty: number | null; scrap_qty: number | null; hours: number; material: number; labor: number; overhead: number
  total: number; unit_cost: number | null; memo: string
}
interface CostEvent { event_date: string; kind: string; ref_no: string; hours: number; material: number; labor: number; overhead: number; memo: string }
interface Material { code: string; name: string; unit: string; qty: number; cost: number; std_qty: number }
interface IssueLine { material: string; qty: number | string }
interface Rates { labor_rate: number; overhead_rate: number }

const items = ref<Item[]>([])
const orders = ref<Order[]>([])
const rates = ref<Rates>({ labor_rate: 0, overhead_rate: 0 })
const error = ref('')
const message = ref('')
const status = ref<'open' | 'closed'>('open')
const nf = reactive({ date: today(), product: '', qty: '', memo: '' })
const sel = ref<Order | null>(null)
const events = ref<CostEvent[]>([])
const materials = ref<Material[]>([])
const action = ref<'issue' | 'labor' | 'complete'>('issue')
const issue = reactive({ date: today(), lines: [] as IssueLine[] })
const lab = reactive({ date: today(), hours: '', memo: '' })
const comp = reactive({ date: today(), good: '', scrap: '' })
const finished = computed(() => items.value.filter(i => i.kind === 'finished'))
const mats = computed(() => items.value.filter(i => i.kind === 'material'))
const shown = computed(() => orders.value.filter(o => o.status === status.value))
const issueCost = computed(() => issue.lines.reduce((s, l) => s + (Number(l.qty) || 0) * (mats.value.find(m => m.sku === l.material)?.unit_cost ?? 0), 0))
const labAmt = computed(() => ({ labor: Math.round((Number(lab.hours) || 0) * rates.value.labor_rate), overhead: Math.round((Number(lab.hours) || 0) * rates.value.overhead_rate) }))
const kindName: Record<string, string> = { material: '領料', labor: '報工', complete: '完工轉出' }
const fmtQty = (q: number) => q.toLocaleString('zh-TW', { maximumFractionDigits: 3 })

async function load() {
  ;[items.value, orders.value, rates.value] = await Promise.all([
    moduleApi<Item[]>('manufacturing', 'items'), moduleApi<Order[]>('manufacturing', 'orders'), moduleApi<Rates>('manufacturing', 'rates'),
  ])
  if (sel.value) await open(orders.value.find(o => o.wo_no === sel.value!.wo_no) ?? null)
}
async function open(o: Order | null) {
  sel.value = o
  if (!o) return
  const d = await moduleApi<{ order: Order; events: CostEvent[]; materials: Material[] }>('manufacturing', 'orders.get', undefined, { wo_no: o.wo_no })
  sel.value = d.order; events.value = d.events; materials.value = d.materials
  if (o.status === 'open') {
    issue.lines = await moduleApi<IssueLine[]>('manufacturing', 'orders.suggest-issue', undefined, { wo_no: o.wo_no })
    if (!issue.lines.length) issue.lines = [{ material: '', qty: '' }]
    comp.good = comp.good || String(o.planned_qty)
  }
}
async function run(fn: () => Promise<string>) {
  error.value = ''; message.value = ''
  try { message.value = await fn(); await load() } catch (e) { error.value = (e as Error).message }
}
const create = () => run(async () => {
  const r = await moduleApi<{ wo_no: string }>('manufacturing', 'orders.create', { date: nf.date, product: nf.product, qty: Number(nf.qty), memo: nf.memo })
  nf.qty = ''; nf.memo = ''; status.value = 'open'
  await load(); await open(orders.value.find(o => o.wo_no === r.wo_no) ?? null); action.value = 'issue'
  return `已開立工單 ${r.wo_no}`
})
const doIssue = () => run(async () => {
  const r = await moduleApi<{ ref_no: string; cost: number }>('manufacturing', 'orders.issue', {
    wo_no: sel.value!.wo_no, date: issue.date, lines: issue.lines.filter(l => l.material && Number(l.qty) > 0).map(l => ({ material: l.material, qty: Number(l.qty) })),
  })
  return `領料完成 ${r.ref_no}，原料成本 ${formatMoney(r.cost)}`
})
const doLabor = () => run(async () => {
  const r = await moduleApi<{ ref_no: string; labor: number; overhead: number }>('manufacturing', 'orders.labor', { wo_no: sel.value!.wo_no, date: lab.date, hours: Number(lab.hours), memo: lab.memo })
  lab.hours = ''; lab.memo = ''
  return `報工完成 ${r.ref_no}：人工 ${formatMoney(r.labor)}、製造費用 ${formatMoney(r.overhead)}`
})
const doComplete = () => run(async () => {
  const r = await moduleApi<{ total: number; unit_cost: number }>('manufacturing', 'orders.complete', { wo_no: sel.value!.wo_no, date: comp.date, good_qty: Number(comp.good), scrap_qty: Number(comp.scrap) || 0 })
  comp.good = ''; comp.scrap = ''
  return `已完工入庫並結案：成本 ${formatMoney(r.total)}，單位成本 ${formatMoney(r.unit_cost)}`
})
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="生產工單" subtitle="開立工單 → 領料 → 報工 → 完工入庫，每張工單自動累計原料、人工與製造費用" icon="layers" />
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>

    <div class="card">
      <strong>開立工單</strong>
      <div class="row" style="margin-top: .5rem">
        <input v-model="nf.date" type="date">
        <select v-model="nf.product" style="min-width: 220px"><option value="">選擇製成品</option><option v-for="p in finished" :key="p.sku" :value="p.sku">{{ p.sku }} {{ p.name }}</option></select>
        <input v-model="nf.qty" type="number" step="0.001" placeholder="預計數量" style="width: 120px">
        <input v-model="nf.memo" placeholder="備註（客戶訂單號碼等）" style="flex: 1">
        <button class="btn" :disabled="!nf.product || !(Number(nf.qty) > 0)" @click="create">開立</button>
      </div>
      <p v-if="!finished.length" class="muted" style="font-size: .85rem">還沒有製成品，請先到「料件與 BOM」新增製成品並設定物料清單。</p>
    </div>

    <div class="layout">
      <div class="card list">
        <div class="row tabs">
          <button class="tab" :class="{ active: status === 'open' }" @click="status = 'open'">生產中 {{ orders.filter(o => o.status === 'open').length }}</button>
          <button class="tab" :class="{ active: status === 'closed' }" @click="status = 'closed'">已完工</button>
        </div>
        <button v-for="o in shown" :key="o.id" class="wo" :class="{ active: sel?.wo_no === o.wo_no }" @click="open(o)">
          <div class="wo-top"><strong>{{ o.wo_no }}</strong><span class="muted">{{ o.open_date }}</span></div>
          <div>{{ o.product_name }} × {{ fmtQty(o.status === 'closed' ? o.good_qty ?? 0 : o.planned_qty) }} {{ o.unit }}</div>
          <div class="wo-cost">{{ o.status === 'closed' ? `單位成本 ${formatMoney(o.unit_cost ?? 0)}` : `在製品 ${formatMoney(o.total)}` }}</div>
        </button>
        <p v-if="!shown.length" class="muted">{{ status === 'open' ? '目前沒有生產中的工單' : '還沒有完工的工單' }}</p>
      </div>

      <div v-if="sel" class="detail">
        <div class="card">
          <div class="row" style="justify-content: space-between">
            <div><strong style="font-size: 1.1rem">{{ sel.wo_no }}</strong>　{{ sel.product_name }} 預計 {{ fmtQty(sel.planned_qty) }} {{ sel.unit }}
              <span class="badge" :class="sel.status">{{ sel.status === 'open' ? '生產中' : `已完工 ${sel.closed_date}` }}</span></div>
            <span class="muted">{{ sel.memo }}</span>
          </div>
          <div class="costs">
            <div><span>原料</span><strong>{{ formatMoney(sel.material) }}</strong></div>
            <div><span>直接人工（{{ fmtQty(sel.hours) }} 小時）</span><strong>{{ formatMoney(sel.labor) }}</strong></div>
            <div><span>製造費用</span><strong>{{ formatMoney(sel.overhead) }}</strong></div>
            <div class="sum"><span>{{ sel.status === 'open' ? '在製品累計' : '完工成本' }}</span><strong>{{ formatMoney(sel.total) }}</strong></div>
            <div v-if="sel.status === 'closed'" class="sum"><span>良品 {{ fmtQty(sel.good_qty ?? 0) }}・報廢 {{ fmtQty(sel.scrap_qty ?? 0) }}，單位成本</span><strong>{{ formatMoney(sel.unit_cost ?? 0) }}</strong></div>
          </div>
        </div>

        <div v-if="sel.status === 'open'" class="card">
          <div class="row tabs">
            <button class="tab" :class="{ active: action === 'issue' }" @click="action = 'issue'">領料</button>
            <button class="tab" :class="{ active: action === 'labor' }" @click="action = 'labor'">報工</button>
            <button class="tab" :class="{ active: action === 'complete' }" @click="action = 'complete'">完工入庫</button>
          </div>
          <template v-if="action === 'issue'">
            <p class="muted" style="font-size: .85rem">已依物料清單帶出尚未領用的數量，可以修改。原料成本以目前的移動平均成本計算。</p>
            <table>
              <thead><tr><th>原料</th><th class="num">庫存</th><th class="num">領用數量</th><th class="num">估計成本</th><th /></tr></thead>
              <tbody>
                <tr v-for="(l, i) in issue.lines" :key="i">
                  <td><select v-model="l.material" style="min-width: 200px"><option value="">選擇原料</option><option v-for="m in mats" :key="m.sku" :value="m.sku">{{ m.name }}（{{ m.unit }}）</option></select></td>
                  <td class="num muted">{{ fmtQty(mats.find(m => m.sku === l.material)?.stock_qty ?? 0) }}</td>
                  <td class="num"><input v-model="l.qty" type="number" step="0.001" style="width: 110px"></td>
                  <td class="num">{{ formatMoney(Math.round((Number(l.qty) || 0) * (mats.find(m => m.sku === l.material)?.unit_cost ?? 0))) }}</td>
                  <td><button class="btn ghost sm" @click="issue.lines.splice(i, 1)">刪除</button></td>
                </tr>
                <tr><td><button class="btn ghost sm" @click="issue.lines.push({ material: '', qty: '' })">＋ 原料</button></td><td /><td class="num">合計</td><td class="num"><strong>{{ formatMoney(Math.round(issueCost)) }}</strong></td><td /></tr>
              </tbody>
            </table>
            <div class="row" style="margin-top: .75rem"><input v-model="issue.date" type="date"><button class="btn" :disabled="!issue.lines.some(l => l.material && Number(l.qty) > 0)" @click="doIssue">領料並過帳</button></div>
          </template>
          <template v-else-if="action === 'labor'">
            <p class="muted" style="font-size: .85rem">每工時人工 {{ formatMoney(rates.labor_rate) }}、製造費用 {{ formatMoney(rates.overhead_rate) }}（在「料件與 BOM」→「分攤率」設定）。實際薪資照常用一般傳票記入「直接人工」，月底在成本分析看多（少）分攤。</p>
            <div class="row">
              <input v-model="lab.date" type="date">
              <input v-model="lab.hours" type="number" step="0.25" placeholder="工時（小時）" style="width: 140px">
              <input v-model="lab.memo" placeholder="備註（班別、人員）" style="flex: 1">
              <button class="btn" :disabled="!(Number(lab.hours) > 0)" @click="doLabor">報工並過帳</button>
            </div>
            <p v-if="Number(lab.hours) > 0" class="muted" style="margin-top: .5rem">人工 {{ formatMoney(labAmt.labor) }} ＋ 製造費用 {{ formatMoney(labAmt.overhead) }} ＝ {{ formatMoney(labAmt.labor + labAmt.overhead) }}</p>
          </template>
          <template v-else>
            <p class="muted" style="font-size: .85rem">完工後工單結案，全部累計成本 {{ formatMoney(sel.total) }} 轉入製成品，報廢的成本由良品吸收。結案後不能再領料或報工。</p>
            <div class="row">
              <input v-model="comp.date" type="date">
              <label>良品 <input v-model="comp.good" type="number" step="0.001" style="width: 110px"></label>
              <label>報廢 <input v-model="comp.scrap" type="number" step="0.001" style="width: 100px"></label>
              <span v-if="Number(comp.good) > 0" class="muted">單位成本約 {{ formatMoney(Math.round(sel.total / Number(comp.good))) }}</span>
              <button class="btn" :disabled="!(Number(comp.good) > 0) || sel.total <= 0" @click="doComplete">完工入庫</button>
            </div>
          </template>
        </div>

        <div class="card">
          <strong>原料用量：實際與標準</strong>
          <table style="margin-top: .5rem">
            <thead><tr><th>原料</th><th class="num">實際領用</th><th class="num">標準用量</th><th class="num">差異</th><th class="num">成本</th></tr></thead>
            <tbody>
              <tr v-for="m in materials" :key="m.code">
                <td>{{ m.name }}</td><td class="num">{{ fmtQty(m.qty) }} {{ m.unit }}</td><td class="num">{{ fmtQty(m.std_qty) }}</td>
                <td class="num" :class="m.qty > m.std_qty ? 'loss' : ''">{{ fmtQty(m.qty - m.std_qty) }}</td><td class="num">{{ formatMoney(m.cost) }}</td>
              </tr>
              <tr v-if="!materials.length"><td colspan="5" class="muted">沒有物料清單，也還沒有領料</td></tr>
            </tbody>
          </table>
          <p class="muted" style="font-size: .8rem">標準用量＝物料清單 × {{ sel.status === 'closed' ? '良品數量' : '預計數量' }}。</p>
        </div>

        <div class="card">
          <strong>成本明細</strong>
          <table style="margin-top: .5rem">
            <thead><tr><th>日期</th><th>單號</th><th>類別</th><th class="num">工時</th><th class="num">原料</th><th class="num">人工</th><th class="num">製造費用</th></tr></thead>
            <tbody>
              <tr v-for="e in events" :key="e.ref_no + e.kind">
                <td>{{ e.event_date }}</td><td>{{ e.ref_no }}</td><td>{{ kindName[e.kind] }}</td><td class="num">{{ e.hours ? fmtQty(e.hours) : '' }}</td>
                <td class="num">{{ formatMoney(e.material) }}</td><td class="num">{{ formatMoney(e.labor) }}</td><td class="num">{{ formatMoney(e.overhead) }}</td>
              </tr>
            </tbody>
          </table>
        </div>
      </div>
      <div v-else class="card muted empty">從左邊選一張工單，進行領料、報工或完工入庫。</div>
    </div>
  </div>
</template>

<style scoped>
.layout { display: grid; grid-template-columns: 300px 1fr; gap: 1.1rem; margin-top: 1.1rem; align-items: start; }
.layout > .card { margin-top: 0; }
.detail { min-width: 0; }
.detail > .card:first-child { margin-top: 0; }
.list { display: flex; flex-direction: column; gap: .5rem; }
.wo { text-align: left; background: #fff; border: 1px solid var(--border, #e5e7eb); border-radius: 10px; padding: .65rem .8rem; cursor: pointer; font: inherit; color: inherit; }
.wo:hover { border-color: #c7d2fe; }
.wo.active { border-color: var(--primary); background: #f5f7ff; }
.wo-top { display: flex; justify-content: space-between; font-size: .9rem; }
.wo-cost { font-size: .82rem; color: var(--primary); margin-top: .2rem; font-variant-numeric: tabular-nums; }
.costs { display: grid; grid-template-columns: repeat(4, 1fr); gap: .75rem; margin-top: .9rem; }
.costs > div { background: #f7f8fb; border-radius: 10px; padding: .6rem .8rem; display: flex; flex-direction: column; gap: .2rem; }
.costs span { font-size: .8rem; color: var(--muted, #6b7280); }
.costs strong { font-variant-numeric: tabular-nums; font-size: 1.05rem; }
.costs .sum { background: #eef2ff; }
.costs .sum strong { color: var(--primary); }
.badge { font-size: .75rem; padding: .15rem .5rem; border-radius: 999px; margin-left: .5rem; }
.badge.open { background: #fff7ed; color: #c2410c; }
.badge.closed { background: #ecfdf5; color: #047857; }
.empty { display: flex; align-items: center; justify-content: center; min-height: 200px; }
.loss { color: var(--danger); }
</style>
