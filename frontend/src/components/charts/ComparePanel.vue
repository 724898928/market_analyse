<script setup>
import { nextTick, ref, watch } from 'vue'
import { useEChart } from '../../composables/useEChart'
import { market, zoomEndFor, zoomStartFor } from '../../stores/market'
import { compareOption, compareResults, compareRows, datesOf } from '../../utils/chartOptions'
import { futureDates } from '../../utils/forecast'

const view = useEChart('analysis')

const futureLabels = ref(['未来1根', '未来2根', '未来3根'])
const rows = ref([])

function render() {
  const data = market.data
  if (!data || !data.bars || !data.bars.length) return
  const dates = datesOf(data)
  const results = compareResults(data)
  futureLabels.value = futureDates(data, 3)
  rows.value = compareRows(data, results)
  view.setOption(compareOption({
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

watch(() => market.data, () => nextTick(render))
</script>

<template>
  <section class="panel">
    <div class="chart-head">
      <h2>走势预测 vs 真实情况</h2>
      <span class="hint">黄色虚线为历史一步预测，黄色圆点为未来预测并标注日期 · 竖线为当前K线</span>
    </div>
    <div :ref="view.element" class="chart" style="height: 360px"></div>
    <table>
      <thead>
        <tr>
          <th>均线</th>
          <th>一步预测MAE</th>
          <th>RMSE</th>
          <th>样本数</th>
          <th v-for="(label, index) in futureLabels" :key="index">{{ label }}</th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="row in rows" :key="row.name">
          <td><span class="dot" :style="{ background: row.color }"></span>{{ row.name }}</td>
          <td>{{ row.mae }}</td>
          <td>{{ row.rmse }}</td>
          <td>{{ row.count }}</td>
          <td v-for="(value, index) in row.futures" :key="index"><span class="forecast-value">{{ value }}</span></td>
        </tr>
        <tr v-if="!rows.length">
          <td colspan="7" :style="{ textAlign: 'center', color: '#6b7280' }">暂无数据</td>
        </tr>
      </tbody>
    </table>
  </section>
</template>
