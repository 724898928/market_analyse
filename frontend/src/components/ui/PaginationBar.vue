<script setup>
import { computed } from 'vue'

const props = defineProps({
  page: { type: Number, default: 1 },
  pages: { type: Number, default: 0 },
  info: { type: String, default: '' },
})

const emit = defineEmits(['change'])

function paginationItems(current, total) {
  if (total <= 7) return Array.from({ length: total }, (_, index) => index + 1)
  const items = [1]
  const start = Math.max(2, current - 2)
  const end = Math.min(total - 1, current + 2)
  if (start > 2) items.push('...')
  for (let page = start; page <= end; page += 1) items.push(page)
  if (end < total - 1) items.push('...')
  items.push(total)
  return items
}

const items = computed(() => paginationItems(props.page, props.pages))

function change(page) {
  emit('change', page)
}
</script>

<template>
  <div class="pagination">
    <span class="page-info">{{ info }}</span>
    <div v-if="pages > 0">
      <button type="button" class="page-btn" :disabled="page <= 1" @click="change(page - 1)">上一页</button>
      <template v-for="(item, index) in items" :key="index">
        <span v-if="item === '...'" class="page-ellipsis">…</span>
        <button v-else type="button" class="page-btn" :class="{ active: item === page }" @click="change(item)">{{ item }}</button>
      </template>
      <button type="button" class="page-btn" :disabled="page >= pages" @click="change(page + 1)">下一页</button>
    </div>
  </div>
</template>
