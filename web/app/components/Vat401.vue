<script setup lang="ts">
const props = defineProps<{ module: string }>()
interface VatLine { doc_no: string; format: string; invoice_no: string; date: string; buyer_tax_id: string; seller_tax_id: string; net: number; tax: number; tax_type: string; deduction_code: string | null }
interface Report { period_start: string; period_end: string; company_tax_id: string; lines: VatLine[]; summary: Record<string, number> }

const now = new Date()
const startMonth = now.getMonth() % 2 === 0 ? now.getMonth() + 1 : now.getMonth()
const period = ref(`${now.getFullYear()}-${String(startMonth).padStart(2, '0')}`)
const carry = ref('0')
const report = ref<Report | null>(null)
const error = ref('')
const periods = computed(() => {
  const y = Number(period.value.slice(0, 4))
  return [y - 1, y].flatMap(yy => [1, 3, 5, 7, 9, 11].map(m => `${yy}-${String(m).padStart(2, '0')}`))
})
const rows: [string, string][] = [
  ['sales_taxable', '應稅銷售額'], ['output_tax', '銷項稅額'], ['sales_zero_rate', '零稅率銷售額'], ['sales_exempt', '免稅銷售額'],
  ['sales_returns', '銷貨退回及折讓'], ['sales_return_tax', '退回及折讓稅額'], ['net_output_tax', '銷項稅額合計'],
  ['purchases_deductible', '可扣抵進貨及費用'], ['purchase_tax_deductible', '進貨及費用進項稅額'],
  ['fixed_assets_deductible', '可扣抵固定資產'], ['fixed_asset_tax_deductible', '固定資產進項稅額'],
  ['purchases_non_deductible', '不可扣抵進項（含稅）'], ['purchase_returns', '進貨退出及折讓'], ['purchase_return_tax', '退出及折讓稅額'],
  ['net_input_tax', '可扣抵進項稅額合計'], ['carry_forward_in', '上期累積留抵稅額'], ['tax_payable', '本期應實繳稅額'], ['carry_forward_out', '本期累積留抵稅額'],
]
const mediaUrl = computed(() => `/api/m/${props.module}/vat.media?period=${period.value}`)
async function load() {
  error.value = ''
  try { report.value = await moduleApi<Report>(props.module, 'vat.report', undefined, { period: period.value, carry_forward: String(toMinor(carry.value || 0)) }) }
  catch (e) { error.value = (e as Error).message }
}
watch(period, load)
onMounted(load)
</script>

<template>
  <div>
    <PageHeader title="營業稅 401 申報" subtitle="依發票明細彙總營業稅，匯出媒體申報檔" icon="percent" />
    <div class="card row" style="margin-bottom: 1rem">
      <label>申報期間 <select v-model="period"><option v-for="p in periods" :key="p" :value="p">{{ p.slice(0, 4) }} 年 {{ Number(p.slice(5)) }}–{{ Number(p.slice(5)) + 1 }} 月</option></select></label>
      <label>上期留抵 <input v-model="carry" type="number" style="width: 120px"></label>
      <button class="btn" @click="load">計算</button>
      <span style="flex: 1" />
      <a class="btn ghost" :href="mediaUrl" style="text-decoration: none">下載媒體申報檔</a>
    </div>
    <p v-if="error" class="error">{{ error }}</p>
    <p class="muted" style="font-size: .85rem">媒體檔依財政部媒體申報格式產生（每筆 81 位元組），需先在設定填寫統一編號與稅籍編號。正式申報前請用財政部申報軟體檢核。</p>
    <template v-if="report">
      <div class="card">
        <strong>申報書彙總（{{ report.period_start }} 至 {{ report.period_end }}）</strong>
        <table style="margin-top: .5rem">
          <tbody>
            <tr v-for="[k, l] in rows" :key="k" :class="{ grand: ['net_output_tax', 'net_input_tax', 'tax_payable', 'carry_forward_out'].includes(k) }">
              <td>{{ l }}</td><td class="num">{{ formatMoney(report.summary[k] ?? 0) }}</td>
            </tr>
          </tbody>
        </table>
      </div>
      <div class="card" style="margin-top: 1rem">
        <strong>發票明細（{{ report.lines.length }} 筆）</strong>
        <table style="margin-top: .5rem">
          <thead><tr><th>格式</th><th>發票號碼</th><th>日期</th><th>買受人統編</th><th>銷售人統編</th><th>課稅別</th><th>扣抵</th><th class="num">銷售額</th><th class="num">稅額</th><th>單號</th></tr></thead>
          <tbody>
            <tr v-for="l in report.lines" :key="l.doc_no">
              <td>{{ l.format }}</td><td>{{ l.invoice_no }}</td><td>{{ l.date }}</td><td>{{ l.buyer_tax_id }}</td><td>{{ l.seller_tax_id }}</td>
              <td>{{ l.tax_type }}</td><td>{{ l.deduction_code }}</td><td class="num">{{ formatMoney(l.net) }}</td><td class="num">{{ formatMoney(l.tax) }}</td><td>{{ l.doc_no }}</td>
            </tr>
          </tbody>
        </table>
      </div>
    </template>
  </div>
</template>

<style scoped>
tr.grand td { font-weight: 700; background: var(--primary-soft); }
</style>
