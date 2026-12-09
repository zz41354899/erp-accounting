<script setup lang="ts">
const main = [
  { to: '/', label: '總覽', icon: 'dashboard' },
  { to: '/journal', label: '傳票', icon: 'journal' },
  { to: '/arap', label: '應收應付', icon: 'arap' },
]
const ledger = [
  { to: '/accounts', label: '會計科目', icon: 'accounts' },
  { to: '/reports', label: '報表', icon: 'reports' },
  { to: '/periods', label: '期間與關帳', icon: 'periods' },
]
const system = [
  { to: '/setup', label: '開帳精靈', icon: 'sparkle' },
  { to: '/audit', label: '稽核紀錄', icon: 'audit' },
  { to: '/settings', label: '設定', icon: 'settings' },
]
const company = useState('company-name', () => '')
const { active, refreshModules } = useModules()
onMounted(async () => {
  refreshModules()
  try { company.value = (await api<{ name: string }>('/company')).name } catch { /* ignore */ }
})
</script>

<template>
  <div class="shell">
    <aside class="sidebar">
      <NuxtLink to="/" class="brand">
        <BrandMark :size="34" />
        <div>
          <div class="brand-name">衡帳</div>
          <div class="brand-sub">HENG LEDGER</div>
        </div>
      </NuxtLink>

      <nav>
        <NuxtLink v-for="n in main" :key="n.to" :to="n.to" class="nav-item" exact-active-class="active">
          <AppIcon :name="n.icon" /><span>{{ n.label }}</span>
        </NuxtLink>
        <template v-if="active">
          <div class="group">{{ active.info.name }}</div>
          <NuxtLink v-for="n in active.menu" :key="n.path" :to="n.path" class="nav-item" exact-active-class="active">
            <AppIcon :name="n.icon" /><span>{{ n.label }}</span>
          </NuxtLink>
        </template>
        <div class="group">總帳</div>
        <NuxtLink v-for="n in ledger" :key="n.to" :to="n.to" class="nav-item" exact-active-class="active">
          <AppIcon :name="n.icon" /><span>{{ n.label }}</span>
        </NuxtLink>
        <div class="group">系統</div>
        <NuxtLink v-for="n in system" :key="n.to" :to="n.to" class="nav-item" exact-active-class="active">
          <AppIcon :name="n.icon" /><span>{{ n.label }}</span>
        </NuxtLink>
      </nav>

      <BookSwitcher />
    </aside>
    <main class="content">
      <div class="content-inner"><slot /></div>
    </main>
  </div>
</template>

<style scoped>
.shell { display: flex; min-height: 100vh; }
.sidebar {
  width: 248px; flex-shrink: 0; position: sticky; top: 0; height: 100vh; display: flex; flex-direction: column;
  padding: 1.1rem .8rem 1rem; color: var(--sidebar-fg);
  background: radial-gradient(120% 60% at 0% 0%, rgba(99, 102, 241, .18), transparent 60%), var(--sidebar-bg);
  border-right: 1px solid rgba(255, 255, 255, .04); overflow-y: auto;
}
.brand { display: flex; align-items: center; gap: .7rem; padding: .25rem .55rem 1.3rem; text-decoration: none; }
.brand-name { color: #fff; font-weight: 700; font-size: 1.15rem; letter-spacing: .12em; line-height: 1.1; }
.brand-sub { color: #818cf8; font-size: .62rem; font-weight: 600; letter-spacing: .22em; margin-top: .2rem; }
nav { display: flex; flex-direction: column; gap: 2px; flex: 1; }
.nav-item {
  position: relative; color: var(--sidebar-fg); text-decoration: none; padding: .55rem .7rem; border-radius: 9px;
  display: flex; gap: .7rem; align-items: center; font-size: .92rem; transition: background .15s, color .15s;
}
.nav-item :deep(.app-icon) { color: #7c86a2; transition: color .15s; flex-shrink: 0; }
.nav-item:hover { background: rgba(255, 255, 255, .05); color: #fff; }
.nav-item:hover :deep(.app-icon) { color: #c7d2fe; }
.nav-item.active { background: linear-gradient(90deg, rgba(99, 102, 241, .28), rgba(99, 102, 241, .1)); color: #fff; font-weight: 500; }
.nav-item.active :deep(.app-icon) { color: #a5b4fc; }
.nav-item.active::before { content: ''; position: absolute; left: -.8rem; top: 22%; bottom: 22%; width: 3px; border-radius: 0 3px 3px 0; background: #818cf8; }
.group { font-size: .68rem; font-weight: 600; color: #5b6582; padding: 1.1rem .7rem .4rem; letter-spacing: .14em; }
.content { flex: 1; min-width: 0; }
.content-inner { padding: 2rem 2.5rem 3rem; max-width: 1240px; }
</style>
