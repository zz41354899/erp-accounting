<script setup lang="ts">
interface Line { account_code: string; debit: string; credit: string }

const accounts = ref<Account[]>([])
const entries = ref<EntrySummary[]>([])
const error = ref('')
const message = ref('')
const today = new Date().toISOString().slice(0, 10)
const form = reactive({ date: today, description: '', lines: [blank(), blank()] as Line[] })

function blank(): Line { return { account_code: '', debit: '', credit: '' } }

const postable = computed(() => accounts.value.filter(a => a.is_postable))
const totalDebit = computed(() => form.lines.reduce((s, l) => s + toMinor(l.debit || 0), 0))
const totalCredit = computed(() => form.lines.reduce((s, l) => s + toMinor(l.credit || 0), 0))
const balanced = computed(() => totalDebit.value > 0 && totalDebit.value === totalCredit.value)

async function load() {
  ;[accounts.value, entries.value] = await Promise.all([api<Account[]>('/accounts'), api<EntrySummary[]>('/entries?limit=100')])
}

async function submit() {
  error.value = ''; message.value = ''
  try {
    const res = await api<{ entry_no: string }>('/entries', {
      method: 'POST',
      body: {
        date: form.date,
        description: form.description,
        source: 'manual',
        lines: form.lines.filter(l => l.account_code).map(l => ({
          account_code: l.account_code, debit: toMinor(l.debit || 0), credit: toMinor(l.credit || 0), memo: null,
        })),
      },
    })
    message.value = `已過帳：${res.entry_no}`
    form.description = ''; form.lines = [blank(), blank()]
    await load()
  } catch (e) { error.value = (e as Error).message }
}

onMounted(() => load().catch(e => (error.value = e.message)))
</script>

<template>
  <div>
    <h1>傳票</h1>
    <div class="card">
      <strong>新增傳票</strong>
      <div class="row" style="margin: .75rem 0">
        <input v-model="form.date" type="date">
        <input v-model="form.description" placeholder="摘要" style="flex: 1">
      </div>
      <table>
        <thead><tr><th>科目</th><th class="num">借方</th><th class="num">貸方</th><th /></tr></thead>
        <tbody>
          <tr v-for="(l, i) in form.lines" :key="i">
            <td>
              <select v-model="l.account_code" style="width: 100%">
                <option value="">選擇科目</option>
                <option v-for="a in postable" :key="a.code" :value="a.code">{{ a.code }} {{ a.name }}</option>
              </select>
            </td>
            <td class="num"><input v-model="l.debit" type="number" min="0" step="0.01" :disabled="!!l.credit"></td>
            <td class="num"><input v-model="l.credit" type="number" min="0" step="0.01" :disabled="!!l.debit"></td>
            <td><button v-if="form.lines.length > 2" class="btn ghost" @click="form.lines.splice(i, 1)">刪除</button></td>
          </tr>
          <tr>
            <td><button class="btn ghost" @click="form.lines.push(blank())">＋ 新增一行</button></td>
            <td class="num"><strong>{{ formatMoney(totalDebit) }}</strong></td>
            <td class="num"><strong>{{ formatMoney(totalCredit) }}</strong></td>
            <td />
          </tr>
        </tbody>
      </table>
      <div class="row" style="margin-top: .75rem">
        <button class="btn" :disabled="!balanced || !form.description" @click="submit">過帳</button>
        <span v-if="!balanced" class="muted">借貸需平衡才能過帳</span>
      </div>
      <p v-if="error" class="error">{{ error }}</p>
      <p v-if="message" class="ok">{{ message }}</p>
    </div>

    <div class="card" style="margin-top: 1.25rem">
      <strong>傳票清單</strong>
      <p class="muted" style="font-size: .85rem">已過帳傳票不能修改或刪除，更正請開沖銷傳票。</p>
      <table>
        <thead><tr><th>傳票號碼</th><th>日期</th><th>摘要</th><th>來源</th><th class="num">金額</th></tr></thead>
        <tbody>
          <tr v-for="e in entries" :key="e.id">
            <td>{{ e.entry_no }}</td><td>{{ e.entry_date }}</td><td>{{ e.description }}</td>
            <td><span class="badge">{{ e.source }}</span></td><td class="num">{{ formatMoney(e.amount) }}</td>
          </tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
