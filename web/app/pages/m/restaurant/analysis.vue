<script setup lang="ts">
interface ItemSales { code: string; name: string; category: string; qty: number; amount: number; cost: number }
interface PaySum { method: string; name: string; amount: number }
interface Analysis { days: number; gross: number; net: number; tax: number; recipe_cost: number; count_loss: number; food_cost_rate_bp: number; items: ItemSales[]; payments: PaySum[]; unsettled: PaySum[] }
interface Vat { from: string; to: string; mode: string; sales_net: number; output_tax: number; invoice_count: number; purchases_deductible: number; input_tax: number; payable: number }

const now = new Date()
const first = new Date(now.getFullYear(), now.getMonth(), 1).toLocaleDateString('sv-SE')
const q = reactive({ from: first, to: today() })
const a = ref<Analysis | null>(null)
const vat = ref<Vat | null>(null)
const vatMode = ref('general')
const periods = computed(() => {
  const out: string[] = []
  for (let i = 0; i < 12; i++) {
    const d = new Date(now.getFullYear(), now.getMonth() - i * 2, 1)
    const m = d.getMonth() + 1 - ((d.getMonth()) % 2)
    const s = `${d.getFullYear()}-${String(m).padStart(2, '0')}`
    if (!out.includes(s)) out.push(s)
  }
  return out
})
const period = ref('')
const error = ref('')
const message = ref('')
const pct = (n: number, d: number) => (d ? `${(n / d * 100).toFixed(1)}%` : '—')
const maxAmount = computed(() => Math.max(1, ...(a.value?.items.map(i => i.amount) ?? [1])))

async function load() {
  error.value = ''
  try {
    a.value = await moduleApi<Analysis>('restaurant', 'analysis', undefined, q)
    vatMode.value = (await moduleApi<{ vat_mode: string }>('restaurant', 'settings')).vat_mode
    if (!period.value) period.value = periods.value[0]!
    vat.value = await moduleApi<Vat>('restaurant', 'vat.summary', undefined, { period: period.value })
  } catch (e) { error.value = (e as Error).message }
}
async function setMode(m: string) {
  await moduleApi('restaurant', 'settings.set', { vat_mode: m })
  message.value = m === 'small' ? '已改為小規模營業人：之後的日結不拆稅、進項稅額不扣抵' : '已改為一般營業人（5%）'
  await load()
}
watch(() => [q.from, q.to, period.value], load)
onMounted(load)
</script>

