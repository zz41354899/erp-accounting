<script setup lang="ts">
interface Product { id: number; sku: string; name: string; unit: string; sale_price: number; is_active: boolean; stock_qty: number; stock_cost: number }
interface Move { id: number; move_date: string; doc_no: string; kind: string; qty: number; cost_amount: number; balance_qty: number; balance_cost: number }
const products = ref<Product[]>([])
const moves = ref<Move[]>([])
const selected = ref<Product | null>(null)
const error = ref('')
const message = ref('')
const form = reactive({ sku: '', name: '', unit: '個', sale_price: '' })
const kindLabel: Record<string, string> = { purchase: '進貨', sale: '銷貨', purchase_return: '進貨退出', sales_return: '銷貨退回' }
const totalCost = computed(() => products.value.reduce((s, p) => s + p.stock_cost, 0))

async function load() {
  try { products.value = await moduleApi<Product[]>('trading', 'products') } catch (e) { error.value = (e as Error).message }
}
async function create() {
  error.value = ''; message.value = ''
  try {
    await moduleApi('trading', 'products.create', { ...form, sale_price: toMinor(form.sale_price || 0) })
    message.value = `已新增 ${form.name}`; Object.assign(form, { sku: '', name: '', sale_price: '' }); await load()
  } catch (e) { error.value = (e as Error).message }
}
async function open(p: Product) {
  selected.value = p
  moves.value = await moduleApi<Move[]>('trading', 'stock.moves', undefined, { sku: p.sku })
}
onMounted(load)
</script>

<template>
  <div>
    <PageHeader title="商品與庫存" subtitle="移動加權平均成本的商品庫存" icon="package" />
    <div class="card">
      <strong>新增商品</strong>
      <div class="row" style="margin-top: .5rem">
        <input v-model="form.sku" placeholder="商品編號" style="width: 130px">
        <input v-model="form.name" placeholder="名稱">
        <input v-model="form.unit" placeholder="單位" style="width: 70px">
        <input v-model="form.sale_price" type="number" placeholder="建議售價（未稅）" style="width: 160px">
        <button class="btn" :disabled="!form.sku || !form.name" @click="create">新增</button>
      </div>
      <p v-if="error" class="error">{{ error }}</p>
      <p v-if="message" class="ok">{{ message }}</p>
    </div>
    <div class="card" style="margin-top: 1rem">
      <strong>庫存（移動加權平均）</strong>
      <table style="margin-top: .5rem">
        <thead><tr><th>編號</th><th>名稱</th><th>單位</th><th class="num">建議售價</th><th class="num">庫存數量</th><th class="num">庫存成本</th><th class="num">平均單位成本</th></tr></thead>
        <tbody>
          <tr v-for="p in products" :key="p.id" class="clickable" @click="open(p)">
            <td>{{ p.sku }}</td><td>{{ p.name }}</td><td>{{ p.unit }}</td><td class="num">{{ formatMoney(p.sale_price) }}</td>
            <td class="num">{{ p.stock_qty }}</td><td class="num">{{ formatMoney(p.stock_cost) }}</td>
            <td class="num">{{ p.stock_qty ? formatMoney(Math.round(p.stock_cost / p.stock_qty)) : '' }}</td>
          </tr>
          <tr><td /><td><strong>合計</strong></td><td /><td /><td /><td class="num"><strong>{{ formatMoney(totalCost) }}</strong></td><td /></tr>
        </tbody>
      </table>
      <p class="muted" style="font-size: .85rem">庫存成本合計應等於總帳「商品存貨」科目餘額。</p>
    </div>
    <div v-if="selected" class="card" style="margin-top: 1rem">
      <div class="row" style="justify-content: space-between"><strong>{{ selected.sku }} {{ selected.name }} 庫存異動</strong><button class="btn ghost sm" @click="selected = null">關閉</button></div>
      <table style="margin-top: .5rem">
        <thead><tr><th>日期</th><th>單號</th><th>類別</th><th class="num">數量</th><th class="num">成本</th><th class="num">結存數量</th><th class="num">結存成本</th></tr></thead>
        <tbody>
          <tr v-for="m in moves" :key="m.id">
            <td>{{ m.move_date }}</td><td>{{ m.doc_no }}</td><td>{{ kindLabel[m.kind] }}</td>
            <td class="num">{{ m.qty }}</td><td class="num">{{ formatMoney(m.cost_amount) }}</td><td class="num">{{ m.balance_qty }}</td><td class="num">{{ formatMoney(m.balance_cost) }}</td>
          </tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
