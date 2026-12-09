<script setup lang="ts">
defineProps<{ title: string; subtitle?: string; icon?: string }>()
</script>

<template>
  <header class="page-header">
    <div v-if="icon" class="page-icon"><AppIcon :name="icon" :size="20" /></div>
    <div class="page-titles">
      <h1>{{ title }}</h1>
      <p v-if="subtitle">{{ subtitle }}</p>
    </div>
    <div class="page-actions"><slot /></div>
  </header>
</template>
