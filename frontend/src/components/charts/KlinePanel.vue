<script setup>
import { nextTick, reactive, ref, watch } from 'vue'
import { useEChart } from '../../composables/useEChart'
import { market, rememberZoom, toggleVolume as toggleVolumeStore, zoomEndFor, zoomStartFor } from '../../stores/market'
import {
  chipLevelItems,
  chipOption,
  chipSummaryFor,
  closesOf,
  datesOf,
  klineOption,
  ohlcOf,
  volumesOf,
} from '../../utils/chartOptions'

const emit = defineEmits(['zoom'])

const kline = useEChart('analysis')
const chip = useEChart(null)

const chipSummary = ref({ date: '', profit: '-', loss: '-', costLow: '-', costHigh: '-' })
const chipLevels = ref([])
const hasChip = ref(false)
const chipLineVisible = reactive({ price: true, avgPrice: true, cost: true, support: true, resistance: true })

let chipState = null
let chipShownIndex = -1
let klineRenderArgs = null
let suppressZoom = false

function setKlineOption(option) {
  suppressZoom = true
  kline.setOption(option)
  suppressZoom = false
}

function renderKline(data, dates, closes, ohlc, volumes, start, end) {
  klineRenderArgs = { data, dates, closes, ohlc, volumes, start, end }
  setKlineOption(klineOption({
    data,
    dates,
    closes,
    ohlc,
    volumes,
    start,
    end,
    volumeCollapsed: market.volumeCollapsed,
  }))
}

function renderAll() {
  const data = market.data
  if (!data || !data.bars || !data.bars.length) return
  const dates = datesOf(data)
  const closes = closesOf(data)
  const ohlc = ohlcOf(data)
  const volumes = volumesOf(data)
  const start = zoomStartFor(data)
  const end = zoomEndFor(data)
  renderKline(data, dates, closes, ohlc, volumes, start, end)
  renderChip(data, dates, start, end)
}

function onKlineDataZoom() {
  if (suppressZoom) return
  const data = market.data
  if (!data) return
  const option = kline.chart.value && kline.chart.value.getOption()
  const zoom = option && option.dataZoom && option.dataZoom[0]
  const start = zoom && Number.isFinite(zoom.start) ? zoom.start : zoomStartFor(data)
  const end = zoom && Number.isFinite(zoom.end) ? zoom.end : zoomEndFor(data)
  rememberZoom(data, start, end)
  emit('zoom', { start, end })
  updateChipFrame()
}

function chipIndexFromZoom(end, count) {
  if (!Number.isFinite(end)) return count - 1
  const index = Math.round((end / 100) * (count + 2)) - 3
  return Math.max(0, Math.min(count - 1, index))
}

function updateChipFrame() {
  if (!chipState) return
  const option = kline.chart.value && kline.chart.value.getOption()
  const zoom = option && option.dataZoom && option.dataZoom[0]
  drawChipFrame(chipIndexFromZoom(zoom ? zoom.end : 100, chipState.frames.length))
}

function chipIndexFromPointer(params) {
  if (!chipState) return null
  const infos = params && params.axesInfo
  if (!infos || !infos.length) return null
  const info = infos.find((item) => item.axisDim === 'x') || infos[0]
  if (!info || info.value == null) return null
  let index = info.value
  if (typeof index === 'string') index = chipState.dates.indexOf(index)
  index = Number(index)
  if (!Number.isFinite(index)) return null
  return Math.max(0, Math.min(chipState.frames.length - 1, Math.round(index)))
}

function onChipPointer(params) {
  const infos = params && params.axesInfo
  if (infos && infos.length && infos[0].status === 'hide') {
    onChipPointerOut()
    return
  }
  const index = chipIndexFromPointer(params)
  if (index != null) drawChipFrame(index)
}

function onChipPointerOut() {
  updateChipFrame()
}

function drawChipFrame(index, force) {
  if (!chipState) return
  const { frames, prices, dates } = chipState
  const frame = frames[index]
  if (!frame || (index === chipShownIndex && !force)) return
  chipShownIndex = index
  chipSummary.value = chipSummaryFor(frame, dates, index)
  renderChipLevels(frame)
  chip.setOption(chipOption({
    frame,
    prices,
    chipLineVisible,
    volumeCollapsed: market.volumeCollapsed,
  }))
}

