<script setup>
import { computed, ref } from 'vue'
import { ui, setStatus } from '../../stores/ui'
import {
  watchlist,
  addWatch,
  batchRemoveWatch,
  loadWatchlist,
  removeWatch,
  saveWatchPinLimit,
  toggleWatchPin,
} from '../../stores/watchlist'
import { openWatchNotes } from '../../stores/watchNotes'

const emit = defineEmits(['load-symbol'])

const symbolInput = ref('')
const nameInput = ref('')
const selected = ref([])
const batchLoading = ref(false)

const allSelected = computed(() => (
  watchlist.items.length > 0 && selected.value.length === watchlist.items.length
))

const someSelected = computed(() => (
  selected.value.length > 0 && selected.value.length < watchlist.items.length
))

const summaryText = computed(() => {
  if (!watchlist.items.length) {
    return '通过输入框或龙头股“加自选”手动添加；置顶股票排在前面，首个代码为默认行情；点击行加载K线，点击“笔记”查看该股笔记，勾选后可批量删除'
  }
  const pinnedCount = watchlist.items.filter((item) => item.pinned).length
  return `共 ${watchlist.items.length} 只 · 置顶 ${pinnedCount} / ${watchlist.pinLimit} · 首个代码为默认行情 · 点击行加载，勾选后可批量删除`
})

function formatTime(value) {
  return String(value || '').slice(0, 16).replace('T', ' ')
}

function toggleAll(event) {
  selected.value = event.target.checked ? watchlist.items.map((item) => item.symbol) : []
}

async function refresh() {
  await loadWatchlist()
  selected.value = []
}

async function handleAdd() {
  const symbol = symbolInput.value.trim()
  if (!symbol) {
    setStatus('请输入要添加的股票代码', 'error')
    return
  }
  const ok = await addWatch(symbol, nameInput.value.trim())
  if (ok) {
    symbolInput.value = ''
    nameInput.value = ''
    setStatus(`已添加自选股 ${symbol}`, 'ok')
  } else {
    setStatus(`添加自选股失败：${watchlist.error}`, 'error')
  }
}

async function handleRemove(item) {
  const ok = await removeWatch(item.symbol)
  selected.value = selected.value.filter((symbol) => symbol !== item.symbol)
  setStatus(ok ? `已删除自选股 ${item.symbol}` : `删除自选股失败：${watchlist.error}`, ok ? 'ok' : 'error')
}

async function handlePin(item) {
  const ok = await toggleWatchPin(item)
  setStatus(
    ok ? `${item.pinned ? '已取消置顶 ' : '已置顶 '}${item.symbol}` : `置顶操作失败：${watchlist.error}`,
    ok ? 'ok' : 'error',
  )
}

async function handleBatchRemove() {
  if (!selected.value.length) {
    setStatus('请先勾选要删除的自选股', 'error')
    return
  }
  const symbols = [...selected.value]
  batchLoading.value = true
  try {
    const ok = await batchRemoveWatch(symbols)
    if (ok) selected.value = []
    setStatus(ok ? `已批量删除 ${symbols.length} 只自选股` : `批量删除失败：${watchlist.error}`, ok ? 'ok' : 'error')
  } finally {
    batchLoading.value = false
  }
}

async function handlePinLimit(event) {
  const input = event.target
  const limit = Number(input.value)
  if (!Number.isInteger(limit) || limit < 0 || limit > 50) {
    setStatus('置顶数量需为 0 到 50 的整数', 'error')
    input.value = watchlist.pinLimit
    return
  }
  const ok = await saveWatchPinLimit(limit)
  setStatus(ok ? `已设置置顶数量为 ${watchlist.pinLimit}` : `设置置顶数量失败：${watchlist.error}`, ok ? 'ok' : 'error')
}

function handleNote(item) {
  openWatchNotes(item.symbol, item.name || '')
}

function handleRowClick(item) {
  emit('load-symbol', item.symbol)
}
</script>

<template>
  <details class="panel watch-panel" open :class="{ hidden: ui.analysisSidebarCollapsed || !ui.analysisPanelVisible.watch }">
    <summary class="leaders-head" @click.prevent>
      <h2>自选股</h2>
      <div class="leaders-actions">
        <input v-model="symbolInput" placeholder="sh600000 / 000001 / hk00700 / usAAPL" autocomplete="off" @keydown.enter="handleAdd">
        <input v-model="nameInput" placeholder="备注名称（可选）" autocomplete="off">
        <label class="pin-limit" title="可置顶的自选股数量">置顶数 <input type="number" min="0" max="50" step="1" :value="watchlist.pinLimit" @change="handlePinLimit"></label>
        <button type="button" @click="handleAdd">添加</button>
        <button class="ghost" type="button" @click="refresh">刷新</button>
        <button class="ghost" type="button" :disabled="batchLoading" @click="handleBatchRemove">批量删除</button>
      </div>
    </summary>
    <div class="hint leaders-summary">{{ summaryText }}</div>
    <div class="leaders-table-wrap">
      <table>
        <thead>
          <tr>
            <th class="watch-check"><input type="checkbox" :checked="allSelected" :indeterminate.prop="someSelected" title="全选/取消全选" @change="toggleAll"></th>
            <th>代码</th>
            <th>名称</th>
            <th>分析次数</th>
            <th>最近分析</th>
            <th>操作</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="item in watchlist.items" :key="item.symbol" :class="{ pinned: item.pinned }" @click="handleRowClick(item)">
            <td class="watch-check" @click.stop><input v-model="selected" type="checkbox" :value="item.symbol" :aria-label="'选择 ' + item.symbol"></td>
            <td>{{ item.symbol }} <span v-if="item.pinned" class="tag">置顶</span></td>
            <td>{{ item.name }}</td>
            <td>{{ item.hits }}</td>
            <td>{{ formatTime(item.analyzed_at) }}</td>
            <td>
              <button type="button" class="ghost watch-pin" :class="{ active: item.pinned }" @click.stop="handlePin(item)">{{ item.pinned ? '取消置顶' : '置顶' }}</button>
              <button type="button" class="ghost watch-note" @click.stop="handleNote(item)">笔记</button>
              <button type="button" class="ghost watch-remove" @click.stop="handleRemove(item)">删除</button>
            </td>
          </tr>
          <tr v-if="watchlist.loading">
            <td colspan="6" class="table-empty">正在加载自选股…</td>
          </tr>
          <tr v-else-if="!watchlist.items.length">
            <td colspan="6" class="table-empty">{{ watchlist.error || '暂无自选股，可通过输入框或龙头股“加自选”添加' }}</td>
          </tr>
        </tbody>
      </table>
    </div>
  </details>
</template>
