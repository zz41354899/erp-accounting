<script setup lang="ts">
interface Service { code: string; name: string; unit: string; rate: number }
interface Project { code: string; name: string; customer_name: string }
interface TimeEntry { id: number; work_date: string; project: string; service: string; staff: string; quantity: number; rate: number; amount: number; description: string; bill_no: string | null }
interface Invoice { id: number; bill_no: string; project: string; bill_date: string; invoice_format: string; invoice_no: string | null; net: number; tax: number; total: number; arap_doc_no: string }

const services = ref<Service[]>([])
const projects = ref<Project[]>([])
const entries = ref<TimeEntry[]>([])
const invoices = ref<Invoice[]>([])
const project = ref('')
const error = ref('')
const message = ref('')
const tf = reactive({ date: today(), project: '', service: '', staff: '', hours: '', rate: '', description: '' })
const bf = reactive({ project: '', date: today(), invoice_format: '31', invoice_no: '', credit_days: 30 })
const unbilled = computed(() => entries.value.filter(e => !e.bill_no && (!bf.project || e.project === bf.project) && e.work_date <= bf.date))
const unbilledNet = computed(() => unbilled.value.reduce((s, e) => s + e.amount, 0))
const unbilledTax = computed(() => Math.round(unbilledNet.value * 0.05 / MINOR_UNIT_SCALE) * MINOR_UNIT_SCALE)

async function load() {
  ;[services.value, projects.value, entries.value, invoices.value] = await Promise.all([
    moduleApi<Service[]>('services', 'services'), moduleApi<Project[]>('services', 'projects'),
    moduleApi<TimeEntry[]>('services', 'time', undefined, project.value ? { project: project.value } : undefined),
    moduleApi<Invoice[]>('services', 'invoices'),
  ])
}
async function run(fn: () => Promise<string>) {
  error.value = ''; message.value = ''
  try { message.value = await fn(); await load() } catch (e) { error.value = (e as Error).message }
}
const addTime = () => run(async () => {
  await moduleApi('services', 'time.create', {
    date: tf.date, project: tf.project, service: tf.service, staff: tf.staff, description: tf.description,
    quantity: Math.round(Number(tf.hours) * 100), rate: tf.rate === '' ? null : toMinor(tf.rate),
  })
  tf.hours = ''; tf.description = ''; return '已登錄工時'
})
const remove = (e: TimeEntry) => run(async () => { await moduleApi('services', 'time.delete', { id: String(e.id) }); return '已刪除工時' })
const bill = () => run(async () => {
  const r = await moduleApi<{ bill_no: string }>('services', 'invoices.create', { ...bf, invoice_no: bf.invoice_no || null })
  bf.invoice_no = ''; return `已開立請款單 ${r.bill_no}，應收帳款與傳票已過帳`
})
watch(project, () => load().catch(e => (error.value = e.message)))
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="工時與請款" subtitle="登錄工時，依工時開立請款單" icon="clock" />
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>

    <div class="card">
      <strong>登錄工時</strong>
      <div class="row" style="margin-top: .5rem">
        <input v-model="tf.date" type="date">
        <select v-model="tf.project"><option value="">選擇專案</option><option v-for="p in projects" :key="p.code" :value="p.code">{{ p.code }} {{ p.name }}</option></select>
        <select v-model="tf.service"><option value="">服務項目</option><option v-for="s in services" :key="s.code" :value="s.code">{{ s.name }}（{{ formatMoney(s.rate) }}/{{ s.unit }}）</option></select>
        <input v-model="tf.staff" placeholder="人員" style="width: 100px">
        <input v-model="tf.hours" type="number" step="0.25" placeholder="數量" style="width: 80px">
        <input v-model="tf.rate" type="number" placeholder="單價（預設）" style="width: 120px">
        <input v-model="tf.description" placeholder="工作內容">
        <button class="btn" :disabled="!tf.project || !tf.service || !tf.hours" @click="addTime">登錄</button>
      </div>
    </div>

    <div class="card" style="margin-top: 1rem; border-color: var(--primary)">
      <strong>依工時請款開票</strong>
      <div class="row" style="margin-top: .5rem">
        <select v-model="bf.project"><option value="">選擇專案</option><option v-for="p in projects" :key="p.code" :value="p.code">{{ p.code }} {{ p.name }} · {{ p.customer_name }}</option></select>
        <label class="muted">請款日 <input v-model="bf.date" type="date"></label>
        <select v-model="bf.invoice_format"><option value="31">31 三聯式</option><option value="35">35 電子發票</option><option value="32">32 二聯式</option></select>
        <input v-model="bf.invoice_no" placeholder="發票號碼（選填）" style="width: 170px">
        <label class="muted">收款天數 <input v-model.number="bf.credit_days" type="number" style="width: 70px"></label>
      </div>
      <p class="muted" style="margin: .5rem 0">
        {{ bf.project ? `請款日以前未請款工時 ${unbilled.length} 筆：未稅 ${formatMoney(unbilledNet)}，稅額 ${formatMoney(unbilledTax)}，合計 ${formatMoney(unbilledNet + unbilledTax)}` : '選擇專案後會把請款日以前所有未請款工時開成一張請款單。' }}
      </p>
      <button class="btn" :disabled="!bf.project || !unbilledNet" @click="bill">開立請款單並過帳</button>
    </div>

    <div class="card" style="margin-top: 1rem">
      <div class="row" style="justify-content: space-between">
        <strong>工時紀錄</strong>
        <select v-model="project"><option value="">全部專案</option><option v-for="p in projects" :key="p.code" :value="p.code">{{ p.code }} {{ p.name }}</option></select>
      </div>
      <table style="margin-top: .5rem">
        <thead><tr><th>日期</th><th>專案</th><th>服務</th><th>人員</th><th>內容</th><th class="num">數量</th><th class="num">單價</th><th class="num">金額</th><th>請款</th><th /></tr></thead>
        <tbody>
          <tr v-for="e in entries" :key="e.id">
            <td>{{ e.work_date }}</td><td>{{ e.project }}</td><td>{{ e.service }}</td><td>{{ e.staff }}</td><td>{{ e.description }}</td>
            <td class="num">{{ e.quantity / 100 }}</td><td class="num">{{ formatMoney(e.rate) }}</td><td class="num">{{ formatMoney(e.amount) }}</td>
            <td>{{ e.bill_no ?? '未請款' }}</td>
            <td><button v-if="!e.bill_no" class="btn ghost sm" @click="remove(e)">刪除</button></td>
          </tr>
          <tr v-if="!entries.length"><td colspan="10" class="muted">尚無工時</td></tr>
        </tbody>
      </table>
    </div>

    <div class="card" style="margin-top: 1rem">
      <strong>請款單</strong>
      <table style="margin-top: .5rem">
        <thead><tr><th>請款單號</th><th>日期</th><th>專案</th><th>發票</th><th>應收單號</th><th class="num">未稅</th><th class="num">稅額</th><th class="num">合計</th></tr></thead>
        <tbody>
          <tr v-for="i in invoices" :key="i.id">
            <td>{{ i.bill_no }}</td><td>{{ i.bill_date }}</td><td>{{ i.project }}</td><td>{{ i.invoice_format }} {{ i.invoice_no ?? '' }}</td><td>{{ i.arap_doc_no }}</td>
            <td class="num">{{ formatMoney(i.net) }}</td><td class="num">{{ formatMoney(i.tax) }}</td><td class="num">{{ formatMoney(i.total) }}</td>
          </tr>
          <tr v-if="!invoices.length"><td colspan="8" class="muted">尚無請款單</td></tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
