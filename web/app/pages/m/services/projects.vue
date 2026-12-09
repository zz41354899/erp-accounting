<script setup lang="ts">
interface Service { id: number; code: string; name: string; unit: string; rate: number }
interface Project { id: number; code: string; name: string; customer_code: string; customer_name: string; budget: number }
interface Profit { code: string; name: string; customer_name: string; budget: number; billed: number; unbilled: number; costs: number; margin: number; hours: number }
interface Cost { id: number; cost_date: string; project: string; kind: string; description: string; counterparty_name: string | null; payment: string; net: number; tax: number; arap_doc_no: string | null }

const services = ref<Service[]>([])
const projects = ref<Project[]>([])
const profit = ref<Profit[]>([])
const costs = ref<Cost[]>([])
const cps = ref<Counterparty[]>([])
const error = ref('')
const message = ref('')
const asOf = ref('')
const kindLabel: Record<string, string> = { subcontract: '外包', material: '材料', other: '其他' }
const sf = reactive({ code: '', name: '', unit: '小時', rate: '' })
const pf = reactive({ code: '', name: '', customer_code: '', budget: '' })
const cf = reactive({ project: '', date: today(), kind: 'subcontract', description: '', payment: 'cash', counterparty_code: '', net: '', invoice_no: '' })
const customers = computed(() => cps.value.filter(c => c.kind !== 'vendor'))
const vendors = computed(() => cps.value.filter(c => c.kind !== 'customer'))
const totals = computed(() => profit.value.reduce((t, p) => ({ billed: t.billed + p.billed, unbilled: t.unbilled + p.unbilled, costs: t.costs + p.costs, margin: t.margin + p.margin }), { billed: 0, unbilled: 0, costs: 0, margin: 0 }))

