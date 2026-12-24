<script setup>
import { nextTick, watch } from 'vue'
import { useEChart } from '../../composables/useEChart'
import { market, zoomEndFor, zoomStartFor } from '../../stores/market'
import { datesOf, derivativeOption } from '../../utils/chartOptions'

const props = defineProps({
  series: { type: Object, default: null },
  field: { type: String, default: 'd1' },
  unit: { type: String, default: '' },
  dashed: { type: Boolean, default: false },
})

const view = useEChart('analysis')

function render() {
  const data = market.data
  if (!data || !data.deriv || !data.bars || !data.bars.length) return
  const dates = datesOf(data)
  const start = zoomStartFor(data)
  const end = zoomEndFor(data)
  view.setOption(derivativeOption({
    deriv: data.deriv,
    field: props.field,
    dates,
    start,
    end,
    dashed: props.dashed,
    unit: props.unit,
    series: props.series,
  }))
}

watch(view.chart, (instance) => {
  if (!instance) return
  nextTick(render)
})

watch(() => market.data, () => nextTick(render))

watch(() => [props.field, props.dashed, props.unit, props.series], () => nextTick(render))
</script>

<template>
  <div :ref="view.element" class="chart" style="height: 300px"></div>
</template>
