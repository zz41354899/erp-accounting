<script setup lang="ts">
interface Order { wo_no: string; product_name: string; unit: string; closed_date: string | null; good_qty: number | null; scrap_qty: number | null; planned_qty: number; hours: number; material: number; labor: number; overhead: number; total: number; unit_cost: number | null; std_unit_cost?: number | null; variance_bp?: number | null; open_date: string }
interface Absorption { actual_labor: number; actual_overhead: number; applied_labor: number; applied_overhead: number; under_applied: number; hours: number }
interface Inv { label: string; account: string; detail: number; ledger: number }
interface Analysis { completed: Order[]; completed_total: number; open_orders: Order[]; wip_total: number; absorption: Absorption; inventory: Inv[]; sales_net: number; sales_cost: number; margin_bp: number | null }
interface Vat { sales_net: number; output_tax: number; invoice_count: number; purchases_deductible: number; input_tax: number; payable: number }

const now = new Date()
const first = new Date(now.getFullYear(), now.getMonth(), 1).toLocaleDateString('sv-SE')
const q = reactive({ from: first, to: today() })
const a = ref<Analysis | null>(null)
const vat = ref<Vat | null>(null)
const error = ref('')
const periods = computed(() => {
  const out: string[] = []
  const y = now.getFullYear()
  for (const yy of [y, y - 1]) for (let m = 11; m >= 1; m -= 2) { const p = `${yy}-${String(m).padStart(2, '0')}`; if (p <= today().slice(0, 7)) out.push(p) }
  return out
})
const period = ref(periods.value[0] ?? '')
const pct = (bp: number | null | undefined) => (bp === null || bp === undefined ? '—' : `${bp > 0 ? '+' : ''}${(bp / 100).toFixed(1)}%`)
const fmtQty = (n: number) => n.toLocaleString('zh-TW', { maximumFractionDigits: 3 })

async function load() {
  error.value = ''
  try {
    ;[a.value, vat.value] = await Promise.all([
      moduleApi<Analysis>('manufacturing', 'analysis', undefined, { from: q.from, to: q.to }),
      period.value ? moduleApi<Vat>('manufacturing', 'vat.summary', undefined, { period: period.value }) : Promise.resolve(null),
    ])
  } catch (e) { error.value = (e as Error).message }
}
watch(() => [q.from, q.to, period.value], load)
onMounted(load)
</script>

