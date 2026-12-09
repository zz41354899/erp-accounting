<script setup lang="ts">
const periods = ref<Period[]>([])
const error = ref('')
const confirming = ref<string | null>(null)

async function load() {
  try { periods.value = await api<Period[]>('/periods') } catch (e) { error.value = (e as Error).message }
}
async function close(p: string) {
  error.value = ''
  try { await api(`/periods/${p}/close`, { method: 'POST' }); confirming.value = null; await load() }
  catch (e) { error.value = (e as Error).message }
}
onMounted(load)
</script>

<template>
  <div>
    <h1>期間與關帳</h1>
    <p class="muted">關帳後該月份完全鎖定，不能新增、修改或重新開啟，並寫入期末餘額快照。</p>
    <p v-if="error" class="error">{{ error }}</p>
    <div class="card">
      <table>
        <thead><tr><th>期間</th><th>狀態</th><th>關帳時間</th><th /></tr></thead>
        <tbody>
          <tr v-for="p in periods" :key="p.period">
            <td>{{ p.period }}</td>
            <td><span class="badge" :class="{ closed: p.status === 'closed' }">{{ p.status === 'closed' ? '已關帳' : '開放中' }}</span></td>
            <td>{{ p.closed_at ?? '' }}</td>
            <td>
              <template v-if="p.status === 'open'">
                <button v-if="confirming !== p.period" class="btn ghost" @click="confirming = p.period">關帳</button>
                <span v-else class="row">
                  <span class="error">確定關帳？無法復原</span>
                  <button class="btn" @click="close(p.period)">確定</button>
                  <button class="btn ghost" @click="confirming = null">取消</button>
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
