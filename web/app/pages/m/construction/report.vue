<script setup lang="ts">
interface Summary {
  code: string; name: string; customer_name: string; status: string; contract_amount: number; est_cost: number; est_margin_bp: number | null; cum_cost: number
  last_as_of: string | null; pct_bp: number; recognized: number; recognized_cost: number; billed: number; contract_position: number; retention_held: number
  provision: number; stale: boolean; over_estimate: boolean
}
interface Overview { projects: Summary[]; backlog: number; recognized: number; contract_asset: number; contract_liability: number; retention_held: number }
interface Rec { project: string; name: string; pct_bp: number; revenue: number; provision_change: number; over_estimate: boolean; posted: boolean }
interface Vat { sales_net: number; output_tax: number; invoice_count: number; purchases_deductible: number; input_tax: number; payable: number }

const o = ref<Overview | null>(null)
const vat = ref<Vat | null>(null)
const error = ref('')
const message = ref('')
const result = ref<Rec[]>([])
const now = new Date()
const asOf = ref(new Date(now.getFullYear(), now.getMonth() + 1, 0).toLocaleDateString('sv-SE'))
const periods = computed(() => {
  const out: string[] = []
  for (const yy of [now.getFullYear(), now.getFullYear() - 1]) for (let m = 11; m >= 1; m -= 2) { const p = `${yy}-${String(m).padStart(2, '0')}`; if (p <= today().slice(0, 7)) out.push(p) }
  return out
})
const period = ref(periods.value[0] ?? '')
const pct = (bp: number | null) => (bp === null ? '—' : `${(bp / 100).toFixed(1)}%`)
const needs = computed(() => o.value?.projects.filter(p => p.stale).length ?? 0)

async function load() {
  error.value = ''
  try {
    ;[o.value, vat.value] = await Promise.all([
      moduleApi<Overview>('construction', 'overview'),
      period.value ? moduleApi<Vat>('construction', 'vat.summary', undefined, { period: period.value }) : Promise.resolve(null),
    ])
  } catch (e) { error.value = (e as Error).message }
}
async function recognize() {
  error.value = ''; message.value = ''
  try {
    result.value = await moduleApi<Rec[]>('construction', 'recognize', { date: asOf.value })
    message.value = `已認列 ${result.value.filter(r => r.posted).length} 件工程的收入`
    await load()
  } catch (e) { error.value = (e as Error).message }
}
watch(period, load)
onMounted(load)
</script>

