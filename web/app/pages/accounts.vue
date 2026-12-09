<script setup lang="ts">
const accounts = ref<Account[]>([])
const error = ref('')
const kindLabel: Record<string, string> = { asset: '資產', liability: '負債', equity: '權益', revenue: '收入', expense: '費用' }
onMounted(async () => {
  try { accounts.value = await api<Account[]>('/accounts') } catch (e) { error.value = (e as Error).message }
})
</script>

<template>
  <div>
    <h1>會計科目</h1>
    <p v-if="error" class="error">{{ error }}</p>
    <div class="card">
      <table>
        <thead><tr><th>代碼</th><th>名稱</th><th>類別</th><th>可記帳</th></tr></thead>
        <tbody>
          <tr v-for="a in accounts" :key="a.id">
            <td>{{ a.code }}</td>
            <td :style="{ paddingLeft: `${0.75 + (a.code.length - 1) * 0.6}rem`, fontWeight: a.is_postable ? 400 : 600 }">{{ a.name }}</td>
            <td>{{ kindLabel[a.kind] }}</td>
            <td>{{ a.is_postable ? '✓' : '' }}</td>
          </tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
