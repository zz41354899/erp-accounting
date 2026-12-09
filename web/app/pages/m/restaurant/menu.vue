<script setup lang="ts">
import type { ImportColumn } from '~/components/ImportBox.vue'
interface MenuCost { code: string; name: string; category: string; price: number; net_price: number; cost: number; cost_rate_bp: number; has_recipe: boolean }
interface Ingredient { sku: string; name: string; unit: string; unit_cost: number }
interface RecipeLine { ingredient: string; ingredient_name?: string; unit?: string; qty: number | string }

const items = ref<MenuCost[]>([])
const ingredients = ref<Ingredient[]>([])
const error = ref('')
const message = ref('')
const nf = reactive({ code: '', name: '', category: '', price: '' })
const editing = ref<MenuCost | null>(null)
const recipe = ref<RecipeLine[]>([])
const newPrice = ref('')
const recipeCost = computed(() => recipe.value.reduce((s, l) => s + (Number(l.qty) || 0) * (ingredients.value.find(i => i.sku === l.ingredient)?.unit_cost ?? 0), 0))
const rateClass = (bp: number) => (bp >= 4000 ? 'bad' : bp >= 3200 ? 'mid' : 'good')

async function load() {
  ;[items.value, ingredients.value] = await Promise.all([moduleApi<MenuCost[]>('restaurant', 'menu.costs'), moduleApi<Ingredient[]>('restaurant', 'ingredients')])
}
async function run(fn: () => Promise<string>) {
  error.value = ''; message.value = ''
  try { message.value = await fn(); await load() } catch (e) { error.value = (e as Error).message }
}
const add = () => run(async () => {
  await moduleApi('restaurant', 'menu.create', { ...nf, price: toMinor(nf.price || 0) })
  const m = `已新增 ${nf.name}`; Object.assign(nf, { code: '', name: '', price: '' }); return m
})
async function open(m: MenuCost) {
  editing.value = m; newPrice.value = String(m.price / MINOR_UNIT_SCALE)
  recipe.value = await moduleApi<RecipeLine[]>('restaurant', 'recipe', undefined, { item: m.code })
  if (!recipe.value.length) recipe.value = [{ ingredient: '', qty: '' }]
}
const saveRecipe = () => run(async () => {
  await moduleApi('restaurant', 'recipe.set', { item: editing.value!.code, lines: recipe.value.filter(l => l.ingredient && Number(l.qty) > 0).map(l => ({ ingredient: l.ingredient, qty: Number(l.qty) })) })
  if (toMinor(newPrice.value || 0) !== editing.value!.price) await moduleApi('restaurant', 'menu.update', { code: editing.value!.code, price: toMinor(newPrice.value || 0) })
  return `已更新 ${editing.value!.name}`
})
const cols: ImportColumn[] = [
  { key: 'code', label: '品項代碼', required: true, example: 'M01' },
  { key: 'name', label: '品項名稱', required: true, example: '牛肉麵' },
  { key: 'category', label: '分類', example: '麵食' },
  { key: 'price', label: '含稅售價', required: true, example: '210' },
]
async function importRow(r: Record<string, string>) {
  await moduleApi('restaurant', 'menu.create', { code: r.code, name: r.name, category: r.category ?? '', price: toMinor(r.price || 0) })
}
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="菜單與食譜" subtitle="設定售價與每份食材用量，日結時自動扣料，並算出每道菜的食材成本率" icon="journal" />
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>

    <div class="card">
      <strong>菜單</strong>
      <table style="margin-top: .5rem">
        <thead><tr><th>代碼</th><th>品項</th><th>分類</th><th class="num">含稅售價</th><th class="num">未稅</th><th class="num">理論食材成本</th><th class="num">成本率</th><th /></tr></thead>
        <tbody>
          <tr v-for="m in items" :key="m.code" class="clickable" @click="open(m)">
            <td>{{ m.code }}</td><td><strong>{{ m.name }}</strong></td><td>{{ m.category }}</td>
            <td class="num">{{ formatMoney(m.price) }}</td><td class="num">{{ formatMoney(m.net_price) }}</td>
            <td class="num">{{ m.has_recipe ? formatMoney(m.cost) : '' }}</td>
            <td class="num"><span v-if="m.has_recipe" class="rate" :class="rateClass(m.cost_rate_bp)">{{ (m.cost_rate_bp / 100).toFixed(1) }}%</span><span v-else class="muted">未設定食譜</span></td>
            <td><button class="btn ghost sm">食譜</button></td>
          </tr>
          <tr v-if="!items.length"><td colspan="8" class="muted">尚無品項</td></tr>
        </tbody>
      </table>
      <p class="muted" style="font-size: .82rem">理論成本依目前食材平均成本計算。餐飲業食材成本率一般約 30% 到 40%，超過 40% 以紅色標示。</p>
    </div>

    <div v-if="editing" class="card" style="border-color: var(--primary)">
      <div class="row" style="justify-content: space-between">
        <strong>{{ editing.name }} 的食譜（每份用量）</strong>
        <button class="btn ghost sm" @click="editing = null">關閉</button>
      </div>
      <table style="margin-top: .5rem">
        <thead><tr><th>食材</th><th class="num">每份用量</th><th class="num">成本</th><th /></tr></thead>
        <tbody>
          <tr v-for="(l, i) in recipe" :key="i">
            <td><select v-model="l.ingredient" style="min-width: 220px"><option value="">選擇食材</option><option v-for="g in ingredients" :key="g.sku" :value="g.sku">{{ g.name }}（{{ g.unit }}）</option></select></td>
            <td class="num"><input v-model="l.qty" type="number" step="0.001" style="width: 120px"> {{ ingredients.find(g => g.sku === l.ingredient)?.unit }}</td>
            <td class="num">{{ formatMoney(Math.round((Number(l.qty) || 0) * (ingredients.find(g => g.sku === l.ingredient)?.unit_cost ?? 0))) }}</td>
            <td><button class="btn ghost sm" @click="recipe.splice(i, 1)">刪除</button></td>
          </tr>
          <tr><td><button class="btn ghost sm" @click="recipe.push({ ingredient: '', qty: '' })">＋ 食材</button></td><td class="num">每份成本</td><td class="num"><strong>{{ formatMoney(Math.round(recipeCost)) }}</strong></td><td /></tr>
        </tbody>
      </table>
      <div class="row" style="margin-top: .75rem">
        <label class="muted">含稅售價 <input v-model="newPrice" type="number" style="width: 110px"></label>
        <button class="btn" @click="saveRecipe">儲存</button>
      </div>
    </div>

    <div class="card">
      <strong>新增品項</strong>
      <div class="row" style="margin-top: .5rem">
        <input v-model="nf.code" placeholder="代碼" style="width: 100px">
        <input v-model="nf.name" placeholder="品項名稱">
        <input v-model="nf.category" placeholder="分類，例如 麵食" style="width: 150px">
        <input v-model="nf.price" type="number" placeholder="含稅售價" style="width: 120px">
        <button class="btn" :disabled="!nf.code || !nf.name || !nf.price" @click="add">新增</button>
      </div>
      <ImportBox :columns="cols" template="菜單範本" :import-row="importRow" @done="load" />
    </div>
  </div>
</template>

<style scoped>
.rate { padding: .1rem .5rem; border-radius: 999px; font-size: .8rem; font-weight: 600; }
.good { background: #ecfdf5; color: #047857; }
.mid { background: #fffbeb; color: #b45309; }
.bad { background: #fef2f2; color: #b91c1c; }
</style>