<template>
  <div>
    <PageHeader title="營業分析" subtitle="營收、食材成本率、熱銷品項、收款方式與營業稅" icon="reports">
      <input v-model="q.from" type="date"><input v-model="q.to" type="date">
    </PageHeader>
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>
    <template v-if="a">
      <div class="grid grid-4">
        <div class="card stat"><div class="stat-icon" style="background: #eef2ff; color: #4f46e5"><AppIcon name="receipt" :size="20" /></div>
          <div><div class="label">營收（含稅）</div><div class="value">{{ formatMoney(a.gross) }}</div></div></div>
        <div class="card stat"><div class="stat-icon" style="background: #ecfdf5; color: #059669"><AppIcon name="calendar" :size="20" /></div>
          <div><div class="label">營業 {{ a.days }} 天・日均</div><div class="value">{{ formatMoney(a.days ? Math.round(a.gross / a.days) : 0) }}</div></div></div>
        <div class="card stat"><div class="stat-icon" style="background: #fff7ed; color: #ea580c"><AppIcon name="package" :size="20" /></div>
          <div><div class="label">食材成本（含盤損）</div><div class="value">{{ formatMoney(a.recipe_cost + a.count_loss) }}</div></div></div>
        <div class="card stat"><div class="stat-icon" style="background: #f5f3ff; color: #7c3aed"><AppIcon name="percent" :size="20" /></div>
          <div><div class="label">食材成本率</div><div class="value">{{ (a.food_cost_rate_bp / 100).toFixed(1) }}%</div></div></div>
      </div>

      <div class="grid2" style="display: grid; grid-template-columns: 1.5fr 1fr; gap: 1.1rem; margin-top: 1.1rem">
        <div class="card">
          <strong>品項銷售</strong>
          <table style="margin-top: .5rem">
            <thead><tr><th>品項</th><th class="num">份數</th><th>營收</th><th class="num">食材成本</th><th class="num">成本率</th></tr></thead>
            <tbody>
              <tr v-for="i in a.items" :key="i.code">
                <td>{{ i.name }}</td><td class="num">{{ i.qty }}</td>
                <td><div class="bar"><span :style="{ width: `${i.amount / maxAmount * 100}%` }" /><em>{{ formatMoney(i.amount) }}</em></div></td>
                <td class="num">{{ formatMoney(i.cost) }}</td><td class="num">{{ pct(i.cost, vatMode === 'small' ? i.amount : i.amount / 1.05) }}</td>
              </tr>
              <tr v-if="!a.items.length"><td colspan="5" class="muted">這段期間沒有日結</td></tr>
            </tbody>
          </table>
          <p class="muted" style="font-size: .82rem">依食譜扣料成本 {{ formatMoney(a.recipe_cost) }}，盤點差異 {{ formatMoney(a.count_loss) }}。</p>
        </div>
        <div>
          <div class="card">
            <strong>收款方式</strong>
            <div v-for="p in a.payments" :key="p.method" class="prow"><span>{{ p.name }}</span><span class="muted">{{ pct(p.amount, a.gross) }}</span><strong>{{ formatMoney(p.amount) }}</strong></div>
            <div class="muted" style="font-size: .8rem; margin-top: .75rem">尚未撥款</div>
            <div v-for="u in a.unsettled" :key="u.method" class="prow"><span>{{ u.name }}</span><span /><strong>{{ formatMoney(u.amount) }}</strong></div>
          </div>
          <div v-if="vat" class="card">
            <div class="row" style="justify-content: space-between">
              <strong>營業稅</strong>
              <select v-model="period"><option v-for="p in periods" :key="p" :value="p">{{ p }} 起兩個月</option></select>
            </div>
            <template v-if="vat.mode === 'general'">
              <div class="prow"><span>銷售額（未稅）</span><span /><strong>{{ formatMoney(vat.sales_net) }}</strong></div>
              <div class="prow"><span>銷項稅額</span><span /><strong>{{ formatMoney(vat.output_tax) }}</strong></div>
              <div class="prow"><span>可扣抵進貨</span><span /><strong>{{ formatMoney(vat.purchases_deductible) }}</strong></div>
              <div class="prow"><span>進項稅額</span><span /><strong>{{ formatMoney(vat.input_tax) }}</strong></div>
              <div class="prow total"><span>{{ vat.payable >= 0 ? '本期應納' : '本期留抵' }}</span><span /><strong>{{ formatMoney(Math.abs(vat.payable)) }}</strong></div>
            </template>
            <p v-else class="muted">小規模營業人由國稅局按季查定課徵，不需自行申報 401。本期銷售額 {{ formatMoney(vat.sales_net) }}。</p>
            <div class="row" style="margin-top: .75rem; font-size: .82rem">
              <span class="muted">營業人類別</span>
              <button class="btn sm" :class="{ ghost: vatMode !== 'general' }" @click="setMode('general')">一般（5%）</button>
              <button class="btn sm" :class="{ ghost: vatMode !== 'small' }" @click="setMode('small')">小規模</button>
            </div>
          </div>
        </div>
      </div>
    </template>
  </div>
</template>

<style scoped>
.page-actions input { width: 150px; }
.bar { position: relative; height: 24px; min-width: 160px; background: #f3f4f8; border-radius: 6px; overflow: hidden; }
.bar span { position: absolute; inset: 0 auto 0 0; background: linear-gradient(90deg, #c7d2fe, #a5b4fc); border-radius: 6px; }
.bar em { position: relative; font-style: normal; font-size: .82rem; padding-left: .5rem; line-height: 24px; font-variant-numeric: tabular-nums; }
.prow { display: grid; grid-template-columns: 1fr auto auto; gap: .75rem; padding: .45rem 0; border-bottom: 1px solid #f0f1f5; font-size: .9rem; }
.prow strong { font-variant-numeric: tabular-nums; min-width: 100px; text-align: right; }
.prow.total { border-bottom: 0; color: var(--primary); }
</style>