<template>
  <div>
    <PageHeader title="成本分析" subtitle="工單實際成本與標準成本、製造費用分攤、存貨與總帳核對、毛利與營業稅" icon="reports">
      <input v-model="q.from" type="date"><input v-model="q.to" type="date">
    </PageHeader>
    <p v-if="error" class="error">{{ error }}</p>
    <template v-if="a">
      <div class="grid grid-4">
        <div class="card stat"><div class="stat-icon" style="background: #eef2ff; color: #4f46e5"><AppIcon name="layers" :size="20" /></div>
          <div><div class="label">本期完工成本（{{ a.completed.length }} 張）</div><div class="value">{{ formatMoney(a.completed_total) }}</div></div></div>
        <div class="card stat"><div class="stat-icon" style="background: #fff7ed; color: #ea580c"><AppIcon name="clock" :size="20" /></div>
          <div><div class="label">在製品（{{ a.open_orders.length }} 張生產中）</div><div class="value">{{ formatMoney(a.wip_total) }}</div></div></div>
        <div class="card stat"><div class="stat-icon" style="background: #ecfdf5; color: #059669"><AppIcon name="percent" :size="20" /></div>
          <div><div class="label">銷貨毛利率</div><div class="value">{{ a.margin_bp === null ? '—' : `${(a.margin_bp / 100).toFixed(1)}%` }}</div></div></div>
        <div class="card stat"><div class="stat-icon" style="background: #f5f3ff; color: #7c3aed"><AppIcon name="sparkle" :size="20" /></div>
          <div><div class="label">{{ a.absorption.under_applied > 0 ? '製造費用少分攤' : '製造費用多分攤' }}</div><div class="value">{{ formatMoney(Math.abs(a.absorption.under_applied)) }}</div></div></div>
      </div>

      <div class="card">
        <strong>完工工單：實際與標準</strong>
        <table style="margin-top: .5rem">
          <thead><tr><th>工單</th><th>完工日</th><th>產品</th><th class="num">良品／報廢</th><th class="num">原料</th><th class="num">人工</th><th class="num">製造費用</th><th class="num">總成本</th><th class="num">單位成本</th><th class="num">標準</th><th class="num">差異</th></tr></thead>
          <tbody>
            <tr v-for="o in a.completed" :key="o.wo_no">
              <td><NuxtLink to="/m/manufacturing/orders">{{ o.wo_no }}</NuxtLink></td><td>{{ o.closed_date }}</td><td>{{ o.product_name }}</td>
              <td class="num">{{ fmtQty(o.good_qty ?? 0) }}／{{ fmtQty(o.scrap_qty ?? 0) }}</td>
              <td class="num">{{ formatMoney(o.material) }}</td><td class="num">{{ formatMoney(o.labor) }}</td><td class="num">{{ formatMoney(o.overhead) }}</td>
              <td class="num"><strong>{{ formatMoney(o.total) }}</strong></td><td class="num">{{ formatMoney(o.unit_cost ?? 0) }}</td>
              <td class="num muted">{{ o.std_unit_cost ? formatMoney(o.std_unit_cost) : '—' }}</td>
              <td class="num" :class="(o.variance_bp ?? 0) > 300 ? 'loss' : (o.variance_bp ?? 0) < 0 ? 'gain' : ''">{{ pct(o.variance_bp) }}</td>
            </tr>
            <tr v-if="!a.completed.length"><td colspan="11" class="muted">這段期間沒有完工的工單</td></tr>
          </tbody>
        </table>
        <p class="muted" style="font-size: .8rem">標準成本＝物料清單 × 目前原料平均成本 ＋ 標準工時 × 分攤率。差異超過 3% 標成紅色，通常是用料超標、報廢或工時偏高。</p>
      </div>

      <div class="cols">
        <div class="card">
          <strong>人工與製造費用分攤（{{ fmtQty(a.absorption.hours) }} 工時）</strong>
          <table style="margin-top: .5rem">
            <thead><tr><th /><th class="num">實際</th><th class="num">已分攤進工單</th><th class="num">差額</th></tr></thead>
            <tbody>
              <tr><td>直接人工</td><td class="num">{{ formatMoney(a.absorption.actual_labor) }}</td><td class="num">{{ formatMoney(a.absorption.applied_labor) }}</td><td class="num">{{ formatMoney(a.absorption.actual_labor - a.absorption.applied_labor) }}</td></tr>
              <tr><td>製造費用</td><td class="num">{{ formatMoney(a.absorption.actual_overhead) }}</td><td class="num">{{ formatMoney(a.absorption.applied_overhead) }}</td><td class="num">{{ formatMoney(a.absorption.actual_overhead - a.absorption.applied_overhead) }}</td></tr>
              <tr class="grand"><td>合計</td><td class="num">{{ formatMoney(a.absorption.actual_labor + a.absorption.actual_overhead) }}</td><td class="num">{{ formatMoney(a.absorption.applied_labor + a.absorption.applied_overhead) }}</td><td class="num">{{ formatMoney(a.absorption.under_applied) }}</td></tr>
            </tbody>
          </table>
          <p class="muted" style="font-size: .8rem">差額為正是少分攤（實際花費多於計入工單），為負是多分攤，都留在損益表的「製造成本」。長期偏差很大時，請到「料件與 BOM」→「分攤率」調整費率。</p>
        </div>
        <div class="card">
          <strong>存貨與總帳核對</strong>
          <table style="margin-top: .5rem">
            <thead><tr><th>存貨</th><th>科目</th><th class="num">明細</th><th class="num">總帳</th><th /></tr></thead>
            <tbody>
              <tr v-for="r in a.inventory" :key="r.label">
                <td>{{ r.label }}</td><td class="muted">{{ r.account }}</td><td class="num">{{ formatMoney(r.detail) }}</td><td class="num">{{ formatMoney(r.ledger) }}</td>
                <td><span v-if="r.detail === r.ledger" class="gain">✓ 相符</span><span v-else class="loss">差 {{ formatMoney(r.ledger - r.detail) }}</span></td>
              </tr>
            </tbody>
          </table>
          <p class="muted" style="font-size: .8rem">總帳有差異時，通常是有人用一般傳票直接記到存貨科目，請改用領料、完工或盤點處理。</p>
          <div v-if="vat" style="margin-top: 1rem">
            <div class="row" style="justify-content: space-between"><strong>營業稅</strong>
              <select v-model="period"><option v-for="p in periods" :key="p" :value="p">{{ p }} 起兩個月</option></select></div>
            <div class="prow"><span>銷售額（未稅）・{{ vat.invoice_count }} 張發票</span><strong>{{ formatMoney(vat.sales_net) }}</strong></div>
            <div class="prow"><span>銷項稅額</span><strong>{{ formatMoney(vat.output_tax) }}</strong></div>
            <div class="prow"><span>進項稅額（可扣抵進貨 {{ formatMoney(vat.purchases_deductible) }}）</span><strong>{{ formatMoney(vat.input_tax) }}</strong></div>
            <div class="prow total"><span>{{ vat.payable >= 0 ? '本期應納' : '本期留抵' }}</span><strong>{{ formatMoney(Math.abs(vat.payable)) }}</strong></div>
          </div>
        </div>
      </div>

      <div v-if="a.open_orders.length" class="card">
        <strong>生產中工單（在製品明細）</strong>
        <table style="margin-top: .5rem">
          <thead><tr><th>工單</th><th>開立日</th><th>產品</th><th class="num">預計數量</th><th class="num">工時</th><th class="num">原料</th><th class="num">人工</th><th class="num">製造費用</th><th class="num">累計</th></tr></thead>
          <tbody>
            <tr v-for="o in a.open_orders" :key="o.wo_no">
              <td>{{ o.wo_no }}</td><td>{{ o.open_date }}</td><td>{{ o.product_name }}</td><td class="num">{{ fmtQty(o.planned_qty) }} {{ o.unit }}</td><td class="num">{{ fmtQty(o.hours) }}</td>
              <td class="num">{{ formatMoney(o.material) }}</td><td class="num">{{ formatMoney(o.labor) }}</td><td class="num">{{ formatMoney(o.overhead) }}</td><td class="num"><strong>{{ formatMoney(o.total) }}</strong></td>
            </tr>
          </tbody>
        </table>
      </div>
    </template>
  </div>
</template>

<style scoped>
.page-actions input { width: 150px; }
.cols { display: grid; grid-template-columns: 1fr 1fr; gap: 1.1rem; margin-top: 1.1rem; }
.cols > .card { margin-top: 0; }
.prow { display: flex; justify-content: space-between; gap: .75rem; padding: .45rem 0; border-bottom: 1px solid #f0f1f5; font-size: .9rem; }
.prow strong { font-variant-numeric: tabular-nums; }
.prow.total { border-bottom: 0; color: var(--primary); }
.loss { color: var(--danger); }
.gain { color: #047857; }
</style>