function renderChipLevels(frame) {
  chipLevels.value = chipLevelItems(frame, chipLineVisible)
}

function renderChip(data, dates, start, end) {
  const chipData = data.chip
  if (!chipData || !chipData.frames || chipData.frames.length === 0 ||
      !chipData.prices || chipData.prices.length === 0) {
    hasChip.value = false
    chipState = null
    chipShownIndex = -1
    return
  }
  hasChip.value = true
  chipState = {
    frames: chipData.frames,
    prices: chipData.prices.map((price) => Number(price.toFixed(3))),
    dates,
  }
  chipShownIndex = -1
  drawChipFrame(chipIndexFromZoom(end, chipData.frames.length))
}

function toggleChipLevel(key) {
  if (!(key in chipLineVisible)) return
  chipLineVisible[key] = !chipLineVisible[key]
  drawChipFrame(chipShownIndex, true)
}

function onVolumeToggle() {
  toggleVolumeStore()
}

watch(kline.chart, (instance) => {
  if (!instance) return
  instance.on('dataZoom', onKlineDataZoom)
  instance.on('updateAxisPointer', onChipPointer)
  instance.on('globalout', onChipPointerOut)
  nextTick(renderAll)
})

watch(() => market.data, () => nextTick(renderAll))

watch(() => market.volumeCollapsed, () => nextTick(() => {
  const option = kline.chart.value && kline.chart.value.getOption()
  const zoom = option && option.dataZoom && option.dataZoom[0]
  const args = klineRenderArgs
  if (args) {
    renderKline(
      args.data,
      args.dates,
      args.closes,
      args.ohlc,
      args.volumes,
      zoom && Number.isFinite(zoom.start) ? zoom.start : args.start,
      zoom && Number.isFinite(zoom.end) ? zoom.end : args.end
    )
  }
  if (chipState && chipShownIndex >= 0) drawChipFrame(chipShownIndex, true)
}))
</script>

<template>
  <section class="panel">
    <div class="chart-head">
      <h2>K线 · 筹码分布</h2>
      <span class="hint">红涨绿跌 · MA5 / MA10 / MA20 为收盘价简单移动平均线（橙 / 紫 / 蓝），同色虚线为均线预测 · 右侧横向柱线为筹码分布，与K线共用价格纵轴，红色为获利筹码、绿色为套牢筹码 · 鼠标在K线上移动即显示对应时点的筹码分布 · 下方彩色标签列出关键价位及相对现价的偏离，点击可显示/隐藏参考线</span>
      <button class="chart-head-toggle" type="button" @click="onVolumeToggle">
        {{ market.volumeCollapsed ? '显示成交量' : '隐藏成交量' }}
      </button>
    </div>
    <div class="chip-summary" :class="{ hidden: !hasChip }">
      <span>日期 <b>{{ chipSummary.date }}</b></span>
      <span>获利比例 <b class="profit">{{ chipSummary.profit }}%</b></span>
      <span>套牢比例 <b class="loss">{{ chipSummary.loss }}%</b></span>
      <span>90% 成本区间 <b>{{ chipSummary.costLow }} ~ {{ chipSummary.costHigh }}</b></span>
    </div>
    <div class="chip-levels" :class="{ hidden: !hasChip }">
      <span
        v-for="item in chipLevels"
        :key="item.key"
        class="chip-level"
        :class="[item.style, { off: !item.visible }]"
        :style="{ color: item.color }"
        :title="`点击${item.visible ? '隐藏' : '显示'}${item.name}线`"
        @click="toggleChipLevel(item.key)"
      ><i class="swatch"></i>{{ item.name }} <b>{{ item.detail }}</b><span v-if="item.delta" class="delta">{{ item.delta }}</span></span>
    </div>
    <div class="kline-layout" :class="{ 'no-chip': !hasChip }">
      <div :ref="kline.element" class="chart" style="flex: 1 1 auto; min-width: 0"></div>
      <div v-show="hasChip" :ref="chip.element" class="chart" style="flex: 0 0 240px; width: 240px"></div>
    </div>
  </section>
</template>
