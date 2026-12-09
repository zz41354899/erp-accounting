<script setup lang="ts">
interface Menu { code: string; name: string; category: string; price: number; is_active: boolean }
interface Method { code: string; name: string }
interface Daily { id: number; doc_no: string; sale_date: string; gross: number; net: number; tax: number; cost_total: number; invoice_from: string | null; invoice_to: string | null; invoice_count: number; memo: string }
interface Settlement { id: number; settle_date: string; method_name: string; gross: number; fee: number }
interface Unsettled { method: string; name: string; amount: number }

const menu = ref<Menu[]>([])
const methods = ref<Method[]>([])
const sales = ref<Daily[]>([])
const settlements = ref<Settlement[]>([])
const unsettled = ref<Unsettled[]>([])
const error = ref('')
const message = ref('')
const f = reactive({ date: today(), invoice_from: '', invoice_to: '', invoice_count: '', memo: '' })
const qty = reactive<Record<string, string>>({})
const pay = reactive<Record<string, string>>({})
const st = reactive({ date: today(), method: 'card', gross: '', fee: '' })
const categories = computed(() => [...new Set(menu.value.filter(m => m.is_active).map(m => m.category))])
const gross = computed(() => menu.value.reduce((s, m) => s + m.price * (Number(qty[m.code]) || 0), 0))
const paid = computed(() => methods.value.reduce((s, m) => s + toMinor(pay[m.code] || 0), 0))
const diff = computed(() => gross.value - paid.value)

async function load() {
  const now = today()
  ;[menu.value, methods.value, sales.value, settlements.value] = await Promise.all([
    moduleApi<Menu[]>('restaurant', 'menu'), moduleApi<Method[]>('restaurant', 'payment-methods'),
    moduleApi<Daily[]>('restaurant', 'daily'), moduleApi<Settlement[]>('restaurant', 'settlements'),
  ])
  unsettled.value = (await moduleApi<{ unsettled: Unsettled[] }>('restaurant', 'analysis', undefined, { from: now, to: now })).unsettled
}
function fillCash() { pay.cash = String(((toMinor(pay.cash || 0) + diff.value) / MINOR_UNIT_SCALE)) }
async function submit() {
  error.value = ''; message.value = ''
  try {
    const r = await moduleApi<{ doc_no: string }>('restaurant', 'daily.create', {
      date: f.date, memo: f.memo, invoice_from: f.invoice_from || null, invoice_to: f.invoice_to || null, invoice_count: Number(f.invoice_count) || 0,
      items: menu.value.filter(m => Number(qty[m.code]) > 0).map(m => ({ code: m.code, qty: Number(qty[m.code]) })),
      payments: methods.value.filter(m => toMinor(pay[m.code] || 0) > 0).map(m => ({ method: m.code, amount: toMinor(pay[m.code]!) })),
    })
    message.value = `已日結 ${r.doc_no}，營收與食材成本已過帳`
    for (const k of Object.keys(qty)) qty[k] = ''
    for (const k of Object.keys(pay)) pay[k] = ''
    await load()
  } catch (e) { error.value = (e as Error).message }
}
async function settle() {
  error.value = ''; message.value = ''
  try {
    await moduleApi('restaurant', 'settlements.create', { date: st.date, method: st.method, gross: toMinor(st.gross || 0), fee: toMinor(st.fee || 0) })
    message.value = '撥款已入帳'; st.gross = ''; st.fee = ''
    await load()
  } catch (e) { error.value = (e as Error).message }
}
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="日結營收" subtitle="每天打烊後輸入各品項份數與收款方式，自動拆稅、過帳並依食譜扣食材" icon="receipt" />
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>

    <div class="card">
      <div class="row" style="justify-content: space-between">
        <strong>今日日結</strong>
        <input v-model="f.date" type="date">
      </div>
      <p v-if="!menu.length" class="muted">還沒有菜單，請先到「菜單與食譜」新增品項。</p>
      <div v-for="c in categories" :key="c" class="cat">
        <div class="cat-title">{{ c || '未分類' }}</div>
        <div class="items">
          <label v-for="m in menu.filter(x => x.is_active && x.category === c)" :key="m.code" class="item" :class="{ on: Number(qty[m.code]) > 0 }">
            <span class="iname">{{ m.name }}</span>
            <span class="iprice">{{ formatMoney(m.price) }}</span>
            <input v-model="qty[m.code]" type="number" min="0" placeholder="0">
          </label>
        </div>
      </div>
      <div class="pay">
        <div>
          <div class="muted" style="font-size: .82rem">收款方式</div>
          <div class="row" style="margin-top: .35rem">
            <label v-for="m in methods" :key="m.code" class="pm">{{ m.name }}<input v-model="pay[m.code]" type="number" min="0" placeholder="0"></label>
            <button v-if="diff" class="btn ghost sm" @click="fillCash">差額記現金</button>
          </div>
        </div>
        <div class="sum">
          <div>營收（含稅）<strong>{{ formatMoney(gross) }}</strong></div>
          <div :class="diff ? 'bad' : 'good'">{{ diff ? `收款差額 ${formatMoney(diff)}` : '收款相符' }}</div>
        </div>
      </div>
      <div class="row" style="margin-top: .9rem">
        <input v-model="f.invoice_from" placeholder="發票起號" style="width: 140px">
        <input v-model="f.invoice_to" placeholder="發票迄號" style="width: 140px">
        <input v-model="f.invoice_count" type="number" placeholder="張數" style="width: 90px">
        <input v-model="f.memo" placeholder="備註" style="flex: 1">
        <button class="btn" :disabled="!gross || !!diff" @click="submit">日結並過帳</button>
      </div>
    </div>

    <div class="grid2" style="display: grid; grid-template-columns: 1.4fr 1fr; gap: 1.1rem; margin-top: 1.1rem">
      <div class="card">
        <strong>日結紀錄</strong>
        <table style="margin-top: .5rem">
          <thead><tr><th>日期</th><th>單號</th><th class="num">含稅營收</th><th class="num">稅額</th><th class="num">食材成本</th><th class="num">成本率</th></tr></thead>
          <tbody>
            <tr v-for="s in sales" :key="s.id">
              <td>{{ s.sale_date }}</td><td>{{ s.doc_no }}</td><td class="num">{{ formatMoney(s.gross) }}</td><td class="num">{{ formatMoney(s.tax) }}</td>
              <td class="num">{{ formatMoney(s.cost_total) }}</td><td class="num">{{ s.net ? `${(s.cost_total / s.net * 100).toFixed(1)}%` : '' }}</td>
            </tr>
            <tr v-if="!sales.length"><td colspan="6" class="muted">尚無日結</td></tr>
          </tbody>
        </table>
      </div>
      <div class="card">
        <strong>刷卡與外送撥款</strong>
        <p class="muted" style="font-size: .85rem">信用卡、行動支付、外送平台的錢入帳時記錄，手續費記入營業費用。</p>
        <div class="unsettled">
          <div v-for="u in unsettled" :key="u.method"><span class="muted">{{ u.name }}待撥款</span><strong>{{ formatMoney(u.amount) }}</strong></div>
        </div>
        <div class="row" style="margin-top: .75rem">
          <select v-model="st.method"><option v-for="m in methods.filter(m => m.code !== 'cash')" :key="m.code" :value="m.code">{{ m.name }}</option></select>
          <input v-model="st.date" type="date">
          <input v-model="st.gross" type="number" placeholder="撥款營收金額" style="width: 130px">
          <input v-model="st.fee" type="number" placeholder="手續費" style="width: 100px">
          <button class="btn" :disabled="!st.gross" @click="settle">入帳</button>
        </div>
        <table v-if="settlements.length" style="margin-top: .75rem">
          <tbody><tr v-for="s in settlements.slice(0, 6)" :key="s.id"><td>{{ s.settle_date }}</td><td>{{ s.method_name }}</td><td class="num">{{ formatMoney(s.gross) }}</td><td class="num muted">費 {{ formatMoney(s.fee) }}</td></tr></tbody>
        </table>
      </div>
    </div>
  </div>
