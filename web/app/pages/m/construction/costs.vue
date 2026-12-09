<script setup lang="ts">
interface Project { code: string; name: string; status: string }
interface Cost { id: number; doc_no: string; project_code: string; project_name: string; cost_date: string; category: string; counterparty_name: string | null; payment: string; invoice_no: string | null; net: number; tax: number; deductible: boolean; retention: number; memo: string }
const CATS: Record<string, string> = { material: '材料', subcontract: '外包', labor: '人工', equipment: '機具設備', other: '其他' }

const projects = ref<Project[]>([])
const costs = ref<Cost[]>([])
const cps = ref<Counterparty[]>([])
const error = ref('')
const message = ref('')
const filter = ref('')
const f = reactive({ project: '', date: today(), category: 'material', counterparty_code: '', payment: 'credit', invoice_no: '', net: '', retention: '', memo: '' })
const tax = computed(() => (f.invoice_no ? Math.round(toMinor(f.net || 0) * 0.05 / MINOR_UNIT_SCALE) * MINOR_UNIT_SCALE : 0))
const shown = computed(() => costs.value.filter(c => !filter.value || c.project_code === filter.value))
const total = computed(() => shown.value.reduce((s, c) => s + c.net, 0))

async function load() {
  ;[projects.value, costs.value, cps.value] = await Promise.all([
    moduleApi<Project[]>('construction', 'projects'), moduleApi<Cost[]>('construction', 'costs'), api<Counterparty[]>('/counterparties'),
  ])
  if (!f.project) f.project = projects.value.find(p => p.status === 'active')?.code ?? ''
}
async function submit() {
  error.value = ''; message.value = ''
  try {
    const r = await moduleApi<{ doc_no: string }>('construction', 'costs.create', {
      project: f.project, date: f.date, category: f.category, counterparty_code: f.counterparty_code || null, payment: f.payment,
      invoice_no: f.invoice_no || null, net: toMinor(f.net || 0), retention: toMinor(f.retention || 0), memo: f.memo,
    })
    message.value = `已記錄 ${r.doc_no}`
    Object.assign(f, { invoice_no: '', net: '', retention: '', memo: '' })
    await load()
  } catch (e) { error.value = (e as Error).message }
}
function suggestRetention() { f.retention = String(Math.round(Number(f.net || 0) * 0.05)) }
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="工程成本" subtitle="材料、外包、人工、機具與其他費用，記到各工程；可對下包保留款" icon="package" />
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>

    <div class="card">
      <strong>記錄成本</strong>
      <div class="form">
        <label>工程<select v-model="f.project"><option v-for="p in projects.filter(p => p.status === 'active')" :key="p.code" :value="p.code">{{ p.code }} {{ p.name }}</option></select></label>
        <label>日期<input v-model="f.date" type="date"></label>
        <label>類別<select v-model="f.category"><option v-for="(l, k) in CATS" :key="k" :value="k">{{ l }}</option></select></label>
        <label>廠商／下包<select v-model="f.counterparty_code"><option value="">不指定</option><option v-for="c in cps.filter(c => c.kind !== 'customer')" :key="c.code" :value="c.code">{{ c.code }} {{ c.name }}</option></select></label>
        <label>付款<select v-model="f.payment"><option value="credit">賒帳（請款後付）</option><option value="cash">現金</option></select></label>
        <label>發票號碼<input v-model="f.invoice_no" placeholder="沒有可空白"></label>
        <label>未稅金額<input v-model="f.net" type="number"></label>
        <label>保留款<span class="inline"><input v-model="f.retention" type="number" :disabled="f.payment !== 'credit'"><button class="btn ghost sm" :disabled="f.payment !== 'credit' || !f.net" @click="suggestRetention">5%</button></span></label>
        <label style="grid-column: span 2">備註<input v-model="f.memo" placeholder="例如 一樓結構鋼筋"></label>
      </div>
      <div class="row" style="margin-top: .8rem">
        <span class="muted">稅額 {{ formatMoney(tax) }}・合計 {{ formatMoney(toMinor(f.net || 0) + tax) }}<template v-if="f.retention && f.payment === 'credit'">・本次應付 {{ formatMoney(toMinor(f.net || 0) + tax - toMinor(f.retention)) }}，保留 {{ formatMoney(toMinor(f.retention)) }}</template></span>
        <span style="flex: 1" />
        <button class="btn" :disabled="!f.project || !(Number(f.net) > 0) || (f.payment === 'credit' && !f.counterparty_code)" @click="submit">記錄並過帳</button>
      </div>
      <p class="muted" style="font-size: .8rem">有發票時進項稅額可扣抵；沒有發票的金額全部算成本。工程成本分錄會標上「專案」分析維度，可以在核心報表依工程篩選。</p>
    </div>

    <div class="card">
      <div class="row" style="justify-content: space-between">
        <strong>成本明細</strong>
        <select v-model="filter"><option value="">全部工程</option><option v-for="p in projects" :key="p.code" :value="p.code">{{ p.code }} {{ p.name }}</option></select>
      </div>
      <table style="margin-top: .5rem">
        <thead><tr><th>日期</th><th>工程</th><th>類別</th><th>廠商</th><th>付款</th><th>發票</th><th class="num">成本</th><th class="num">稅額</th><th class="num">保留款</th><th>備註</th></tr></thead>
        <tbody>
          <tr v-for="c in shown" :key="c.id">
            <td class="nw" :title="c.doc_no">{{ c.cost_date }}</td><td class="nw">{{ c.project_code }}</td><td class="nw"><span class="chip" :class="c.category">{{ CATS[c.category] }}</span></td>
            <td>{{ c.counterparty_name ?? '' }}</td><td class="nw">{{ c.payment === 'cash' ? '現金' : '賒帳' }}</td><td class="nw">{{ c.invoice_no ?? '無' }}</td>
            <td class="num">{{ formatMoney(c.net) }}</td><td class="num">{{ formatMoney(c.tax) }}</td><td class="num">{{ c.retention ? formatMoney(c.retention) : '' }}</td><td>{{ c.memo }}</td>
          </tr>
          <tr class="grand"><td /><td /><td /><td /><td /><td>合計</td><td class="num">{{ formatMoney(total) }}</td><td /><td /><td /></tr>
        </tbody>
      </table>
    </div>
  </div>
</template>

<style scoped>
.form { display: grid; grid-template-columns: repeat(4, 1fr); gap: .7rem 1rem; margin-top: .6rem; }
.form input, .form select { width: 100%; min-width: 0; box-sizing: border-box; }
.nw { white-space: nowrap; }
.form label { display: flex; flex-direction: column; gap: .25rem; font-size: .82rem; color: var(--muted, #6b7280); }
.inline { display: flex; gap: .4rem; }
.inline input { flex: 1; min-width: 0; }
.chip { font-size: .75rem; padding: .1rem .5rem; border-radius: 99px; background: #f3f4f6; }
.chip.material { background: #eef2ff; color: #4338ca; }
.chip.subcontract { background: #fff7ed; color: #c2410c; }
.chip.labor { background: #ecfdf5; color: #047857; }
.chip.equipment { background: #f5f3ff; color: #6d28d9; }
</style>
