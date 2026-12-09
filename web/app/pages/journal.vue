<script setup lang="ts">
interface Line { account_code: string; debit: string; credit: string; memo: string; dimensions: Record<string, string> }

const accounts = ref<Account[]>([])
const entries = ref<EntrySummary[]>([])
const dimTypes = ref<DimensionType[]>([])
const dimValues = ref<DimensionValue[]>([])
const fieldDefs = ref<FieldDef[]>([])
const error = ref('')
const message = ref('')
const statusFilter = ref<'' | 'draft' | 'posted'>('')
const editingId = ref<number | null>(null)
const selected = ref<EntryDetail | null>(null)
const reverseDate = ref(today())

const blank = (): Line => ({ account_code: '', debit: '', credit: '', memo: '', dimensions: {} })
const form = reactive({ date: today(), description: '', extra: {} as Record<string, unknown>, lines: [blank(), blank()] as Line[] })

const postable = computed(() => accounts.value.filter(a => a.is_postable))
const totalDebit = computed(() => form.lines.reduce((s, l) => s + toMinor(l.debit || 0), 0))
const totalCredit = computed(() => form.lines.reduce((s, l) => s + toMinor(l.credit || 0), 0))
const balanced = computed(() => totalDebit.value > 0 && totalDebit.value === totalCredit.value)
const entryFields = computed(() => fieldDefs.value.filter(f => f.entity === 'journal_entry'))

async function load() {
  const q = statusFilter.value ? `?status=${statusFilter.value}` : ''
  ;[accounts.value, entries.value, dimTypes.value, dimValues.value, fieldDefs.value] = await Promise.all([
    api<Account[]>('/accounts'), api<EntrySummary[]>(`/entries${q}`), api<DimensionType[]>('/dimensions'),
    api<DimensionValue[]>('/dimensions/_all/values'), api<FieldDef[]>('/custom-fields'),
  ])
}

function payload() {
  return {
    date: form.date, description: form.description, source: 'manual', extra: form.extra,
    lines: form.lines.filter(l => l.account_code).map(l => ({
      account_code: l.account_code, debit: toMinor(l.debit || 0), credit: toMinor(l.credit || 0),
      memo: l.memo || null, dimensions: Object.fromEntries(Object.entries(l.dimensions).filter(([, v]) => v)),
    })),
  }
}

function reset() {
  editingId.value = null
  Object.assign(form, { date: today(), description: '', extra: {}, lines: [blank(), blank()] })
}

async function run(fn: () => Promise<string>) {
  error.value = ''; message.value = ''
  try { message.value = await fn(); await load() } catch (e) { error.value = (e as Error).message }
}

const postNow = () => run(async () => {
  let no: string
  if (editingId.value) {
    await api(`/entries/${editingId.value}`, { method: 'PUT', body: payload() })
    no = (await api<{ entry_no: string }>(`/entries/${editingId.value}/post`, { method: 'POST' })).entry_no
  } else {
    no = (await api<{ entry_no: string }>('/entries', { method: 'POST', body: payload() })).entry_no
  }
  reset()
  return `已過帳：${no}`
})

const saveDraft = () => run(async () => {
  if (editingId.value) await api(`/entries/${editingId.value}`, { method: 'PUT', body: payload() })
  else editingId.value = (await api<{ id: number }>('/entries/drafts', { method: 'POST', body: payload() })).id
  return '草稿已儲存'
})

async function open(e: EntrySummary) {
  selected.value = await api<EntryDetail>(`/entries/${e.id}`)
  if (e.status === 'draft') {
    const d = selected.value
    editingId.value = d.id
    Object.assign(form, {
      date: d.entry_date, description: d.description, extra: { ...d.extra },
      lines: d.lines.map(l => ({
        account_code: l.account_code, debit: l.debit ? String(l.debit / MINOR_UNIT_SCALE) : '',
        credit: l.credit ? String(l.credit / MINOR_UNIT_SCALE) : '', memo: l.memo ?? '', dimensions: { ...l.dimensions },
      })),
    })
    selected.value = null
  }
}

const deleteDraft = () => run(async () => {
  await api(`/entries/${editingId.value}`, { method: 'DELETE' }); reset(); return '草稿已刪除'
})

const reverse = () => run(async () => {
  const r = await api<{ entry_no: string }>(`/entries/${selected.value!.id}/reverse`, { method: 'POST', body: { date: reverseDate.value } })
  selected.value = null
  return `已開立沖銷傳票：${r.entry_no}`
})

