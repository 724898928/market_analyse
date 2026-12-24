<script setup>
import { computed } from 'vue'
import { ui, setStatus } from '../../stores/ui'
import { leaders, loadLeaders, loadTask, setLeaderView } from '../../stores/leaders'
import { watchlist, addWatch } from '../../stores/watchlist'
import { fmtCompact, fmtPrice } from '../../utils/format'
import { DOWN, TASK_DIRECTIONS, UP } from '../../utils/constants'
import PaginationBar from '../ui/PaginationBar.vue'

const emit = defineEmits(['load-symbol', 'watch-added'])

const industries = computed(() => (leaders.data && leaders.data.industries) || [])
const listItems = computed(() => (leaders.data && leaders.data.items) || [])
const dateLabel = computed(() => (leaders.data && leaders.data.date ? `（${leaders.data.date}）` : ''))

const listPageInfo = computed(() => (
  leaders.pages > 0 ? `第 ${leaders.page} / ${leaders.pages} 页` : ''
))

function matchesDirection(signal, value) {
  if (!value || value === 'any') return true
  return !!signal && signal.direction === TASK_DIRECTIONS[value]
}

const filteredTaskItems = computed(() => ((leaders.taskData && leaders.taskData.items) || []).filter((item) => (
  matchesDirection(item.ma5, leaders.filters.ma5)
  && matchesDirection(item.ma10, leaders.filters.ma10)
  && matchesDirection(item.ma20, leaders.filters.ma20)
)))

const taskTotalPages = computed(() => {
  const length = filteredTaskItems.value.length
  return length ? Math.max(1, Math.ceil(length / leaders.taskPageSize)) : 0
})

const taskPageInfo = computed(() => {
  if (!taskTotalPages.value) return ''
  const count = (leaders.taskData && leaders.taskData.items) ? leaders.taskData.items.length : 0
  return `第 ${leaders.taskPage} / ${taskTotalPages.value} 页 · 共 ${count} 条`
})

const taskVisibleItems = computed(() => {
  const page = Math.min(Math.max(1, leaders.taskPage), taskTotalPages.value || 1)
  const start = (page - 1) * leaders.taskPageSize
  return filteredTaskItems.value.slice(start, start + leaders.taskPageSize)
})

const taskCountText = computed(() => (
  `符合 ${filteredTaskItems.value.length} / ${(leaders.taskData && leaders.taskData.total) || 0} 只`
))

const filterLabel = computed(() => (
  `MA5 ${TASK_DIRECTIONS[leaders.filters.ma5]} / MA10 ${TASK_DIRECTIONS[leaders.filters.ma10]} / MA20 ${TASK_DIRECTIONS[leaders.filters.ma20]}`
))

const leadersSummary = computed(() => {
  if (leaders.view === 'task') {
    const task = leaders.taskData
    return `任务筛选：${filterLabel.value}${task ? ` · 符合 ${filteredTaskItems.value.length} / ${task.total} 只 · 点击行查看K线 · 可手动加自选` : ''}`
  }
  if (leaders.data && leaders.data.error) return '龙头股加载失败 · 可点击刷新重试'
  if (!leaders.data) return '按连板数排序 · 点击行查看K线 · 可手动加自选'
  if (leaders.view === 'industry') {
    return `共 ${industries.value.length} 个行业 · 按涨停数排序 · 点击行业行查看个股`
  }
  const filter = leaders.data.industry ? ` · 行业：${leaders.data.industry}` : ''
  const total = leaders.data.total > 0 ? `共 ${leaders.data.total} 只涨停股` : '暂无涨停股'
  return `${total}${filter} · 覆盖 ${industries.value.length} 个行业 · 按连板数排序 · 点击行查看K线 · 可手动加自选`
})

function pctColor(pct) {
  if (pct == null) return ''
  return pct >= 0 ? UP : DOWN
}

function pctText(pct) {
  if (pct == null) return '-'
  return `${pct >= 0 ? '+' : ''}${pct.toFixed(2)}%`
}

function boardText(boards) {
  if (!boards || boards <= 0) return '-'
  return boards === 1 ? '首板' : `${boards}连板`
}

function badgeClass(boards) {
  return boards >= 3 ? 'hot' : ''
}

function statText(item) {
  return item.stat_days && item.stat_count ? `${item.stat_days}天${item.stat_count}板` : ''
}

function timeTitle(item) {
  if (!item.first_limit_time) return ''
  return `首封 ${item.first_limit_time}${item.last_limit_time ? ` · 最后封板 ${item.last_limit_time}` : ''}`
}

function turnoverText(value) {
  return value == null ? '-' : `${value.toFixed(2)}%`
}

function ratioText(value) {
  return value == null ? '-' : `${value.toFixed(1)}%`
}

function taskCell(signal) {
  if (!signal) return { text: '-', className: '' }
  const className = signal.direction === '上行' ? 'forecast-up'
    : (signal.direction === '下行' ? 'forecast-down' : 'forecast-flat')
  return { text: `${signal.direction} ${fmtPrice(signal.predicted)}`, className }
}

