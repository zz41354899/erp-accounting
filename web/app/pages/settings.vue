<script setup lang="ts">
const company = reactive({ name: '', tax_id: '', industry: '', tax_registration_no: '' })
const { modules, refreshModules } = useModules()
const switching = ref('')
const dimTypes = ref<DimensionType[]>([])
const dimValues = ref<DimensionValue[]>([])
const fields = ref<FieldDef[]>([])
const error = ref('')
const message = ref('')
const newType = reactive({ code: '', name: '' })
const newValue = reactive({ type: '', code: '', name: '' })
const newField = reactive({ entity: 'journal_entry', key: '', label: '', field_type: 'text', required: false, options: '' })
const restoreMsg = ref('')
async function restore(ev: Event) {
  const file = (ev.target as HTMLInputElement).files?.[0]
  if (!file) return
  error.value = ''; restoreMsg.value = ''
  try {
    const res = await fetch('/api/restore', { method: 'POST', body: file, credentials: 'same-origin' })
    const j = await res.json()
    if (!res.ok) throw new Error(j.error ?? res.status)
    restoreMsg.value = `${j.message}（備份內有 ${j.entries} 張傳票）`
  } catch (e) { error.value = (e as Error).message }
  ;(ev.target as HTMLInputElement).value = ''
}
const entityLabel: Record<string, string> = { journal_entry: '傳票', account: '科目', counterparty: '客戶廠商' }

async function load() {
  const [c, t, v, f] = await Promise.all([
    api<typeof company>('/company'), api<DimensionType[]>('/dimensions'), api<DimensionValue[]>('/dimensions/_all/values'), api<FieldDef[]>('/custom-fields'),
  ])
  Object.assign(company, c); dimTypes.value = t; dimValues.value = v; fields.value = f
}
async function run(fn: () => Promise<unknown>, ok: string) {
  error.value = ''; message.value = ''
  try { await fn(); message.value = ok; await load() } catch (e) { error.value = (e as Error).message }
}
async function activate(code: string) {
  await run(async () => { await api(`/modules/${code}/activate`, { method: 'POST' }); await refreshModules(); switching.value = '' }, '已切換產業模組')
}
const saveCompany = () => run(() => api('/company', { method: 'PUT', body: company }), '公司資料已儲存')
const addType = () => run(async () => { await api('/dimensions', { method: 'POST', body: newType }); newType.code = ''; newType.name = '' }, '已新增維度')
const addValue = () => run(async () => {
  await api(`/dimensions/${newValue.type}/values`, { method: 'POST', body: { code: newValue.code, name: newValue.name } })
  newValue.code = ''; newValue.name = ''
}, '已新增維度值')
const addField = () => run(async () => {
  await api('/custom-fields', { method: 'POST', body: { ...newField, options: newField.options.split(/[,，]/).map(s => s.trim()).filter(Boolean) } })
  newField.key = ''; newField.label = ''; newField.options = ''
}, '已新增自訂欄位')
onMounted(() => { refreshModules(); load().catch(e => (error.value = e.message)) })
</script>