async function load() {
  ;[services.value, projects.value, profit.value, costs.value, cps.value] = await Promise.all([
    moduleApi<Service[]>('services', 'services'), moduleApi<Project[]>('services', 'projects'),
    moduleApi<Profit[]>('services', 'projects.report', undefined, asOf.value ? { to: asOf.value } : undefined),
    moduleApi<Cost[]>('services', 'costs'), api<Counterparty[]>('/counterparties'),
  ])
}
async function run(fn: () => Promise<string>) {
  error.value = ''; message.value = ''
  try { message.value = await fn(); await load() } catch (e) { error.value = (e as Error).message }
}
const addService = () => run(async () => {
  await moduleApi('services', 'services.create', { ...sf, rate: toMinor(sf.rate || 0) })
  const m = `已新增服務 ${sf.name}`; Object.assign(sf, { code: '', name: '', rate: '' }); return m
})
const addProject = () => run(async () => {
  await moduleApi('services', 'projects.create', { ...pf, budget: toMinor(pf.budget || 0) })
  const m = `已建立專案 ${pf.name}，並新增同代碼的「專案」分析維度`; Object.assign(pf, { code: '', name: '', budget: '' }); return m
})
const addCost = () => run(async () => {
  await moduleApi('services', 'costs.create', {
    ...cf, net: toMinor(cf.net || 0), counterparty_code: cf.counterparty_code || null, invoice_no: cf.invoice_no || null,
  })
  const m = '已記錄成本並過帳'; Object.assign(cf, { description: '', net: '', invoice_no: '' }); return m
})
const pct = (p: Profit) => (p.billed ? `${Math.round(p.margin / p.billed * 100)}%` : '')
watch(asOf, () => load().catch(e => (error.value = e.message)))
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="專案與損益" subtitle="每個專案的收入、成本與毛利" icon="briefcase" />
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>

    <div class="card">
      <div class="row" style="justify-content: space-between">
        <strong>專案損益</strong>
        <label class="muted">截至 <input v-model="asOf" type="date"></label>
      </div>
      <table style="margin-top: .5rem">
        <thead><tr><th>專案</th><th>客戶</th><th class="num">預算</th><th class="num">工時</th><th class="num">已請款收入</th><th class="num">未請款</th><th class="num">直接成本</th><th class="num">毛利</th><th class="num">毛利率</th></tr></thead>
        <tbody>
          <tr v-for="p in profit" :key="p.code">
            <td>{{ p.code }} {{ p.name }}</td><td>{{ p.customer_name }}</td><td class="num">{{ formatMoney(p.budget) }}</td>
            <td class="num">{{ (p.hours / 100).toLocaleString() }}</td><td class="num">{{ formatMoney(p.billed) }}</td><td class="num">{{ formatMoney(p.unbilled) }}</td>
            <td class="num">{{ formatMoney(p.costs) }}</td><td class="num"><strong>{{ formatMoney(p.margin) }}</strong></td><td class="num">{{ pct(p) }}</td>
          </tr>
          <tr v-if="profit.length"><td><strong>合計</strong></td><td /><td /><td /><td class="num"><strong>{{ formatMoney(totals.billed) }}</strong></td><td class="num">{{ formatMoney(totals.unbilled) }}</td><td class="num">{{ formatMoney(totals.costs) }}</td><td class="num"><strong>{{ formatMoney(totals.margin) }}</strong></td><td /></tr>
          <tr v-else><td colspan="9" class="muted">尚無專案</td></tr>
        </tbody>
      </table>
      <p class="muted" style="font-size: .85rem">已請款收入合計等於總帳「勞務收入」。現金支付的成本有標上專案維度，也可以在報表頁用「專案」維度篩選損益表。</p>
    </div>

    <div class="grid2" style="display: grid; grid-template-columns: 1fr 1fr; gap: 1rem; margin-top: 1rem">
      <div class="card">
        <strong>新增專案</strong>
        <div class="row" style="margin-top: .5rem">
          <input v-model="pf.code" placeholder="專案代碼" style="width: 110px">
          <input v-model="pf.name" placeholder="專案名稱">
          <select v-model="pf.customer_code"><option value="">選擇客戶</option><option v-for="c in customers" :key="c.code" :value="c.code">{{ c.code }} {{ c.name }}</option></select>
          <input v-model="pf.budget" type="number" placeholder="預算（選填）" style="width: 130px">
          <button class="btn" :disabled="!pf.code || !pf.name || !pf.customer_code" @click="addProject">建立</button>
        </div>
        <p v-if="!customers.length" class="muted" style="font-size: .85rem">請先到「應收應付」新增客戶。</p>
      </div>
      <div class="card">
        <strong>服務項目與費率</strong>
        <div class="row" style="margin-top: .5rem">
          <input v-model="sf.code" placeholder="代碼" style="width: 80px">
          <input v-model="sf.name" placeholder="名稱" style="width: 120px">
          <input v-model="sf.unit" placeholder="單位" style="width: 60px">
          <input v-model="sf.rate" type="number" placeholder="單價（未稅）" style="width: 120px">
          <button class="btn" :disabled="!sf.code || !sf.name" @click="addService">新增</button>
        </div>
        <table style="margin-top: .5rem">
          <tbody><tr v-for="s in services" :key="s.id"><td>{{ s.code }}</td><td>{{ s.name }}</td><td class="num">{{ formatMoney(s.rate) }} / {{ s.unit }}</td></tr></tbody>
        </table>
      </div>
    </div>

    <div class="card" style="margin-top: 1rem">
      <strong>專案直接成本</strong>
      <div class="row" style="margin-top: .5rem">
        <select v-model="cf.project"><option value="">選擇專案</option><option v-for="p in projects" :key="p.code" :value="p.code">{{ p.code }} {{ p.name }}</option></select>
        <input v-model="cf.date" type="date">
        <select v-model="cf.kind"><option v-for="(l, k) in kindLabel" :key="k" :value="k">{{ l }}</option></select>
        <input v-model="cf.description" placeholder="摘要">
        <select v-model="cf.payment"><option value="cash">現金</option><option value="credit">賒帳</option></select>
        <select v-model="cf.counterparty_code"><option value="">{{ cf.payment === 'credit' ? '選擇廠商' : '廠商（選填）' }}</option><option v-for="c in vendors" :key="c.code" :value="c.code">{{ c.code }} {{ c.name }}</option></select>
        <input v-model="cf.net" type="number" placeholder="未稅金額" style="width: 120px">
        <input v-model="cf.invoice_no" placeholder="進項發票號碼" style="width: 150px">
        <button class="btn" :disabled="!cf.project || !cf.description || !cf.net || (cf.payment === 'credit' && !cf.counterparty_code)" @click="addCost">記錄並過帳</button>
      </div>
      <table style="margin-top: .75rem">
        <thead><tr><th>日期</th><th>專案</th><th>類別</th><th>摘要</th><th>廠商</th><th>付款</th><th class="num">未稅</th><th class="num">稅額</th></tr></thead>
        <tbody>
          <tr v-for="c in costs" :key="c.id">
            <td>{{ c.cost_date }}</td><td>{{ c.project }}</td><td>{{ kindLabel[c.kind] }}</td><td>{{ c.description }}</td><td>{{ c.counterparty_name ?? '' }}</td>
            <td>{{ c.payment === 'cash' ? '現金' : `賒帳 ${c.arap_doc_no}` }}</td><td class="num">{{ formatMoney(c.net) }}</td><td class="num">{{ formatMoney(c.tax) }}</td>
          </tr>
          <tr v-if="!costs.length"><td colspan="8" class="muted">尚無成本</td></tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
