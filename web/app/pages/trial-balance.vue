<script setup lang="ts">
const period = ref(new Date().toISOString().slice(0, 7))
const rows = ref<TrialBalanceRow[]>([])
const error = ref('')
const totals = computed(() => rows.value.reduce((t, r) => ({ d: t.d + r.debit, c: t.c + r.credit }), { d: 0, c: 0 }))

async function load() {
  error.value = ''
  try { rows.value = await api<TrialBalanceRow[]>(`/trial-balance?period=${encodeURIComponent(period.value)}`) }
  catch (e) { error.value = (e as Error).message }
}
onMounted(load)
watch(period, load)
</script>

<template>
  <div>
    <h1>試算表</h1>
    <div class="row" style="margin-bottom: 1rem">
      <label>截至期間 <input v-model="period" type="month"></label>
    </div>
    <p v-if="error" class="error">{{ error }}</p>
    <div class="card">
      <table>
        <thead><tr><th>代碼</th><th>科目</th><th class="num">借方合計</th><th class="num">貸方合計</th><th class="num">餘額</th></tr></thead>
        <tbody>
          <tr v-for="r in rows" :key="r.code">
            <td>{{ r.code }}</td><td>{{ r.name }}</td>
            <td class="num">{{ formatMoney(r.debit) }}</td><td class="num">{{ formatMoney(r.credit) }}</td>
            <td class="num">{{ formatMoney(r.debit - r.credit) }}</td>
          </tr>
          <tr>
            <td colspan="2"><strong>合計</strong></td>
            <td class="num"><strong>{{ formatMoney(totals.d) }}</strong></td>
            <td class="num"><strong>{{ formatMoney(totals.c) }}</strong></td>
            <td class="num"><span :class="totals.d === totals.c ? 'ok' : 'error'">{{ totals.d === totals.c ? '平衡' : '不平衡' }}</span></td>
          </tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
