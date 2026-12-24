<script setup>
import { nextTick, ref, watch } from 'vue'
import { useEChart } from '../../composables/useEChart'
import { market, zoomEndFor, zoomStartFor } from '../../stores/market'
import {
  compareResults,
  datesOf,
  historyOption,
  historyRate,
  historyRows,
  historySummary,
} from '../../utils/chartOptions'

const view = useEChart('analysis')

const rate = ref('-')
const summary = ref('正在加载历史统计…')
const rows = ref([])

function render() {
  const data = market.data
  const payload = market.history
  if (!data || !data.bars || !data.bars.length || !payload) return
  const dates = datesOf(data)
  const results = compareResults(data)
  rate.value = historyRate(payload)
  summary.value = historySummary(payload)
  rows.value = historyRows(payload)
  view.setOption(historyOption({
    payload,
    data,
    dates,
    start: zoomStartFor(data),
    end: zoomEndFor(data),
    results,
  }))
}

watch(view.chart, (instance) => {
  if (!instance) return
  nextTick(render)
})

watch(() => [market.data, market.history], () => nextTick(render))
</script>

<template>
  <section class="panel">
    <div class="chart-head">
      <h2>历史预测成功率</h2>
      <span class="hint">方向正确率 = 预测涨跌方向与实际一致的比例 · 预测记录保存在 SQLite · 黄色圆点为未来预测</span>
    </div>
    <div class="history-summary">
      <span class="big-rate">{{ rate }}</span>
      <span class="hint">{{ summary }}</span>
    </div>
    <div :ref="view.element" class="chart" style="height: 360px"></div>
    <table>
      <thead>
        <tr>
          <th>统计维度</th>
          <th>样本数</th>
          <th>成功数</th>
          <th>成功率</th>
          <th>MAE</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="(row, index) in rows" :key="`${row.name}-${index}`">
          <td>{{ row.name }}</td>
          <td>{{ row.evaluated }}</td>
          <td>{{ row.successes }}</td>
          <td>{{ row.rate }}</td>
          <td>{{ row.mae }}</td>
        </tr>
        <tr v-if="!rows.length">
          <td colspan="5" :style="{ textAlign: 'center', color: '#6b7280' }">暂无历史记录</td>
        </tr>
      </tbody>
    </table>
  </section>
</template>
