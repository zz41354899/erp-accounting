<script setup lang="ts">
interface Project {
  id: number; code: string; name: string; customer_code: string; customer_name: string; contract_amount: number; retention_bp: number
  start_date: string; end_date: string | null; site: string; status: string; completed_date: string | null
  est_cost: number; cum_cost: number; billed: number; retention_held: number; recognized: number; pct_bp: number
}
interface Cat { category: string; label: string; budget: number; actual: number }
interface Rev { revised_at: string; contract_amount: number; est_cost: number; memo: string }
interface Rec { as_of: string; pct_bp: number; cum_cost: number; est_cost: number; cum_revenue: number; provision: number }
const CATS = [['material', '材料'], ['subcontract', '外包'], ['labor', '人工'], ['equipment', '機具設備'], ['other', '其他']] as const

const projects = ref<Project[]>([])
const cps = ref<Counterparty[]>([])
const error = ref('')
const message = ref('')
const showNew = ref(false)
const nf = reactive({ code: '', name: '', customer_code: '', contract: '', retention: '5', start_date: today(), end_date: '', site: '', budgets: {} as Record<string, string> })
const sel = ref<Project | null>(null)
const cats = ref<Cat[]>([])
const revs = ref<Rev[]>([])
const recs = ref<Rec[]>([])
const rv = reactive({ contract: '', memo: '', budgets: {} as Record<string, string> })
const doneDate = ref(today())
const nfEst = computed(() => Object.values(nf.budgets).reduce((s, v) => s + toMinor(v || 0), 0))
const pct = (bp: number) => `${(bp / 100).toFixed(1)}%`
const margin = (contract: number, cost: number) => (contract ? pct(Math.round((contract - cost) * 10000 / contract)) : '—')

