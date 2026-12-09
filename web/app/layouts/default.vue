<script setup lang="ts">
const nav = [
  { to: '/', label: '總覽', icon: '◧' },
  { to: '/journal', label: '傳票', icon: '✎' },
  { to: '/arap', label: '應收應付', icon: '⇆' },
  { to: '/accounts', label: '會計科目', icon: '☰' },
  { to: '/reports', label: '報表', icon: '⚖' },
  { to: '/periods', label: '期間與關帳', icon: '🔒' },
  { to: '/audit', label: '稽核紀錄', icon: '⌕' },
  { to: '/settings', label: '設定', icon: '⚙' },
]
const company = ref('')
const { active, refreshModules } = useModules()
onMounted(async () => {
  refreshModules()
  try { company.value = (await api<{ name: string }>('/company')).name } catch { /* ignore */ }
})
</script>

<template>
  <div class="shell">
    <aside class="sidebar">
      <div class="brand">會計 ERP <span class="ver">M3</span><div class="company">{{ company }}</div></div>
      <nav>
        <NuxtLink v-for="n in nav.slice(0, 3)" :key="n.to" :to="n.to" class="nav-item" exact-active-class="active">
          <span class="icon">{{ n.icon }}</span>{{ n.label }}
        </NuxtLink>
        <template v-if="active">
          <div class="group">{{ active.info.name }}</div>
          <NuxtLink v-for="n in active.menu" :key="n.path" :to="n.path" class="nav-item" exact-active-class="active">
            <span class="icon">{{ n.icon }}</span>{{ n.label }}
          </NuxtLink>
          <div class="group">會計</div>
        </template>
        <NuxtLink v-for="n in nav.slice(3)" :key="n.to" :to="n.to" class="nav-item" exact-active-class="active">
          <span class="icon">{{ n.icon }}</span>{{ n.label }}
        </NuxtLink>
      </nav>
      <div class="foot">本機模式 · 127.0.0.1</div>
    </aside>
    <main class="content">
      <slot />
    </main>
  </div>
</template>

<style scoped>
.shell { display: flex; min-height: 100vh; }
.sidebar { width: 232px; background: var(--sidebar-bg); color: var(--sidebar-fg); display: flex; flex-direction: column; padding: 1.25rem .75rem; position: sticky; top: 0; height: 100vh; }
.brand { color: #fff; font-weight: 700; font-size: 1.1rem; padding: 0 .75rem 1.25rem; }
.ver { font-size: .7rem; background: var(--primary); padding: .1rem .4rem; border-radius: 6px; margin-left: .3rem; vertical-align: middle; }
nav { display: flex; flex-direction: column; gap: .2rem; flex: 1; }
.nav-item { color: var(--sidebar-fg); text-decoration: none; padding: .6rem .75rem; border-radius: 8px; display: flex; gap: .6rem; align-items: center; }
.nav-item:hover { background: var(--sidebar-active); color: #fff; }
.nav-item.active { background: var(--primary); color: #fff; }
.icon { width: 1.2rem; text-align: center; }
.group { font-size: .72rem; color: #64748b; padding: .9rem .75rem .3rem; letter-spacing: .05em; }
.company { font-size: .8rem; font-weight: 400; color: #94a3b8; margin-top: .3rem; }
.foot { font-size: .75rem; color: #64748b; padding: 0 .75rem; }
.content { flex: 1; padding: 2rem 2.5rem; max-width: 1200px; }
</style>
