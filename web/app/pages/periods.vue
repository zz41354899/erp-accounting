<script setup lang="ts">
const periods = ref<Period[]>([])
const error = ref('')
const message = ref('')
const confirming = ref<string | null>(null)
const closeYearValue = ref(new Date().getFullYear() - 1)
const confirmYear = ref(false)

async function load() {
  try { periods.value = await api<Period[]>('/periods') } catch (e) { error.value = (e as Error).message }
}
async function run(fn: () => Promise<string>) {
  error.value = ''; message.value = ''
  try { message.value = await fn(); confirming.value = null; confirmYear.value = false; await load() } catch (e) { error.value = (e as Error).message }
}
const close = (p: string) => run(async () => { await api(`/periods/${p}/close`, { method: 'POST' }); return `${p} 已關帳` })
const closeYear = () => run(async () => {
  const r = await api<{ entry_no: string }[]>(`/years/${closeYearValue.value}/close`, { method: 'POST' })
  return `${closeYearValue.value} 年度已結帳，產生結帳傳票 ${r.map(x => x.entry_no).join('、')}，12 月已關帳`
})
onMounted(load)
</script>

<template>
  <div>
    <PageHeader title="期間與關帳" subtitle="月結後帳務完全鎖定，報表數字不會再變動" icon="periods" />
    <p class="muted">關帳後該月份完全鎖定，不能新增、修改或重新開啟，並寫入期末餘額快照。必須依月份順序關帳。</p>
    <p v-if="error" class="error">{{ error }}</p>
    <p v-if="message" class="ok">{{ message }}</p>

    <div class="card" style="margin-bottom: 1.25rem">
      <strong>年度結帳</strong>
      <p class="muted" style="font-size: .85rem">把全年收入、費用結轉到「本期損益」，再轉入「累積盈虧」，結帳傳票記在 12/31，完成後關閉 12 月。1 到 11 月需先關帳。</p>
      <div class="row">
        <input v-model.number="closeYearValue" type="number" style="width: 110px">
        <button v-if="!confirmYear" class="btn ghost" @click="confirmYear = true">年度結帳</button>
        <template v-else>
          <span class="error">確定結帳 {{ closeYearValue }} 年度？無法復原</span>
          <button class="btn" @click="closeYear">確定</button>
          <button class="btn ghost" @click="confirmYear = false">取消</button>
        </template>
      </div>
    </div>

    <div class="card">
      <table>
        <thead><tr><th>期間</th><th>狀態</th><th>關帳時間</th><th /></tr></thead>
        <tbody>
          <tr v-for="p in periods" :key="p.period">
            <td>{{ p.period }}</td>
            <td><span class="badge" :class="{ closed: p.status === 'closed' }">{{ p.status === 'closed' ? '已關帳' : '開放中' }}</span></td>
            <td>{{ p.closed_at?.replace('T', ' ').slice(0, 19) ?? '' }}</td>
            <td>
              <template v-if="p.status === 'open'">
                <button v-if="confirming !== p.period" class="btn ghost sm" @click="confirming = p.period">關帳</button>
                <span v-else class="row">
                  <span class="error">確定關帳？無法復原</span>
                  <button class="btn sm" @click="close(p.period)">確定</button>
                  <button class="btn ghost sm" @click="confirming = null">取消</button>
                </span>
              </template>
            </td>
          </tr>
          <tr v-if="!periods.length"><td colspan="4" class="muted">過帳第一張傳票後會自動建立期間</td></tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