async function load() {
  ;[projects.value, cps.value] = await Promise.all([moduleApi<Project[]>('construction', 'projects'), api<Counterparty[]>('/counterparties')])
  if (sel.value) await open(sel.value.code)
  else if (projects.value[0]) await open(projects.value[0].code)
}
async function open(code: string) {
  const d = await moduleApi<{ project: Project; categories: Cat[]; revisions: Rev[]; recognitions: Rec[] }>('construction', 'projects.get', undefined, { code })
  sel.value = d.project; cats.value = d.categories; revs.value = d.revisions; recs.value = d.recognitions
  rv.contract = String(d.project.contract_amount / MINOR_UNIT_SCALE); rv.memo = ''
  rv.budgets = Object.fromEntries(d.categories.map(c => [c.category, String(c.budget / MINOR_UNIT_SCALE)]))
}
async function run(fn: () => Promise<string>) {
  error.value = ''; message.value = ''
  try { message.value = await fn(); await load() } catch (e) { error.value = (e as Error).message }
}
const create = () => run(async () => {
  await moduleApi('construction', 'projects.create', {
    code: nf.code, name: nf.name, customer_code: nf.customer_code, contract_amount: toMinor(nf.contract || 0), retention_bp: Math.round(Number(nf.retention || 0) * 100),
    start_date: nf.start_date, end_date: nf.end_date || null, site: nf.site,
    budgets: Object.fromEntries(Object.entries(nf.budgets).filter(([, v]) => v !== '').map(([k, v]) => [k, toMinor(v)])),
  })
  const code = nf.code
  Object.assign(nf, { code: '', name: '', contract: '', site: '', budgets: {} }); showNew.value = false
  sel.value = { code } as Project
  return '已建立工程合約'
})
const revise = () => run(async () => {
  await moduleApi('construction', 'projects.revise', {
    code: sel.value!.code, contract_amount: toMinor(rv.contract || 0), memo: rv.memo,
    budgets: Object.fromEntries(Object.entries(rv.budgets).map(([k, v]) => [k, toMinor(v || 0)])),
  })
  return '已更新合約與預算；下次認列時依新的完工比例調整'
})
const complete = () => run(async () => {
  const r = await moduleApi<{ cum_revenue: number }>('construction', 'projects.complete', { code: sel.value!.code, date: doneDate.value })
  return `已完工結案，工程收入 ${formatMoney(r.cum_revenue)}`
})
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="工程合約" subtitle="合約金額、保留款、各類預算，以及預算與實際成本比較" icon="building">
      <button class="btn" @click="showNew = !showNew">{{ showNew ? '取消' : '＋ 新增工程' }}</button>
    </PageHeader>
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>

    <div v-if="showNew" class="card">
      <strong>新增工程合約</strong>
      <div class="form">
        <label>工程代碼<input v-model="nf.code" placeholder="例如 H2601"></label>
        <label>工程名稱<input v-model="nf.name" placeholder="例如 西屯陳宅新建工程"></label>
        <label>業主<select v-model="nf.customer_code"><option value="">選擇業主</option><option v-for="c in cps.filter(c => c.kind !== 'vendor')" :key="c.code" :value="c.code">{{ c.code }} {{ c.name }}</option></select></label>
        <label>合約總價（未稅）<input v-model="nf.contract" type="number"></label>
        <label>業主保留款 %<input v-model="nf.retention" type="number" step="0.5"></label>
        <label>工地<input v-model="nf.site"></label>
        <label>開工日<input v-model="nf.start_date" type="date"></label>
        <label>預定完工<input v-model="nf.end_date" type="date"></label>
      </div>
      <div class="muted" style="margin: .8rem 0 .4rem; font-size: .85rem">預算（預估總成本）：完工比例＝累計成本 ÷ 預估總成本</div>
      <div class="form">
        <label v-for="[k, l] in CATS" :key="k">{{ l }}<input v-model="nf.budgets[k]" type="number"></label>
        <div class="est"><span class="muted">預估總成本</span><strong>{{ formatMoney(nfEst) }}</strong><span class="muted">預估毛利率 {{ margin(toMinor(nf.contract || 0), nfEst) }}</span></div>
      </div>
      <div class="row" style="margin-top: .8rem"><button class="btn" :disabled="!nf.code || !nf.name || !nf.customer_code || !(Number(nf.contract) > 0)" @click="create">建立</button></div>
    </div>

    <div class="layout">
      <div class="list">
        <button v-for="p in projects" :key="p.code" class="pj card" :class="{ active: sel?.code === p.code }" @click="open(p.code)">
          <div class="pj-top"><strong>{{ p.name }}</strong><span class="badge" :class="p.status">{{ p.status === 'active' ? '施工中' : '已完工' }}</span></div>
          <div class="muted" style="font-size: .82rem">{{ p.code }}・{{ p.customer_name }}</div>
          <div class="bar"><span :style="{ width: `${Math.min(100, p.pct_bp / 100)}%` }" /></div>
          <div class="pj-foot"><span>完工 {{ pct(p.pct_bp) }}</span><span>{{ formatMoney(p.contract_amount) }}</span></div>
        </button>
        <p v-if="!projects.length" class="muted card">還沒有工程，按右上角「新增工程」。</p>
      </div>

      <div v-if="sel && sel.id" class="detail">
        <div class="card">
          <div class="row" style="justify-content: space-between">
            <div><strong style="font-size: 1.1rem">{{ sel.name }}</strong> <span class="muted">{{ sel.code }}・{{ sel.customer_name }}・{{ sel.site }}</span></div>
            <span class="muted">{{ sel.start_date }} ～ {{ sel.completed_date ?? sel.end_date ?? '' }}</span>
          </div>
          <div class="tiles">
            <div><span>合約總價</span><strong>{{ formatMoney(sel.contract_amount) }}</strong></div>
            <div><span>預估成本・毛利率</span><strong>{{ formatMoney(sel.est_cost) }}</strong><em>{{ margin(sel.contract_amount, sel.est_cost) }}</em></div>
            <div><span>累計成本</span><strong>{{ formatMoney(sel.cum_cost) }}</strong><em :class="{ loss: sel.cum_cost > sel.est_cost }">預算的 {{ sel.est_cost ? pct(Math.round(sel.cum_cost * 10000 / sel.est_cost)) : '—' }}</em></div>
            <div><span>已估驗・保留款</span><strong>{{ formatMoney(sel.billed) }}</strong><em>保留 {{ formatMoney(sel.retention_held) }}</em></div>
            <div class="hi"><span>已認列收入（{{ pct(sel.pct_bp) }}）</span><strong>{{ formatMoney(sel.recognized) }}</strong></div>
          </div>
        </div>

        <div class="card">
          <strong>預算與實際</strong>
          <table style="margin-top: .5rem">
            <thead><tr><th>類別</th><th class="num">預算</th><th class="num">實際</th><th>使用率</th><th class="num">剩餘</th></tr></thead>
            <tbody>
              <tr v-for="c in cats" :key="c.category">
                <td>{{ c.label }}</td><td class="num">{{ formatMoney(c.budget) }}</td><td class="num">{{ formatMoney(c.actual) }}</td>
                <td><div class="bar sm"><span :class="{ over: c.actual > c.budget }" :style="{ width: `${c.budget ? Math.min(100, c.actual / c.budget * 100) : c.actual ? 100 : 0}%` }" /></div></td>
                <td class="num" :class="{ loss: c.actual > c.budget }">{{ formatMoney(c.budget - c.actual) }}</td>
              </tr>
            </tbody>
          </table>
        </div>

        <div v-if="sel.status === 'active'" class="card">
          <strong>追加減帳・修正預算</strong>
          <p class="muted" style="font-size: .85rem">已認列的收入不追溯修改，下次認列時依新的完工比例調整（會計估計變動）。</p>
          <div class="form">
            <label>合約總價<input v-model="rv.contract" type="number"></label>
            <label v-for="c in cats" :key="c.category">{{ c.label }}預算<input v-model="rv.budgets[c.category]" type="number"></label>
            <label style="grid-column: span 2">說明<input v-model="rv.memo" placeholder="例如 追加車庫工程"></label>
          </div>
          <div class="row" style="margin-top: .75rem">
            <button class="btn ghost" @click="revise">儲存變更</button>
            <span style="flex: 1" />
            <input v-model="doneDate" type="date">
            <button class="btn" :disabled="sel.billed !== sel.contract_amount" :title="sel.billed !== sel.contract_amount ? '累計估驗要等於合約金額才能結案' : ''" @click="complete">完工結案</button>
          </div>
          <p v-if="sel.billed !== sel.contract_amount" class="muted" style="font-size: .8rem; text-align: right">還有 {{ formatMoney(sel.contract_amount - sel.billed) }} 未估驗，最後一期估驗後才能結案。</p>
        </div>

        <div class="cols">
          <div class="card">
            <strong>收入認列紀錄</strong>
            <table style="margin-top: .5rem">
              <thead><tr><th>日期</th><th class="num">完工比例</th><th class="num">累計收入</th><th class="num">負債準備</th></tr></thead>
              <tbody>
                <tr v-for="r in recs" :key="r.as_of + r.cum_revenue"><td class="nw">{{ r.as_of }}</td><td class="num">{{ pct(r.pct_bp) }}</td><td class="num">{{ formatMoney(r.cum_revenue) }}</td><td class="num">{{ formatMoney(r.provision) }}</td></tr>
                <tr v-if="!recs.length"><td colspan="4" class="muted">還沒有認列，月底到「工程損益」執行</td></tr>
              </tbody>
            </table>
          </div>
          <div class="card">
            <strong>合約變更紀錄</strong>
            <table style="margin-top: .5rem">
              <thead><tr><th>時間</th><th class="num">合約</th><th class="num">預估成本</th><th>說明</th></tr></thead>
              <tbody><tr v-for="r in revs" :key="r.revised_at + r.est_cost"><td class="nw">{{ r.revised_at.slice(0, 10) }}</td><td class="num">{{ formatMoney(r.contract_amount) }}</td><td class="num">{{ formatMoney(r.est_cost) }}</td><td>{{ r.memo }}</td></tr></tbody>
            </table>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.form { display: grid; grid-template-columns: repeat(4, 1fr); gap: .7rem 1rem; margin-top: .6rem; }