<template>
  <div>
    <PageHeader title="設定" subtitle="公司資料、產業模組、備份還原、分析維度與自訂欄位" icon="settings" />
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>
    <div class="card">
      <strong>公司資料</strong>
      <div class="row" style="margin-top: .75rem">
        <input v-model="company.name" placeholder="公司名稱">
        <input v-model="company.tax_id" placeholder="統一編號" maxlength="8" style="width: 120px">
        <input v-model="company.tax_registration_no" placeholder="稅籍編號（9 碼）" maxlength="9" style="width: 150px">
        <button class="btn" @click="saveCompany">儲存</button>
      </div>
    </div>

    <div class="card" style="margin-top: 1.25rem">
      <strong>產業模組</strong>
      <p class="muted" style="font-size: .85rem">選擇公司的產業後，側欄會出現該產業的功能。切換模組不會刪除資料，切回來即可繼續使用。</p>
      <table>
        <tbody>
          <tr v-for="m in modules" :key="m.info.code">
            <td><strong>{{ m.info.name }}</strong></td><td class="muted">{{ m.info.description }}</td><td>v{{ m.info.version }}</td>
            <td>
              <span v-if="m.active" class="badge">使用中</span>
              <button v-else class="btn ghost sm" @click="activate(m.info.code)">切換到此模組</button>
            </td>
          </tr>
        </tbody>
      </table>
    </div>

    <div class="card" style="margin-top: 1.25rem">
      <strong>備份與還原</strong>
      <p class="muted" style="font-size: .85rem">備份會下載一個完整的資料庫檔。還原時會先檢查檔案，重新啟動程式後才換上，目前的資料會另存一份不會被覆蓋。</p>
      <div class="row">
        <a class="btn" href="/api/backup" style="text-decoration: none">下載備份</a>
        <label class="btn ghost">選擇備份檔還原<input type="file" accept=".db" style="display: none" @change="restore"></label>
      </div>
      <p v-if="restoreMsg" class="ok">{{ restoreMsg }}</p>
    </div>

    <div class="card" style="margin-top: 1.25rem">
      <strong>分析維度</strong>
      <p class="muted" style="font-size: .85rem">例如部門、專案、門市、成本中心。分錄可以標上維度，報表能依維度篩選。</p>
      <div class="row">
        <input v-model="newType.code" placeholder="代碼，例如 dept" style="width: 140px">
        <input v-model="newType.name" placeholder="名稱，例如 部門">
        <button class="btn ghost" :disabled="!newType.code || !newType.name" @click="addType">新增維度</button>
      </div>
      <div class="row" style="margin-top: .5rem">
        <select v-model="newValue.type"><option value="">選擇維度</option><option v-for="t in dimTypes" :key="t.code" :value="t.code">{{ t.name }}</option></select>
        <input v-model="newValue.code" placeholder="值代碼，例如 SALES" style="width: 140px">
        <input v-model="newValue.name" placeholder="值名稱，例如 業務部">
        <button class="btn ghost" :disabled="!newValue.type || !newValue.code || !newValue.name" @click="addValue">新增值</button>
      </div>
      <table style="margin-top: .75rem">
        <thead><tr><th>維度</th><th>值</th></tr></thead>
        <tbody>
          <tr v-for="t in dimTypes" :key="t.code">
            <td>{{ t.name }}（{{ t.code }}）</td>
            <td><span v-for="v in dimValues.filter(v => v.type_code === t.code)" :key="v.code" class="badge" style="margin-right: .3rem">{{ v.code }} {{ v.name }}</span></td>
          </tr>
          <tr v-if="!dimTypes.length"><td colspan="2" class="muted">尚未設定維度</td></tr>
        </tbody>
      </table>
    </div>

    <div class="card" style="margin-top: 1.25rem">
      <strong>自訂欄位</strong>
      <div class="row" style="margin-top: .75rem">
        <select v-model="newField.entity"><option v-for="(l, k) in entityLabel" :key="k" :value="k">{{ l }}</option></select>
        <input v-model="newField.key" placeholder="欄位代碼（英文小寫）" style="width: 170px">
        <input v-model="newField.label" placeholder="顯示名稱">
        <select v-model="newField.field_type">
          <option value="text">文字</option><option value="number">數字</option><option value="date">日期</option><option value="bool">是否</option><option value="select">選單</option>
        </select>
        <input v-if="newField.field_type === 'select'" v-model="newField.options" placeholder="選項，用逗號分隔">
        <label><input v-model="newField.required" type="checkbox"> 必填</label>
        <button class="btn ghost" :disabled="!newField.key || !newField.label" @click="addField">新增欄位</button>
      </div>
      <table style="margin-top: .75rem">
        <thead><tr><th>用於</th><th>代碼</th><th>名稱</th><th>型別</th><th>必填</th><th>選項</th></tr></thead>
        <tbody>
          <tr v-for="f in fields" :key="f.id">
            <td>{{ entityLabel[f.entity] }}</td><td>{{ f.key }}</td><td>{{ f.label }}</td><td>{{ f.field_type }}</td><td>{{ f.required ? '✓' : '' }}</td><td>{{ f.options.join('、') }}</td>
          </tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
