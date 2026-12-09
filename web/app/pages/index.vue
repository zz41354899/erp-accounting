<script setup lang="ts">
const accounts = ref<Account[]>([])
const entries = ref<EntrySummary[]>([])
const periods = ref<Period[]>([])
const error = ref('')

onMounted(async () => {
  try {
    ;[accounts.value, entries.value, periods.value] = await Promise.all([
      api<Account[]>('/accounts'),
      api<EntrySummary[]>('/entries?limit=10'),
      api<Period[]>('/periods'),
    ])
  } catch (e) {
    error.value = (e as Error).message
  }
})

const loadingSample = ref(false)
async function loadSample() {
  loadingSample.value = true; error.value = ''
  try { await api('/sample/load', { method: 'POST' }); location.reload() } catch (e) { error.value = (e as Error).message }
  loadingSample.value = false
}
const openPeriods = computed(() => periods.value.filter(p => p.status === 'open').length)
</script>

<template>
  <div>
    <h1>總覽</h1>
    <p v-if="error" class="error">{{ error }}</p>
    <div v-if="!entries.length" class="card" style="margin-bottom: 1.25rem; border-color: var(--primary)">
      <strong>想先試用看看？</strong>
      <p class="muted">可以載入「示範貿易有限公司」2025 年全年的範例帳（45 張傳票，含銷貨、進貨、退貨、沖銷、折舊），用來看報表和練習關帳。只有在還沒有任何傳票時才能載入。</p>
      <button class="btn" :disabled="loadingSample" @click="loadSample">載入範例帳</button>
    </div>
    <div class="grid grid-4">
      <div class="card stat"><div class="label">明細科目</div><div class="value">{{ accounts.filter(a => a.is_postable).length }}</div></div>
      <div class="card stat"><div class="label">最近傳票</div><div class="value">{{ entries.length }}</div></div>
      <div class="card stat"><div class="label">開放期間</div><div class="value">{{ openPeriods }}</div></div>
      <div class="card stat"><div class="label">報表</div><div class="value"><NuxtLink to="/reports" style="font-size: 1rem">查看報表 →</NuxtLink></div></div>
    </div>
    <div class="card" style="margin-top: 1.25rem">
      <div class="row" style="justify-content: space-between; margin-bottom: .75rem">
        <strong>最近傳票</strong>
        <NuxtLink to="/journal" class="btn ghost">全部傳票</NuxtLink>
      </div>
      <table>
        <thead><tr><th>傳票號碼</th><th>日期</th><th>摘要</th><th>來源</th><th class="num">金額</th></tr></thead>
        <tbody>
          <tr v-for="e in entries" :key="e.id">
            <td>{{ e.entry_no }}</td><td>{{ e.entry_date }}</td><td>{{ e.description }}</td>
            <td><span class="badge">{{ e.source }}</span></td><td class="num">{{ formatMoney(e.amount) }}</td>
          </tr>
          <tr v-if="!entries.length"><td colspan="5" class="muted">尚無傳票</td></tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