.form input, .form select { width: 100%; min-width: 0; box-sizing: border-box; }
.form label { display: flex; flex-direction: column; gap: .25rem; font-size: .82rem; color: var(--muted, #6b7280); }
.est { display: flex; flex-direction: column; justify-content: center; gap: .1rem; }
.est strong { font-size: 1.1rem; font-variant-numeric: tabular-nums; }
.layout { display: grid; grid-template-columns: 300px 1fr; gap: 1.1rem; margin-top: 1.1rem; align-items: start; }
.list { display: flex; flex-direction: column; gap: .7rem; }
.list > .card, .detail > .card:first-child { margin-top: 0; }
.detail { min-width: 0; }
.pj { text-align: left; cursor: pointer; font: inherit; color: inherit; padding: .9rem 1rem; }
.pj.active { border-color: var(--primary); box-shadow: 0 0 0 3px #eef2ff; }
.pj-top { display: flex; justify-content: space-between; gap: .5rem; }
.pj-foot { display: flex; justify-content: space-between; font-size: .82rem; margin-top: .3rem; font-variant-numeric: tabular-nums; }
.bar { height: 8px; background: #eef0f5; border-radius: 99px; overflow: hidden; margin-top: .6rem; }
.bar.sm { margin-top: 0; min-width: 140px; }
.bar span { display: block; height: 100%; background: linear-gradient(90deg, #818cf8, #6366f1); border-radius: 99px; }
.bar span.over { background: #ef4444; }
.badge { font-size: .72rem; padding: .12rem .5rem; border-radius: 999px; white-space: nowrap; height: fit-content; }
.badge.active { background: #fff7ed; color: #c2410c; }
.badge.completed { background: #ecfdf5; color: #047857; }
.tiles { display: grid; grid-template-columns: repeat(5, 1fr); gap: .7rem; margin-top: .9rem; }
.tiles > div { background: #f7f8fb; border-radius: 10px; padding: .6rem .8rem; display: flex; flex-direction: column; gap: .15rem; }
.tiles span { font-size: .78rem; color: var(--muted, #6b7280); }
.tiles strong { font-variant-numeric: tabular-nums; }
.tiles em { font-style: normal; font-size: .78rem; color: var(--muted, #6b7280); }
.tiles .hi { background: #eef2ff; }
.tiles .hi strong { color: var(--primary); }
.cols { display: grid; grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); gap: 1.1rem; margin-top: 1.1rem; }
.cols > .card { margin-top: 0; overflow-x: auto; }
.nw { white-space: nowrap; }
.loss { color: var(--danger) !important; }
</style>
