<script setup lang="ts">
interface AuditRow { id: number; at: string; action: string; entity: string | null; entity_id: number | null; detail: Record<string, unknown> }
const rows = ref<AuditRow[]>([])
const error = ref('')
const actionLabel: Record<string, string> = {
  'journal.post': '過帳', 'journal.reverse': '沖銷', 'period.close': '關帳', 'account.create': '新增科目', 'account.update': '修改科目',
  'chart.apply_template': '套用科目範本', 'settings.set': '修改設定', 'dimension.create_type': '新增維度', 'dimension.create_value': '新增維度值',
  'custom_field.create': '新增自訂欄位', 'document.create': '開立單據', 'document.settle': '收付款',
}
onMounted(async () => {
  try { rows.value = await api<AuditRow[]>('/audit-log?limit=500') } catch (e) { error.value = (e as Error).message }
})
</script>

<template>
  <div>
    <PageHeader title="稽核紀錄" subtitle="每一筆異動都留有紀錄，不能修改也不能刪除" icon="audit" />
    <p class="muted">所有異動都會自動記錄，紀錄本身不能修改或刪除。</p>
    <p v-if="error" class="error">{{ error }}</p>
    <div class="card">
      <table>
        <thead><tr><th>時間（UTC）</th><th>動作</th><th>對象</th><th>內容</th></tr></thead>
        <tbody>
          <tr v-for="r in rows" :key="r.id">
            <td style="white-space: nowrap">{{ r.at.replace('T', ' ').slice(0, 19) }}</td>
            <td>{{ actionLabel[r.action] ?? r.action }}</td>
            <td>{{ r.entity }}{{ r.entity_id ? ` #${r.entity_id}` : '' }}</td>
            <td><code style="font-size: .8rem">{{ JSON.stringify(r.detail) }}</code></td>
          </tr>
        </tbody>
      </table>
    </div>
  </div>
</template>
