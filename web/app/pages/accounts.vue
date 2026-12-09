<script setup lang="ts">
const accounts = ref<Account[]>([])
const roles = ref<Record<string, string>>({})
const showInactive = ref(false)
const error = ref('')
const message = ref('')
const form = reactive({ parent_code: '', code: '', name: '' })

const roleLabel: Record<string, string> = {
  cash: '現金', bank: '銀行存款', ar: '應收帳款', ap: '應付帳款', output_tax: '銷項稅額', input_tax: '進項稅額', vat_payable: '應付營業稅',
  inventory: '存貨', cogs: '銷貨成本', sales_revenue: '銷貨收入', sales_return: '銷貨退回', sales_allowance: '銷貨折讓',
  service_revenue: '勞務收入', service_cost: '勞務成本', retained_earnings: '累積盈虧', current_year_profit: '本期損益',
}
const depth = (a: Account) => {
  let d = 0, p = a.parent_id
  while (p) { d++; p = accounts.value.find(x => x.id === p)?.parent_id ?? null }
  return d
}
const rolesByCode = computed(() => {
  const m: Record<string, string[]> = {}
  for (const [r, c] of Object.entries(roles.value)) (m[c] ??= []).push(roleLabel[r] ?? r)
  return m
})

async function load() {
  ;[accounts.value, roles.value] = await Promise.all([
    api<Account[]>(`/accounts${showInactive.value ? '?all=true' : ''}`), api<Record<string, string>>('/account-roles'),
  ])
}
async function create() {
  error.value = ''; message.value = ''
  try {
    await api('/accounts', { method: 'POST', body: { ...form, parent_code: form.parent_code || null } })
    message.value = `已新增 ${form.code} ${form.name}`
    form.code = ''; form.name = ''
    await load()
  } catch (e) { error.value = (e as Error).message }
}
async function toggle(a: Account) {
  error.value = ''
  try { await api(`/accounts/${a.code}`, { method: 'PATCH', body: { is_active: !a.is_active } }); await load() }
  catch (e) { error.value = (e as Error).message }
}
watch(showInactive, load)
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="會計科目" subtitle="依商業會計項目表編排的科目表" icon="accounts" />
    <div class="card">
      <strong>新增科目</strong>
      <div class="row" style="margin-top: .75rem">
        <select v-model="form.parent_code">
          <option value="">上層科目</option>
          <option v-for="a in accounts" :key="a.code" :value="a.code">{{ a.code }} {{ a.name }}</option>
        </select>
        <input v-model="form.code" placeholder="代碼，例如 110301" style="width: 160px">
        <input v-model="form.name" placeholder="名稱，例如 台銀活存">
        <button class="btn" :disabled="!form.code || !form.name || !form.parent_code" @click="create">新增</button>
      </div>
      <p class="muted" style="font-size: .85rem">上層科目若原本可記帳，會自動轉成彙總科目；已有分錄的科目不能再加子科目。</p>
      <p v-if="error" class="error">{{ error }}</p>
      <p v-if="message" class="ok">{{ message }}</p>
    </div>
    <div class="card" style="margin-top: 1.25rem">
      <div class="row" style="justify-content: space-between">
        <strong>科目表（台灣一般商業範本）</strong>
        <label><input v-model="showInactive" type="checkbox"> 顯示停用科目</label>
      </div>
      <table style="margin-top: .5rem">
        <thead><tr><th>代碼</th><th>名稱</th><th>類別</th><th>正常餘額</th><th>系統用途</th><th /></tr></thead>
        <tbody>
          <tr v-for="a in accounts" :key="a.id" :class="{ muted: !a.is_active }">
            <td>{{ a.code }}</td>
            <td :style="{ paddingLeft: `${0.75 + depth(a) * 1.1}rem`, fontWeight: a.is_postable ? 400 : 600 }">{{ a.name }}</td>
            <td>{{ kindLabel[a.kind] }}</td>
            <td>{{ a.normal_side === 'debit' ? '借' : '貸' }}</td>
            <td><span v-for="r in rolesByCode[a.code] ?? []" :key="r" class="badge" style="margin-right: .25rem">{{ r }}</span></td>
            <td><button v-if="a.is_postable" class="btn ghost sm" @click="toggle(a)">{{ a.is_active ? '停用' : '啟用' }}</button></td>
          </tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