<template>
  <div>
    <PageHeader title="工程損益" subtitle="完工比例法：依累計成本占預估總成本的比例認列工程收入，預估虧損立即認列" icon="reports" />
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>
    <template v-if="o">
      <div class="grid grid-4">
        <div class="card stat"><div class="stat-icon" style="background: #eef2ff; color: #4f46e5"><AppIcon name="building" :size="20" /></div>
          <div><div class="label">未完工合約餘額</div><div class="value">{{ formatMoney(o.backlog) }}</div></div></div>
        <div class="card stat"><div class="stat-icon" style="background: #ecfdf5; color: #059669"><AppIcon name="sparkle" :size="20" /></div>
          <div><div class="label">累計認列工程收入</div><div class="value">{{ formatMoney(o.recognized) }}</div></div></div>
        <div class="card stat"><div class="stat-icon" style="background: #fff7ed; color: #ea580c"><AppIcon name="arrow" :size="20" /></div>
          <div><div class="label">合約資產淨額</div><div class="value">{{ formatMoney(o.contract_asset) }}</div><div class="muted" style="font-size: .75rem">合約負債 {{ formatMoney(o.contract_liability) }}</div></div></div>
        <div class="card stat"><div class="stat-icon" style="background: #f5f3ff; color: #7c3aed"><AppIcon name="shield" :size="20" /></div>
          <div><div class="label">業主保留款</div><div class="value">{{ formatMoney(o.retention_held) }}</div></div></div>
      </div>

      <div class="card">
        <div class="row" style="justify-content: space-between">
          <div><strong>月底認列收入</strong>
            <span v-if="needs" class="warn">{{ needs }} 件工程有新成本尚未認列</span></div>
          <div class="row"><input v-model="asOf" type="date"><button class="btn" @click="recognize">認列所有施工中工程</button></div>
        </div>
        <p class="muted" style="font-size: .82rem">建議每月關帳前執行一次。認列傳票：借 合約資產、貸 工程收入；並把同一工程的合約資產與合約負債（已估驗金額）互抵。</p>
        <table v-if="result.length" style="margin-top: .5rem">
          <thead><tr><th>工程</th><th class="num">完工比例</th><th class="num">本次認列收入</th><th class="num">虧損準備變動</th><th /></tr></thead>
          <tbody>
            <tr v-for="r in result" :key="r.project">
              <td>{{ r.name }}</td><td class="num">{{ pct(r.pct_bp) }}</td><td class="num">{{ formatMoney(r.revenue) }}</td><td class="num">{{ formatMoney(r.provision_change) }}</td>
              <td><span v-if="r.over_estimate" class="loss">實際成本已超過預估，請修正預算</span><span v-else-if="!r.posted" class="muted">沒有變動</span></td>
            </tr>
          </tbody>
        </table>
      </div>

      <div class="card">
        <strong>各工程</strong>
        <table style="margin-top: .5rem">
          <thead><tr><th>工程</th><th class="num">合約</th><th class="num">預估毛利</th><th>完工比例</th><th class="num">已認列收入</th><th class="num">已認列毛利</th><th class="num">已估驗</th><th class="num">合約資產（負債）</th></tr></thead>
          <tbody>
            <tr v-for="p in o.projects" :key="p.code">
              <td class="pname"><NuxtLink to="/m/construction/projects">{{ p.name }}</NuxtLink><div class="muted" style="font-size: .78rem">{{ p.customer_name }}・{{ p.status === 'active' ? `認列至 ${p.last_as_of ?? '尚未認列'}` : '已完工' }}
                <span v-if="p.stale" class="warn sm">待認列</span><span v-if="p.over_estimate" class="warn sm red">超出預估</span><span v-if="p.provision" class="warn sm red">虧損 {{ formatMoney(p.provision) }}</span></div></td>
              <td class="num">{{ formatMoney(p.contract_amount) }}</td>
              <td class="num" :class="(p.est_margin_bp ?? 0) < 0 ? 'loss' : ''">{{ pct(p.est_margin_bp) }}</td>
              <td><div class="bar"><span :style="{ width: `${p.pct_bp / 100}%` }" /><em>{{ pct(p.pct_bp) }}</em></div></td>
              <td class="num">{{ formatMoney(p.recognized) }}</td>
              <td class="num" :class="p.recognized - p.recognized_cost < 0 ? 'loss' : ''">{{ formatMoney(p.recognized - p.recognized_cost) }}</td>
              <td class="num">{{ formatMoney(p.billed) }}</td>
              <td class="num" :class="p.contract_position < 0 ? 'muted' : ''">{{ p.contract_position < 0 ? `(${formatMoney(-p.contract_position)})` : formatMoney(p.contract_position) }}</td>
            </tr>
            <tr v-if="!o.projects.length"><td colspan="8" class="muted">還沒有工程</td></tr>
          </tbody>
        </table>
        <p class="muted" style="font-size: .8rem">合約資產＝已認列收入多於已估驗的部分（括號為合約負債，即先估驗、尚未施作）。這是「最近一次認列」時的數字。</p>
      </div>

      <div v-if="vat" class="card" style="max-width: 560px">
        <div class="row" style="justify-content: space-between"><strong>營業稅</strong>
          <select v-model="period"><option v-for="x in periods" :key="x" :value="x">{{ x }} 起兩個月</option></select></div>
        <div class="prow"><span>估驗銷售額（未稅）・{{ vat.invoice_count }} 張發票</span><strong>{{ formatMoney(vat.sales_net) }}</strong></div>
        <div class="prow"><span>銷項稅額</span><strong>{{ formatMoney(vat.output_tax) }}</strong></div>
        <div class="prow"><span>進項稅額（可扣抵成本 {{ formatMoney(vat.purchases_deductible) }}）</span><strong>{{ formatMoney(vat.input_tax) }}</strong></div>
        <div class="prow total"><span>{{ vat.payable >= 0 ? '本期應納' : '本期留抵' }}</span><strong>{{ formatMoney(Math.abs(vat.payable)) }}</strong></div>
      </div>
    </template>
  </div>
</template>

<style scoped>
.pname { min-width: 220px; }
.warn { font-size: .78rem; background: #fff7ed; color: #c2410c; padding: .12rem .5rem; border-radius: 99px; margin-left: .5rem; }
.warn.sm { margin-left: .3rem; font-size: .72rem; }
.warn.red { background: #fef2f2; color: #b91c1c; }
.bar { position: relative; height: 22px; min-width: 120px; background: #f3f4f8; border-radius: 6px; overflow: hidden; }
.bar span { position: absolute; inset: 0 auto 0 0; background: linear-gradient(90deg, #c7d2fe, #a5b4fc); }
.bar em { position: relative; font-style: normal; font-size: .8rem; padding-left: .5rem; line-height: 22px; font-variant-numeric: tabular-nums; }
.prow { display: flex; justify-content: space-between; gap: .75rem; padding: .45rem 0; border-bottom: 1px solid #f0f1f5; font-size: .9rem; }
.prow strong { font-variant-numeric: tabular-nums; }
.prow.total { border-bottom: 0; color: var(--primary); }
.loss { color: var(--danger); }
</style>