</template>

<style scoped>
.cat { margin-top: 1rem; }
.cat-title { font-size: .78rem; color: var(--muted); letter-spacing: .08em; margin-bottom: .45rem; }
.items { display: grid; grid-template-columns: repeat(auto-fill, minmax(190px, 1fr)); gap: .55rem; }
.item { display: grid; grid-template-columns: 1fr 70px; grid-template-rows: auto auto; gap: 0 .5rem; align-items: center; padding: .6rem .7rem; border: 1px solid var(--border); border-radius: 11px; cursor: text; transition: border-color .15s, background .15s; }
.item.on { border-color: #a5b4fc; background: var(--primary-soft); }
.iname { font-weight: 500; color: var(--text); }
.iprice { grid-row: 2; font-size: .8rem; color: var(--muted); }
.item input { grid-row: 1 / span 2; grid-column: 2; width: 70px; text-align: right; }
.pay { display: flex; justify-content: space-between; align-items: flex-end; gap: 1rem; margin-top: 1.1rem; padding-top: 1rem; border-top: 1px solid #eef0f5; flex-wrap: wrap; }
.pm { display: flex; flex-direction: column; gap: .2rem; font-size: .8rem; color: var(--muted); }
.pm input { width: 120px; }
.sum { text-align: right; }
.sum strong { font-size: 1.35rem; margin-left: .5rem; color: var(--text); }
.good { color: var(--success); font-size: .85rem; }
.bad { color: var(--danger); font-size: .85rem; }
.unsettled { display: grid; grid-template-columns: repeat(3, 1fr); gap: .5rem; margin-top: .5rem; }
.unsettled > div { display: flex; flex-direction: column; padding: .55rem .7rem; background: #f8f9fc; border-radius: 10px; font-size: .8rem; }
.unsettled strong { font-size: 1rem; font-variant-numeric: tabular-nums; }
</style>
