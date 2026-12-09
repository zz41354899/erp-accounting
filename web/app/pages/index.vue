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
const { active } = useModules()
const postable = computed(() => accounts.value.filter(a => a.is_postable).length)
const latest = computed(() => entries.value[0]?.entry_date ?? '—')
const openPeriods = computed(() => periods.value.filter(p => p.status === 'open').length)
const quick = [
  { to: '/reports', label: '財務報表', sub: '試算表、資產負債表、損益表', icon: 'reports' },
  { to: '/arap', label: '應收應付', sub: '帳款、收付款與帳齡', icon: 'arap' },
  { to: '/periods', label: '月結關帳', sub: '鎖定期間，報表不再變動', icon: 'periods' },
]
</script>

<template>
  <div>
    <PageHeader title="總覽" subtitle="公司帳務一覽" icon="dashboard">
      <NuxtLink to="/journal" class="btn"><AppIcon name="journal" :size="16" />新增傳票</NuxtLink>
    </PageHeader>
    <p v-if="error" class="error">{{ error }}</p>

    <div v-if="!entries.length" class="hero">
      <div class="hero-icon"><AppIcon name="sparkle" :size="22" /></div>
      <div style="flex: 1">
        <strong>開始使用衡帳</strong>
        <p>要記公司的真帳，請用「開帳精靈」設定公司、匯入客戶廠商與商品，再搬入舊帳的期末餘額。想先試用，可以載入「示範貿易有限公司」2025 年的範例帳（45 張傳票）。</p>
      </div>
      <NuxtLink to="/setup" class="btn">開帳精靈</NuxtLink>
      <button class="btn ghost" :disabled="loadingSample" @click="loadSample">載入範例帳</button>
    </div>

    <div class="grid grid-4">
      <div class="card stat">
        <div class="stat-icon" style="background: #eef2ff; color: #4f46e5"><AppIcon name="accounts" :size="20" /></div>
        <div><div class="label">明細科目</div><div class="value">{{ postable }}</div></div>
      </div>
      <div class="card stat">
        <div class="stat-icon" style="background: #ecfdf5; color: #059669"><AppIcon name="journal" :size="20" /></div>
        <div><div class="label">最近傳票日期</div><div class="value" style="font-size: 1.15rem; margin-top: .45rem">{{ latest }}</div></div>
      </div>
      <div class="card stat">
        <div class="stat-icon" style="background: #fff7ed; color: #ea580c"><AppIcon name="calendar" :size="20" /></div>
        <div><div class="label">開放中的期間</div><div class="value">{{ openPeriods }}</div></div>
      </div>
      <NuxtLink to="/settings" class="card stat stat-link">
        <div class="stat-icon" style="background: #f5f3ff; color: #7c3aed"><AppIcon name="layers" :size="20" /></div>
        <div><div class="label">產業模組</div><div class="value" style="font-size: 1.15rem; margin-top: .45rem">{{ active?.info.name ?? '未選擇' }}</div></div>
      </NuxtLink>
    </div>

    <div class="quick">
      <NuxtLink v-for="q in quick" :key="q.to" :to="q.to" class="quick-item">
        <AppIcon :name="q.icon" :size="18" />
        <div><div class="q-title">{{ q.label }}</div><div class="q-sub">{{ q.sub }}</div></div>
        <AppIcon name="arrow" :size="16" class="q-arrow" />
      </NuxtLink>
    </div>

    <div class="card">
      <div class="row" style="justify-content: space-between; margin-bottom: .85rem">
        <strong>最近傳票</strong>
        <NuxtLink to="/journal" class="btn ghost sm">全部傳票</NuxtLink>
      </div>
      <table>
        <thead><tr><th>傳票號碼</th><th>日期</th><th>摘要</th><th>來源</th><th class="num">金額</th></tr></thead>
        <tbody>
          <tr v-for="e in entries" :key="e.id">
            <td><strong>{{ e.entry_no }}</strong></td><td>{{ e.entry_date }}</td><td>{{ e.description }}</td>
            <td><span class="badge">{{ e.source }}</span></td><td class="num">{{ formatMoney(e.amount) }}</td>
          </tr>
          <tr v-if="!entries.length"><td colspan="5" class="muted" style="text-align: center; padding: 2rem">尚無傳票</td></tr>
        </tbody>
      </table>
    </div>
  </div>
</template>

<style scoped>
.hero {
  display: flex; gap: 1rem; align-items: center; padding: 1.2rem 1.4rem; margin-bottom: 1.1rem; border-radius: var(--radius);
  background: linear-gradient(120deg, #eef2ff, #f5f3ff 60%, #fdf4ff); border: 1px solid #e0e7ff;
}
.hero p { margin: .25rem 0 0; color: var(--text-2); font-size: .88rem; }
.hero-icon { width: 44px; height: 44px; border-radius: 12px; display: grid; place-items: center; background: #fff; color: var(--primary); box-shadow: var(--shadow); flex-shrink: 0; }
.stat-link { text-decoration: none; color: inherit; transition: border-color .15s, box-shadow .15s; }
.stat-link:hover { border-color: #c7d2fe; box-shadow: var(--shadow-lg); }
.quick { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: .75rem; margin: 1.1rem 0; }
.quick-item {
  display: flex; align-items: center; gap: .8rem; padding: .85rem 1rem; border-radius: 12px; text-decoration: none;
  background: #fff; border: 1px solid var(--border); color: var(--primary); transition: border-color .15s, box-shadow .15s;
}
.quick-item:hover { border-color: #c7d2fe; box-shadow: var(--shadow-lg); }
.quick-item > div { flex: 1; }
.q-title { color: var(--text); font-weight: 500; font-size: .9rem; }
.q-sub { color: var(--muted); font-size: .78rem; }
.q-arrow { color: #a5b4fc; }
</style>
