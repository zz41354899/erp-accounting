<script setup lang="ts">
// 衡帳標誌：T 字帳，左右兩邊分錄等長，代表借貸平衡。
withDefaults(defineProps<{ size?: number }>(), { size: 32 })
const id = useId()
</script>

<template>
  <svg :width="size" :height="size" viewBox="0 0 32 32" aria-label="衡帳">
    <defs>
      <linearGradient :id="`bm-${id}`" x1="0" y1="0" x2="1" y2="1">
        <stop offset="0" stop-color="#6366f1" /><stop offset="1" stop-color="#8b5cf6" />
      </linearGradient>
    </defs>
    <rect width="32" height="32" rx="8.5" :fill="`url(#bm-${id})`" />
    <g fill="none" stroke="#fff" stroke-linecap="round">
      <path d="M8 10h16M16 10v13.5" stroke-width="2.6" />
      <path d="M9.5 14.75h3.5M9.5 19h3.5M19 14.75h3.5M19 19h3.5" stroke-width="1.9" stroke-opacity=".72" />
    </g>
  </svg>
</template>
