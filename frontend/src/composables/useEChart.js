import { onBeforeUnmount, onMounted, ref } from 'vue'
import * as echarts from 'echarts'

const groups = new Map()

function connect(group) {
  const members = groups.get(group)
  if (members && members.size > 1) echarts.connect([...members])
}

export function useEChart(group = null) {
  const element = ref(null)
  const chart = ref(null)
  let observer = null

  const resize = () => {
    if (chart.value && element.value && element.value.offsetParent !== null) chart.value.resize()
  }

  const setOption = (option, notMerge = true) => {
    if (!chart.value) return
    chart.value.setOption(option, notMerge)
    resize()
  }

  onMounted(() => {
    if (!element.value) return
    chart.value = echarts.init(element.value)
    if (group) {
      if (!groups.has(group)) groups.set(group, new Set())
      groups.get(group).add(chart.value)
      connect(group)
    }
    window.addEventListener('resize', resize)
    observer = new ResizeObserver(resize)
    observer.observe(element.value)
  })

  onBeforeUnmount(() => {
    window.removeEventListener('resize', resize)
    if (observer) observer.disconnect()
    if (group && groups.has(group)) groups.get(group).delete(chart.value)
    if (chart.value) chart.value.dispose()
    chart.value = null
  })

  return { element, chart, resize, setOption, echarts }
}