watch(statusFilter, () => load())
onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <PageHeader title="傳票" subtitle="輸入、過帳與沖銷傳票，借貸不平衡無法過帳" icon="journal" />
    <div class="card">
      <div class="row" style="justify-content: space-between">
        <strong>{{ editingId ? `編輯草稿 #${editingId}` : '新增傳票' }}</strong>
        <button v-if="editingId" class="btn ghost" @click="reset">取消編輯</button>
      </div>
      <div class="row" style="margin: .75rem 0">
        <input v-model="form.date" type="date">
        <input v-model="form.description" placeholder="摘要" style="flex: 1">
      </div>
      <CustomFieldsInput v-model="form.extra" :defs="entryFields" />
      <table>
        <thead>
          <tr><th>科目</th><th v-for="t in dimTypes" :key="t.code">{{ t.name }}</th><th>備註</th><th class="num">借方</th><th class="num">貸方</th><th /></tr>
        </thead>
        <tbody>
          <tr v-for="(l, i) in form.lines" :key="i">
            <td>
              <select v-model="l.account_code" style="width: 100%; min-width: 180px">
                <option value="">選擇科目</option>
                <option v-for="a in postable" :key="a.code" :value="a.code">{{ a.code }} {{ a.name }}</option>
              </select>
            </td>
            <td v-for="t in dimTypes" :key="t.code">
              <select v-model="l.dimensions[t.code]">
                <option value="" />
                <option v-for="v in dimValues.filter(v => v.type_code === t.code && v.is_active)" :key="v.code" :value="v.code">{{ v.name }}</option>
              </select>
            </td>
            <td><input v-model="l.memo" style="width: 100%"></td>
            <td class="num"><input v-model="l.debit" type="number" min="0" step="0.01" :disabled="!!l.credit" style="width: 120px"></td>
            <td class="num"><input v-model="l.credit" type="number" min="0" step="0.01" :disabled="!!l.debit" style="width: 120px"></td>
            <td><button v-if="form.lines.length > 2" class="btn ghost" @click="form.lines.splice(i, 1)">刪除</button></td>
          </tr>
          <tr>
            <td :colspan="2 + dimTypes.length"><button class="btn ghost" @click="form.lines.push(blank())">＋ 新增一行</button></td>
            <td class="num"><strong>{{ formatMoney(totalDebit) }}</strong></td>
            <td class="num"><strong>{{ formatMoney(totalCredit) }}</strong></td>
            <td />
          </tr>
        </tbody>
      </table>
      <div class="row" style="margin-top: .75rem">
        <button class="btn" :disabled="!balanced || !form.description" @click="postNow">過帳</button>
        <button class="btn ghost" :disabled="!form.description" @click="saveDraft">存成草稿</button>
        <button v-if="editingId" class="btn ghost" @click="deleteDraft">刪除草稿</button>
        <span v-if="!balanced" class="muted">借貸需平衡才能過帳（草稿可以先存）</span>
      </div>
      <p v-if="error" class="error">{{ error }}</p>
      <p v-if="message" class="ok">{{ message }}</p>
    </div>

    <div v-if="selected" class="card" style="margin-top: 1.25rem; border-color: var(--primary)">
      <div class="row" style="justify-content: space-between">
        <strong>{{ selected.entry_no }}　{{ selected.entry_date }}　{{ selected.description }}</strong>
        <button class="btn ghost" @click="selected = null">關閉</button>
      </div>
      <p class="muted" style="font-size: .85rem">
        來源 {{ selected.source }} · 過帳於 {{ selected.posted_at }}
        <template v-if="selected.reverses_id"> · 沖銷傳票 #{{ selected.reverses_id }}</template>
        <template v-if="selected.reversed_by"> · 已被 #{{ selected.reversed_by }} 沖銷</template>
      </p>
      <table>
        <thead><tr><th>#</th><th>科目</th><th>維度</th><th>備註</th><th class="num">借方</th><th class="num">貸方</th></tr></thead>
        <tbody>
          <tr v-for="l in selected.lines" :key="l.line_no">
            <td>{{ l.line_no }}</td><td>{{ l.account_code }} {{ l.account_name }}</td>
            <td><span v-for="(v, k) in l.dimensions" :key="k" class="badge" style="margin-right: .25rem">{{ k }}:{{ v }}</span></td>
            <td>{{ l.memo }}</td>
            <td class="num">{{ l.debit ? formatMoney(l.debit) : '' }}</td><td class="num">{{ l.credit ? formatMoney(l.credit) : '' }}</td>
          </tr>
        </tbody>
      </table>
      <div v-if="!selected.reverses_id && !selected.reversed_by" class="row" style="margin-top: .75rem">
        <span>沖銷日期</span><input v-model="reverseDate" type="date">
        <button class="btn" @click="reverse">開立沖銷傳票</button>
        <span class="muted">已過帳傳票不能修改，更正請沖銷後重開。</span>
      </div>
    </div>

    <div class="card" style="margin-top: 1.25rem">
      <div class="row" style="justify-content: space-between">
        <strong>傳票清單</strong>
        <select v-model="statusFilter"><option value="">全部</option><option value="posted">已過帳</option><option value="draft">草稿</option></select>
      </div>
      <table style="margin-top: .5rem">
        <thead><tr><th>傳票號碼</th><th>日期</th><th>摘要</th><th>來源</th><th>狀態</th><th class="num">金額</th></tr></thead>
        <tbody>
          <tr v-for="e in entries" :key="e.id" class="clickable" @click="open(e)">
            <td>{{ e.entry_no ?? `草稿 #${e.id}` }}</td><td>{{ e.entry_date }}</td><td>{{ e.description }}</td>
            <td><span class="badge">{{ e.source }}</span></td>
            <td>
              <span v-if="e.status === 'draft'" class="badge closed">草稿</span>
              <span v-else-if="e.reversed_by" class="badge closed">已沖銷</span>
              <span v-else-if="e.reverses_id" class="badge">沖銷</span>
              <span v-else class="badge">已過帳</span>
            </td>
            <td class="num">{{ formatMoney(e.amount) }}</td>
          </tr>
          <tr v-if="!entries.length"><td colspan="6" class="muted">尚無傳票</td></tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
