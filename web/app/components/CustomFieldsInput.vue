<script setup lang="ts">
const props = defineProps<{ defs: FieldDef[] }>()
const model = defineModel<Record<string, unknown>>({ required: true })
function set(key: string, v: unknown) {
  const next = { ...model.value }
  if (v === '' || v === null || v === undefined) delete next[key]
  else next[key] = v
  model.value = next
}
</script>

<template>
  <div v-if="props.defs.length" class="row" style="margin: .5rem 0">
    <label v-for="d in props.defs" :key="d.key" class="field">
      <span>{{ d.label }}<b v-if="d.required" class="error">*</b></span>
      <select v-if="d.field_type === 'select'" :value="model[d.key] ?? ''" @change="set(d.key, ($event.target as HTMLSelectElement).value)">
        <option value="" />
        <option v-for="o in d.options" :key="o" :value="o">{{ o }}</option>
      </select>
      <input v-else-if="d.field_type === 'bool'" type="checkbox" :checked="!!model[d.key]" @change="set(d.key, ($event.target as HTMLInputElement).checked)">
      <input v-else-if="d.field_type === 'number'" type="number" :value="model[d.key] ?? ''" @input="set(d.key, ($event.target as HTMLInputElement).value === '' ? '' : Number(($event.target as HTMLInputElement).value))">
      <input v-else :type="d.field_type === 'date' ? 'date' : 'text'" :value="model[d.key] ?? ''" @input="set(d.key, ($event.target as HTMLInputElement).value)">
    </label>
  </div>
</template>

<style scoped>
.field { display: flex; flex-direction: column; gap: .2rem; font-size: .85rem; color: var(--muted); }
</style>