function handleIndustryChange() {
  leaders.page = 1
  setLeaderView('list')
  loadLeaders(1)
}

function handleIndustryRow(stat) {
  leaders.industry = stat.industry
  leaders.page = 1
  setLeaderView('list')
  loadLeaders(1)
}

function handlePageSize() {
  loadLeaders(1)
}

function handleListPage(page) {
  if (page < 1 || page > leaders.pages || page === leaders.page) return
  loadLeaders(page)
}

function handleTaskPage(page) {
  leaders.taskPage = page
}

function handleRefresh() {
  if (leaders.view === 'task') loadTask(true)
  else loadLeaders(leaders.page)
}

async function handleAddWatch(item) {
  const ok = await addWatch(item.symbol, item.name || '')
  setStatus(ok ? `已手动加入自选股 ${item.symbol}` : `加入自选股失败：${watchlist.error}`, ok ? 'ok' : 'error')
  if (ok) emit('watch-added')
}

function handleRowClick(item) {
  emit('load-symbol', item.symbol)
}
</script>

<template>
  <details class="panel leaders-panel" open :class="{ hidden: ui.analysisSidebarCollapsed || !ui.analysisPanelVisible.leaders }">
    <summary class="leaders-head" @click.prevent>
      <h2>每日龙头股 <span>{{ dateLabel }}</span></h2>
      <div class="leaders-actions">
        <div class="view-switch">
          <button class="view-btn" :class="{ active: leaders.view === 'list' }" type="button" @click="setLeaderView('list')">个股列表</button>
          <button class="view-btn" :class="{ active: leaders.view === 'industry' }" type="button" @click="setLeaderView('industry')">行业统计</button>
          <button class="view-btn" :class="{ active: leaders.view === 'task' }" type="button" @click="setLeaderView('task')">任务筛选</button>
        </div>
        <select v-model="leaders.industry" title="按行业筛选" :class="{ hidden: leaders.view === 'task' }" @change="handleIndustryChange">
          <option value="">全部行业</option>
          <option v-for="stat in industries" :key="stat.industry" :value="stat.industry">{{ stat.industry }}（{{ stat.count }}）</option>
        </select>
        <select v-model.number="leaders.pageSize" title="每页显示数量" :class="{ hidden: leaders.view === 'task' }" @change="handlePageSize">
          <option :value="10">每页 10 条</option>
          <option :value="20">每页 20 条</option>
          <option :value="30">每页 30 条</option>
        </select>
        <button class="ghost" type="button" :disabled="leaders.loading || leaders.taskLoading" @click="handleRefresh">刷新</button>
      </div>
    </summary>
    <div class="hint leaders-summary">{{ leadersSummary }}</div>

    <div v-show="leaders.view === 'list'" class="leaders-table-wrap">
      <table>
        <thead>
          <tr>
            <th>代码</th>
            <th>名称</th>
            <th>现价</th>
            <th>涨跌幅</th>
            <th>连板</th>
            <th>首封时间</th>
            <th>封单金额</th>
            <th>换手率</th>
            <th>成交额</th>
            <th>行业</th>
            <th>操作</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="item in listItems" :key="item.symbol" @click="handleRowClick(item)">
            <td class="leader-code">{{ item.code }}</td>
            <td class="leader-name">{{ item.name }}</td>
            <td>{{ fmtPrice(item.price) }}</td>
            <td :style="{ color: pctColor(item.change_pct), fontWeight: 600 }">{{ pctText(item.change_pct) }}</td>
            <td>
              <span class="board-badge" :class="badgeClass(item.boards)">{{ boardText(item.boards) }}</span>
              <span v-if="statText(item)" class="leader-stat">{{ statText(item) }}</span>
            </td>
            <td :title="timeTitle(item)">{{ item.first_limit_time || '-' }}</td>
            <td>{{ fmtCompact(item.seal_amount) }}</td>
            <td>{{ turnoverText(item.turnover_rate) }}</td>
            <td>{{ fmtCompact(item.amount) }}</td>
            <td class="leader-industry">{{ item.industry || '-' }}</td>
            <td>
              <button type="button" class="ghost watch-add" title="手动加入自选股" @click.stop="handleAddWatch(item)">加自选</button>
            </td>
          </tr>
          <tr v-if="leaders.data && leaders.data.error">
            <td colspan="11" class="table-empty error">龙头股加载失败：{{ leaders.data.error }}</td>
          </tr>
          <tr v-else-if="!listItems.length">
            <td colspan="11" class="table-empty">{{ leaders.data && leaders.data.industry ? '该行业暂无涨停龙头股' : '当日暂无涨停龙头股' }}</td>
          </tr>
          <tr v-if="!leaders.data && leaders.loading">
            <td colspan="11" class="table-empty">正在加载龙头股…</td>
          </tr>
        </tbody>
      </table>
    </div>
    <PaginationBar v-show="leaders.view === 'list'" :page="leaders.page" :pages="leaders.pages" :info="listPageInfo" @change="handleListPage" />

    <div v-show="leaders.view === 'industry'" class="leaders-table-wrap">
      <table>
        <thead>
          <tr>
            <th>行业</th>
            <th>涨停数</th>
            <th>占比</th>
            <th>最高连板</th>
            <th>连板合计</th>
            <th>封单合计</th>
            <th>成交额合计</th>
            <th>平均换手</th>
            <th>代表个股</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="stat in industries" :key="stat.industry" @click="handleIndustryRow(stat)">
            <td class="leader-industry">{{ stat.industry }}</td>
            <td>{{ stat.count }}</td>
            <td>{{ ratioText(stat.ratio) }}</td>
            <td><span class="board-badge" :class="badgeClass(stat.max_boards)">{{ stat.max_boards || 0 }}板</span></td>
            <td>{{ stat.total_boards }}</td>
            <td>{{ fmtCompact(stat.seal_amount) }}</td>
            <td>{{ fmtCompact(stat.amount) }}</td>
            <td>{{ turnoverText(stat.avg_turnover) }}</td>
            <td class="leader-name">{{ stat.top_stock || '-' }}</td>
          </tr>
          <tr v-if="!industries.length">
            <td colspan="9" class="table-empty">{{ leaders.loading ? '正在统计行业分布…' : '当日暂无行业数据' }}</td>
          </tr>
        </tbody>
      </table>
    </div>

    <div v-show="leaders.view === 'task'" class="leaders-table-wrap">
      <div class="task-toolbar">
        <div class="task-filters">
          <label>MA5 <select v-model="leaders.filters.ma5" title="MA5 方向筛选" @change="leaders.taskPage = 1">
            <option value="up">上行</option>
            <option value="down">下行</option>
            <option value="flat">持平</option>
            <option value="any">不限</option>
          </select></label>
          <label>MA10 <select v-model="leaders.filters.ma10" title="MA10 方向筛选" @change="leaders.taskPage = 1">
            <option value="up">上行</option>
            <option value="down">下行</option>
            <option value="flat">持平</option>
            <option value="any">不限</option>
          </select></label>
          <label>MA20 <select v-model="leaders.filters.ma20" title="MA20 方向筛选" @change="leaders.taskPage = 1">
            <option value="up">上行</option>
            <option value="down">下行</option>
            <option value="flat">持平</option>
            <option value="any">不限</option>
          </select></label>
          <select v-model.number="leaders.taskPageSize" title="任务筛选每页数量" @change="leaders.taskPage = 1">
            <option :value="10">每页 10 条</option>
            <option :value="20">每页 20 条</option>
            <option :value="30">每页 30 条</option>
          </select>
        </div>
        <span class="hint">{{ taskCountText }}</span>
      </div>
      <table class="task-table">
        <thead>
          <tr><th>代码</th><th>名称 / 行业</th><th>现价 / 涨跌</th><th>连板</th><th>MA5</th><th>MA10</th><th>MA20</th><th>操作</th></tr>
        </thead>
        <tbody>
          <tr v-for="item in taskVisibleItems" :key="item.symbol" @click="handleRowClick(item)">
            <td>{{ item.code }}</td>
            <td><div class="task-name"><span>{{ item.name }}</span><small>{{ item.industry || '-' }}</small></div></td>
            <td><div class="task-price"><span>{{ fmtPrice(item.price) }}</span><small :class="pctColor(item.change_pct)">{{ pctText(item.change_pct) }}</small></div></td>
            <td>{{ item.boards == null ? '-' : item.boards }}</td>
            <td><span class="task-signal" :class="taskCell(item.ma5).className">{{ taskCell(item.ma5).text }}</span></td>
            <td><span class="task-signal" :class="taskCell(item.ma10).className">{{ taskCell(item.ma10).text }}</span></td>
            <td><span class="task-signal" :class="taskCell(item.ma20).className">{{ taskCell(item.ma20).text }}</span></td>
            <td>
              <button type="button" class="ghost watch-add" title="手动加入自选股" @click.stop="handleAddWatch(item)">加自选</button>
            </td>
          </tr>
          <tr v-if="leaders.taskLoading">
            <td colspan="8" class="table-empty">正在筛选任务股…</td>
          </tr>
          <tr v-else-if="leaders.taskData && leaders.taskData.error">
            <td colspan="8" class="table-empty error">任务筛选失败：{{ leaders.taskData.error }}</td>
          </tr>
          <tr v-else-if="!taskVisibleItems.length">
            <td colspan="8" class="table-empty">当前没有满足 {{ filterLabel }} 的股票</td>
          </tr>
        </tbody>
      </table>
    </div>
    <PaginationBar v-show="leaders.view === 'task'" :page="leaders.taskPage" :pages="taskTotalPages" :info="taskPageInfo" @change="handleTaskPage" />
  </details>
</template>
