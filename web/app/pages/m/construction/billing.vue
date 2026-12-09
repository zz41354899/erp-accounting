<script setup lang="ts">
interface Project { code: string; name: string; status: string; contract_amount: number; billed: number; retention_bp: number; customer_name: string }
interface Billing { id: number; bill_no: string; project_code: string; project_name: string; seq: number; bill_date: string; amount: number; tax: number; retention: number; invoice_no: string | null; arap_doc_no: string; memo: string }
interface Retention { kind: string; project_code: string; project_name: string; counterparty_code: string; counterparty_name: string; held: number; released: number; outstanding: number }

const projects = ref<Project[]>([])
const billings = ref<Billing[]>([])
const retentions = ref<Retention[]>([])
const error = ref('')
const message = ref('')
const f = reactive({ project: '', date: today(), amount: '', invoice_no: '', memo: '' })
const relDate = ref(today())
const p = computed(() => projects.value.find(x => x.code === f.project))
const amt = computed(() => toMinor(f.amount || 0))
const ret = computed(() => Math.round(amt.value * (p.value?.retention_bp ?? 0) / 10000))
const tax = computed(() => Math.round(amt.value * 0.05 / MINOR_UNIT_SCALE) * MINOR_UNIT_SCALE)

async function load() {
  ;[projects.value, billings.value, retentions.value] = await Promise.all([
    moduleApi<Project[]>('construction', 'projects'), moduleApi<Billing[]>('construction', 'billings'), moduleApi<Retention[]>('construction', 'retentions'),
  ])
  if (!f.project) f.project = projects.value.find(x => x.status === 'active')?.code ?? ''
}
async function run(fn: () => Promise<string>) {
  error.value = ''; message.value = ''
  try { message.value = await fn(); await load() } catch (e) { error.value = (e as Error).message }
}
const bill = () => run(async () => {
  const r = await moduleApi<{ bill_no: string }>('construction', 'billings.create', { project: f.project, date: f.date, amount: amt.value, invoice_no: f.invoice_no || null, memo: f.memo })
  Object.assign(f, { amount: '', invoice_no: '', memo: '' })
  return `已開立估驗 ${r.bill_no}，應收帳款已建立`
})
const release = (r: Retention) => run(async () => {
  const x = await moduleApi<{ doc_no: string }>('construction', 'retentions.release', { kind: r.kind, project: r.project_code, date: relDate.value, amount: r.outstanding, counterparty_code: r.counterparty_code })
  return `已轉為${r.kind === 'receivable' ? '應收' : '應付'}單據 ${x.doc_no}，到「應收應付」收付款`
})
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="估驗與保留款" subtitle="依進度向業主估驗請款（扣保留款），以及業主與下包保留款的收回與支付" icon="receipt" />
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>

    <div class="card">
      <strong>估驗計價</strong>
      <div class="row" style="margin-top: .5rem">
        <select v-model="f.project" style="min-width: 240px"><option v-for="x in projects.filter(x => x.status === 'active')" :key="x.code" :value="x.code">{{ x.code }} {{ x.name }}</option></select>
        <input v-model="f.date" type="date">
        <input v-model="f.amount" type="number" placeholder="本期估驗金額（未稅）" style="width: 190px">
        <input v-model="f.invoice_no" placeholder="發票號碼" style="width: 150px">
        <input v-model="f.memo" placeholder="備註" style="flex: 1">
      </div>
      <div v-if="p" class="calc">
        <div><span>合約總價</span><strong>{{ formatMoney(p.contract_amount) }}</strong></div>
        <div><span>已估驗</span><strong>{{ formatMoney(p.billed) }}</strong></div>
        <div><span>尚可估驗</span><strong>{{ formatMoney(p.contract_amount - p.billed) }}</strong></div>
        <div><span>保留款 {{ p.retention_bp / 100 }}%</span><strong>−{{ formatMoney(ret) }}</strong></div>
        <div><span>營業稅 5%</span><strong>{{ formatMoney(tax) }}</strong></div>
        <div class="hi"><span>本期應收</span><strong>{{ formatMoney(amt - ret + tax) }}</strong></div>
      </div>
      <p class="muted" style="font-size: .8rem">發票開立估驗全額；保留款記「應收工程保留款」，保固期滿後在下方轉為應收帳款。估驗金額記入合約負債，月底依完工比例認列收入時互抵。</p>
      <div class="row"><button class="btn" :disabled="!f.project || !(amt > 0)" @click="bill">開立估驗</button></div>
      <table v-if="billings.length" style="margin-top: 1.1rem">
        <thead><tr><th>單號</th><th>工程</th><th>期別</th><th>日期</th><th>發票</th><th class="num">估驗金額</th><th class="num">保留款</th><th class="num">稅額</th><th class="num">應收</th></tr></thead>
        <tbody>
          <tr v-for="b in billings" :key="b.id">
            <td>{{ b.bill_no }}</td><td>{{ b.project_name }}</td><td>第 {{ b.seq }} 期</td><td>{{ b.bill_date }}</td><td>{{ b.invoice_no ?? '' }}</td>
            <td class="num">{{ formatMoney(b.amount) }}</td><td class="num">{{ formatMoney(b.retention) }}</td><td class="num">{{ formatMoney(b.tax) }}</td><td class="num">{{ formatMoney(b.amount - b.retention + b.tax) }}</td>
          </tr>
        </tbody>
      </table>
    </div>

    <div class="card">
      <div class="row" style="justify-content: space-between">
        <strong>保留款</strong>
        <label class="muted">轉列日 <input v-model="relDate" type="date"></label>
      </div>
      <table style="margin-top: .5rem">
        <thead><tr><th>種類</th><th>工程</th><th>對象</th><th class="num">累計保留</th><th class="num">已轉列</th><th class="num">餘額</th><th /></tr></thead>
        <tbody>
          <tr v-for="r in retentions" :key="r.kind + r.project_code + r.counterparty_code">
            <td><span class="chip" :class="r.kind">{{ r.kind === 'receivable' ? '業主保留（應收）' : '下包保留（應付）' }}</span></td>
            <td>{{ r.project_name }}</td><td>{{ r.counterparty_name }}</td>
            <td class="num">{{ formatMoney(r.held) }}</td><td class="num">{{ formatMoney(r.released) }}</td><td class="num"><strong>{{ formatMoney(r.outstanding) }}</strong></td>
            <td><button v-if="r.outstanding > 0" class="btn ghost sm" @click="release(r)">{{ r.kind === 'receivable' ? '請回' : '支付' }}</button></td>
          </tr>
          <tr v-if="!retentions.length"><td colspan="7" class="muted">目前沒有保留款</td></tr>
        </tbody>
      </table>
    </div>
  </div>
</template>

<style scoped>
.calc { display: grid; grid-template-columns: repeat(6, 1fr); gap: .6rem; margin: .9rem 0 .5rem; }
.calc > div { background: #f7f8fb; border-radius: 10px; padding: .55rem .75rem; display: flex; flex-direction: column; gap: .15rem; }
.calc span { font-size: .78rem; color: var(--muted, #6b7280); }
.calc strong { font-variant-numeric: tabular-nums; }
.calc .hi { background: #eef2ff; }
.calc .hi strong { color: var(--primary); }
.chip { font-size: .75rem; padding: .1rem .5rem; border-radius: 99px; }
.chip.receivable { background: #eef2ff; color: #4338ca; }
.chip.payable { background: #fff7ed; color: #c2410c; }
</style>
