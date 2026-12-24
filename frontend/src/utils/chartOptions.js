import { UP, DOWN, SERIES } from './constants'
import { fmtPrice, fmtCompact, fmtDerivative, movingAverage } from './format'
import { futureDates, futurePointsSeries, compareResults } from './forecast'

export { compareResults }

export function datesOf(data) {
  return data.bars.map((bar) => bar.date)
}

export function closesOf(data) {
  return data.bars.map((bar) => bar.close)
}

export function ohlcOf(data) {
  return data.bars.map((bar) => [bar.open, bar.close, bar.low, bar.high])
}

export function volumesOf(data) {
  return data.bars.map((bar) => ({
    value: bar.volume,
    itemStyle: { color: bar.close >= bar.open ? UP : DOWN },
  }))
}

function klineTooltip(data, results, futureLabels) {
  const n = data.bars.length
  return {
    trigger: 'axis',
    axisPointer: { type: 'cross', label: { backgroundColor: '#1f2937' } },
    backgroundColor: 'rgba(17, 24, 39, 0.95)',
    borderColor: '#374151',
    textStyle: { color: '#e5e7eb' },
    formatter(params) {
      const index = params[0] && params[0].dataIndex
      if (index == null) return ''
      if (index >= n) {
        const rows = SERIES.map((series) => {
          const value = results[series.key].predicted[index]
          return '<div class="tt-row">' + series.name + ' 预测 <b style="color:' +
            series.color + '">' + fmtPrice(value) + '</b></div>'
        }).join('')
        return '<div class="tt-title">' + futureLabels[index - n] + '（预测）</div>' + rows
      }
      const bar = data.bars[index]
      const prev = index > 0 ? data.bars[index - 1] : null
      const pct = prev && prev.close !== 0 ? ((bar.close - prev.close) / prev.close) * 100 : null
      const color = bar.close >= bar.open ? UP : DOWN
      const pctText = pct == null
        ? ''
        : ' 涨跌 <b style="color:' + (pct >= 0 ? UP : DOWN) + '">' +
          (pct >= 0 ? '+' : '') + pct.toFixed(2) + '%</b>'
      return '<div class="tt-title">' + bar.date + '</div>' +
        '<div class="tt-row">开 <b>' + fmtPrice(bar.open) + '</b>　收 <b style="color:' + color + '">' + fmtPrice(bar.close) + '</b></div>' +
        '<div class="tt-row">高 <b>' + fmtPrice(bar.high) + '</b>　低 <b>' + fmtPrice(bar.low) + '</b></div>' +
        '<div class="tt-row">量 <b>' + fmtCompact(bar.volume) + '</b>' + pctText + '</div>'
    },
  }
}

function predictedLines(data, results, futureLabels, width, opacity) {
  const n = data.bars.length
  return SERIES.map((series) => {
    const result = results[series.key]
    const values = result.predicted.slice()
    values[n - 1] = result.ma[n - 1]
    return {
      name: series.name + ' 预测',
      type: 'line',
      data: values,
      showSymbol: false,
      smooth: false,
      lineStyle: { width, color: series.color, type: 'dashed', opacity },
      emphasis: { focus: 'series' },
    }
  })
}

export function klineOption({ data, dates, closes, ohlc, volumes, start, end, volumeCollapsed }) {
  const n = data.bars.length
  const chipPrices = data.chip && data.chip.prices
  const chipStep = chipPrices && chipPrices.length > 1
    ? (chipPrices[chipPrices.length - 1] - chipPrices[0]) / (chipPrices.length - 1)
    : null
  const priceMin = chipStep != null ? chipPrices[0] - chipStep / 2 : null
  const priceMax = chipStep != null ? chipPrices[chipPrices.length - 1] + chipStep / 2 : null
  const futureLabels = futureDates(data, 3)
  const chartDates = dates.concat(futureLabels)
  const results = compareResults(data)
  const predicted = predictedLines(data, results, futureLabels, 1.2, 0.9)
  const futureSeries = futurePointsSeries(data, results, n - 1, futureLabels)
  return {
    animation: false,
    backgroundColor: 'transparent',
    legend: {
      data: ['K线', 'MA5', 'MA10', 'MA20']
        .concat(predicted.map((series) => series.name), [futureSeries.name]),
      top: 0,
      textStyle: { color: '#9ca3af' },
      itemWidth: 14,
      itemHeight: 8,
    },
    tooltip: klineTooltip(data, results, futureLabels),
    axisPointer: { link: [{ xAxisIndex: 'all' }] },
    grid: volumeCollapsed
      ? [{ left: 64, right: 0, top: 36, bottom: 52 }]
      : [
          { left: 64, right: 0, top: 36, height: '56%' },
          { left: 64, right: 0, top: '74%', height: '14%' },
        ],
    xAxis: [
      {
        type: 'category',
        data: chartDates,
        boundaryGap: true,
        gridIndex: 0,
        axisLine: { lineStyle: { color: '#374151' } },
        axisTick: { show: false },
        axisLabel: { show: false },
        splitLine: { show: false },
      },
      ...(volumeCollapsed ? [] : [{
        type: 'category',
        data: chartDates,
        boundaryGap: true,
        gridIndex: 1,
        axisLine: { lineStyle: { color: '#374151' } },
        axisTick: { show: false },
        axisLabel: { color: '#9ca3af', fontSize: 11 },
        splitLine: { show: false },
      }]),
    ],
    yAxis: [
      {
        scale: true,
        gridIndex: 0,
        ...(priceMin != null ? { min: priceMin, max: priceMax } : {}),
        axisLabel: { color: '#9ca3af', fontSize: 11 },
        splitLine: { lineStyle: { color: 'rgba(255, 255, 255, 0.06)' } },
      },
      ...(volumeCollapsed ? [] : [{
        scale: true,
        gridIndex: 1,
        axisLabel: { color: '#9ca3af', fontSize: 10, formatter: fmtCompact },
        splitLine: { show: false },
      }]),
    ],
    dataZoom: [
      { type: 'inside', xAxisIndex: volumeCollapsed ? [0] : [0, 1], start, end },
      {
        type: 'slider',
        xAxisIndex: volumeCollapsed ? [0] : [0, 1],
        start,
        end,
        height: 16,
        bottom: 2,
        borderColor: '#374151',
        backgroundColor: '#111827',
        fillerColor: 'rgba(59, 130, 246, 0.15)',
        handleStyle: { color: '#3b82f6' },
        textStyle: { color: '#9ca3af' },
      },
    ],
    series: [
      {
        name: 'K线',
        type: 'candlestick',
        data: ohlc,
        itemStyle: { color: UP, color0: DOWN, borderColor: UP, borderColor0: DOWN },
      },
      {
        name: 'MA5',
        type: 'line',
        data: movingAverage(closes, 5),
        showSymbol: false,
        smooth: true,
        lineStyle: { width: 1, color: '#f59e0b' },
        markLine: {
          silent: true,
          symbol: 'none',
          animation: false,
          label: { show: true, formatter: '当前', position: 'end', color: '#facc15', fontSize: 10 },
          lineStyle: { color: '#facc15', width: 1, type: 'dashed', opacity: 0.7 },
          data: [{ xAxis: data.bars[n - 1].date }],
        },
      },
      {
        name: 'MA10',
        type: 'line',
        data: movingAverage(closes, 10),
        showSymbol: false,
        smooth: true,
        lineStyle: { width: 1, color: '#a78bfa' },
      },
      {
        name: 'MA20',
        type: 'line',
        data: movingAverage(closes, 20),
        showSymbol: false,
        smooth: true,
        lineStyle: { width: 1, color: '#38bdf8' },
      },
      ...(volumeCollapsed ? [] : [{
        name: '成交量',
        type: 'bar',
        xAxisIndex: 1,
        yAxisIndex: 1,
        data: volumes,
        barWidth: '60%',
      }]),
    ].concat(predicted, [futureSeries]),
  }
}

function nearestIndex(values, target) {
  return values.reduce(
    (best, value, index) => Math.abs(value - target) < Math.abs(values[best] - target) ? index : best,
    0
  )
}

export function chipOption({ frame, prices, chipLineVisible, volumeCollapsed }) {
  const total = frame.chips.reduce((sum, value) => sum + value, 0)
  const priceIndex = nearestIndex(prices, frame.current_price)
  const costIndex = nearestIndex(prices, frame.avg_cost)
  const avgPriceIndex = nearestIndex(prices, frame.avg_price)
  const supportIndex = frame.support == null ? -1 : nearestIndex(prices, frame.support)
  const resistanceIndex = frame.resistance == null ? -1 : nearestIndex(prices, frame.resistance)
  const label = (formatter, color, position) => ({
    formatter,
    position,
    color,
    fontSize: 10,
    backgroundColor: 'rgba(17, 24, 39, 0.85)',
    padding: [2, 4],
    borderRadius: 3,
  })
  return {
    animation: false,
    backgroundColor: 'transparent',
    grid: volumeCollapsed
      ? { left: 8, right: 24, top: 36, bottom: 52 }
      : { left: 8, right: 24, top: 36, height: '56%' },
    tooltip: {
      trigger: 'axis',
      axisPointer: { type: 'shadow' },
      backgroundColor: 'rgba(17, 24, 39, 0.95)',
      borderColor: '#374151',
      textStyle: { color: '#e5e7eb' },
      formatter(params) {
        const point = params[0]
        if (!point) return ''
        const index = point.dataIndex
        const price = prices[index]
        const volume = frame.chips[index]
        const isProfit = price <= frame.current_price
        return '<div class="tt-title">成本 ' + fmtPrice(price) + '</div>' +
          '<div class="tt-row">筹码占比 <b>' +
          (total > 0 ? (volume / total * 100).toFixed(2) : '0.00') + '%</b></div>' +
          '<div class="tt-row">状态 <b style="color:' + (isProfit ? UP : DOWN) + '">' +
          (isProfit ? '获利' : '套牢') + '</b></div>'
      },
    },
    xAxis: {
      type: 'value',
      name: '筹码量',
      nameTextStyle: { color: '#6b7280', fontSize: 11 },
      axisLabel: { color: '#9ca3af', fontSize: 10, formatter: fmtCompact },
      axisLine: { lineStyle: { color: '#374151' } },
      splitLine: { lineStyle: { color: 'rgba(255, 255, 255, 0.06)' } },
    },
    yAxis: {
      type: 'category',
      data: prices,
      show: false,
    },
    series: [{
      name: '筹码',
      type: 'bar',
      barWidth: '90%',
      data: frame.chips.map((volume, index) => ({
        value: volume,
        itemStyle: {
          color: prices[index] <= frame.current_price
            ? 'rgba(239, 68, 68, 0.85)'
            : 'rgba(34, 197, 94, 0.85)',
        },
      })),
      markLine: {
        silent: true,
        symbol: 'none',
        animation: false,
        labelLayout: { hideOverlap: true },
        data: [
          chipLineVisible.price && {
            yAxis: priceIndex,
            lineStyle: { color: '#facc15', width: 1.8, type: 'solid' },
            label: label('现价', '#facc15', 'end'),
          },
          chipLineVisible.avgPrice && {
            yAxis: avgPriceIndex,
            lineStyle: { color: '#60a5fa', width: 1.4, type: 'dashed' },
            label: label('均价', '#60a5fa', 'start'),
          },
          chipLineVisible.cost && {
            yAxis: costIndex,
            lineStyle: { color: '#a78bfa', width: 1.4, type: 'dotted' },
            label: label('均成本', '#a78bfa', 'end'),
          },
          supportIndex >= 0 && chipLineVisible.support && {
            yAxis: supportIndex,
            lineStyle: { color: '#22d3ee', width: 1.8, type: 'solid' },
            label: label('支撑', '#22d3ee', 'start'),
          },
          resistanceIndex >= 0 && chipLineVisible.resistance && {
            yAxis: resistanceIndex,
            lineStyle: { color: '#fb923c', width: 1.8, type: 'solid' },
            label: label('压力', '#fb923c', 'end'),
          },
        ].filter(Boolean),
      },
    }],
  }
}

export function chipSummaryFor(frame, dates, index) {
  return {
    date: dates[index] || '',
    profit: (frame.profit_ratio * 100).toFixed(1),
    loss: ((1 - frame.profit_ratio) * 100).toFixed(1),
    costLow: fmtPrice(frame.cost_low),
    costHigh: fmtPrice(frame.cost_high),
  }
}

export function chipLevelItems(frame, chipLineVisible) {
  const current = frame.current_price
  return [
    { key: 'price', name: '现价', color: '#facc15', value: current, style: 'solid' },
    { key: 'avgPrice', name: '均价', color: '#60a5fa', value: frame.avg_price, style: 'dashed' },
    { key: 'cost', name: '均成本', color: '#a78bfa', value: frame.avg_cost, style: 'dotted' },
    { key: 'support', name: '支撑', color: '#22d3ee', value: frame.support, style: 'solid' },
    { key: 'resistance', name: '压力', color: '#fb923c', value: frame.resistance, style: 'solid' },
  ].map((item) => {
    const valid = item.value != null && Number.isFinite(item.value)
    let delta = ''
    if (valid && item.key !== 'price' && current > 0) {
      const pct = (item.value / current - 1) * 100
      delta = (pct >= 0 ? '+' : '') + pct.toFixed(2) + '%'
    }
    return {
      ...item,
      visible: !!chipLineVisible[item.key],
      detail: valid ? fmtPrice(item.value) : '-',
      delta,
    }
  })
}

export function derivativeOption({ deriv, field, dates, start, end, dashed, unit, series }) {
  const items = series ? [series] : SERIES
  return {
    animation: false,
    backgroundColor: 'transparent',
    legend: {
      data: items.map((item) => item.name),
      top: 0,
      textStyle: { color: '#9ca3af' },
      itemWidth: 14,
      itemHeight: 8,
    },
    tooltip: {
      trigger: 'axis',
      axisPointer: { type: 'cross', label: { backgroundColor: '#1f2937' } },
      backgroundColor: 'rgba(17, 24, 39, 0.95)',
      borderColor: '#374151',
      textStyle: { color: '#e5e7eb' },
      valueFormatter: fmtDerivative,
    },
    axisPointer: { link: [{ xAxisIndex: 'all' }] },
    grid: { left: 76, right: 24, top: 36, bottom: 58 },
    xAxis: {
      type: 'category',
      data: dates,
      boundaryGap: true,
      axisLine: { lineStyle: { color: '#374151' } },
      axisTick: { show: false },
      axisLabel: { color: '#9ca3af', fontSize: 11 },
      splitLine: { show: false },
    },
    yAxis: {
      type: 'value',
      scale: true,
      name: unit,
      nameTextStyle: { color: '#6b7280', fontSize: 11 },
      axisLabel: { color: '#9ca3af', fontSize: 10, formatter: fmtDerivative },
      splitLine: { lineStyle: { color: 'rgba(255, 255, 255, 0.06)' } },
    },
    dataZoom: [
      { type: 'inside', start, end },
      {
        type: 'slider',
        start,
        end,
        height: 16,
        bottom: 2,
        borderColor: '#374151',
        backgroundColor: '#111827',
        fillerColor: 'rgba(59, 130, 246, 0.15)',
        handleStyle: { color: '#3b82f6' },
        textStyle: { color: '#9ca3af' },
      },
    ],
    series: [
      ...items.map((item) => ({
        name: item.name,
        type: 'line',
        data: deriv?.[item.key]?.[field] || [],
        showSymbol: false,
        smooth: false,
        lineStyle: {
          width: dashed ? 1.1 : 1.4,
          color: item.color,
          type: dashed ? 'dashed' : 'solid',
        },
        emphasis: { focus: 'series' },
      })),
      {
        name: '零线',
        type: 'line',
        data: [],
        silent: true,
        showSymbol: false,
        tooltip: { show: false },
        markLine: {
          silent: true,
          symbol: 'none',
          animation: false,
          label: {
            show: true,
            formatter: '0',
            position: 'end',
            color: '#ffffff',
            fontSize: 10,
            fontWeight: 400,
            opacity: 0.8,
          },
          lineStyle: { color: '#ffffff', width: 1, type: 'dashed', opacity: 0.65 },
          data: [{ yAxis: 0 }],
        },
      },
    ],
  }
}

function forecastBaseOption({ chartDates, start, end, series }) {
  return {
    animation: false,
    backgroundColor: 'transparent',
    legend: {
      data: series.map((item) => item.name),
      top: 0,
      textStyle: { color: '#9ca3af' },
      itemWidth: 14,
      itemHeight: 8,
    },
    tooltip: {
      trigger: 'axis',
      axisPointer: { type: 'cross', label: { backgroundColor: '#1f2937' } },
      backgroundColor: 'rgba(17, 24, 39, 0.95)',
      borderColor: '#374151',
      textStyle: { color: '#e5e7eb' },
      valueFormatter: fmtPrice,
    },
    grid: { left: 64, right: 24, top: 54, bottom: 60 },
    xAxis: {
      type: 'category',
      data: chartDates,
      boundaryGap: true,
      axisLine: { lineStyle: { color: '#374151' } },
      axisTick: { show: false },
      axisLabel: { color: '#9ca3af', fontSize: 11 },
      splitLine: { show: false },
    },
    yAxis: {
      type: 'value',
      scale: true,
      name: '均线价格',
      nameTextStyle: { color: '#6b7280', fontSize: 11 },
      axisLabel: { color: '#9ca3af', fontSize: 10, formatter: fmtPrice },
      splitLine: { lineStyle: { color: 'rgba(255, 255, 255, 0.06)' } },
    },
    dataZoom: [
      { type: 'inside', start, end },
      {
        type: 'slider',
        start,
        end,
        height: 16,
        bottom: 2,
        borderColor: '#374151',
        backgroundColor: '#111827',
        fillerColor: 'rgba(250, 204, 21, 0.15)',
        handleStyle: { color: '#facc15' },
        textStyle: { color: '#9ca3af' },
      },
    ],
    series,
  }
}

export function compareOption({ data, dates, start, end, results }) {
  const n = data.bars.length
  const computed = results || compareResults(data)
  const futureLabels = futureDates(data, 3)
  const chartDates = dates.concat(futureLabels)
  const actualSeries = SERIES.map((series, index) => ({
    name: series.name + ' 实际',
    type: 'line',
    data: computed[series.key].ma,
    showSymbol: false,
    smooth: false,
    lineStyle: { width: 1.6, color: series.color },
    emphasis: { focus: 'series' },
    markLine: index === 0 ? {
      silent: true,
      symbol: 'none',
      animation: false,
      label: { show: true, formatter: '当前', position: 'end', color: '#facc15', fontSize: 10 },
      lineStyle: { color: '#facc15', width: 1, type: 'dashed', opacity: 0.7 },
      data: [{ xAxis: data.bars[n - 1].date }],
    } : undefined,
  }))
  const futureSeries = futurePointsSeries(data, computed, n - 1, futureLabels)
  const series = actualSeries
    .concat(predictedLines(data, computed, futureLabels, 1.4, 0.95), [futureSeries])
  return forecastBaseOption({ chartDates, start, end, series })
}

export function compareRows(data, results) {
  const n = data.bars.length
  return SERIES.map((series) => {
    const result = results[series.key]
    const count = result.errors.length
    const mae = count ? result.errors.reduce((sum, error) => sum + error, 0) / count : null
    const rmse = count ? Math.sqrt(result.errors.reduce((sum, error) => sum + error * error, 0) / count) : null
    return {
      name: series.name,
      color: series.color,
      mae: fmtPrice(mae),
      rmse: fmtPrice(rmse),
      count,
      futures: [n, n + 1, n + 2].map((index) => fmtPrice(result.predicted[index])),
    }
  })
}

export function historyRate(payload) {
  return payload.success_rate == null ? '-' : payload.success_rate.toFixed(1) + '%'
}

export function historySummary(payload) {
  return '已评估 ' + payload.evaluated + ' / ' + payload.total + ' 条 · 方向成功 ' + payload.successes +
    ' 条 · MAE ' + fmtPrice(payload.mae) + ' · RMSE ' + fmtPrice(payload.rmse)
}

export function historyRows(payload) {
  const rows = []
  const appendRows = (groups) => {
    (groups || []).forEach((group) => {
      rows.push({
        name: group.name,
        evaluated: group.evaluated,
        successes: group.successes,
        rate: group.success_rate == null ? '-' : group.success_rate.toFixed(1) + '%',
        mae: fmtPrice(group.mae),
      })
    })
  }
  appendRows(payload.by_series)
  appendRows(payload.by_horizon)
  return rows
}

export function historyOption({ payload, data, dates, start, end, results }) {
  const points = payload.points || []
  const byDate = new Map(points.map((point) => [point.date, point]))
  const aligned = dates.map((date) => byDate.get(date) || null)
  const futureLabels = futureDates(data, 3)
  const chartDates = dates.concat(futureLabels)
  const last = data.bars.length - 1
  const computed = results || compareResults(data)
  const futureSeries = futurePointsSeries(data, computed, last, futureLabels)
  const actualSeries = SERIES.map((series) => ({
    name: series.name + ' 实际',
    type: 'line',
    data: aligned.map((point) => point ? point[series.key + '_actual'] : null).concat([null, null, null]),
    showSymbol: false,
    smooth: false,
    lineStyle: { width: 1.6, color: series.color },
    emphasis: { focus: 'series' },
  }))
  const predictedSeries = SERIES.map((series) => {
    const result = computed[series.key]
    const values = aligned.map((point) => point ? point[series.key + '_pred'] : null)
    const realLast = aligned[last] ? aligned[last][series.key + '_actual'] : result.ma[last]
    values[last] = Number.isFinite(realLast) ? realLast : result.ma[last]
    values.push(result.predicted[last + 1], result.predicted[last + 2], result.predicted[last + 3])
    return {
      name: series.name + ' 预测',
      type: 'line',
      data: values,
      showSymbol: false,
      smooth: false,
      lineStyle: { width: 1.4, color: series.color, type: 'dashed', opacity: 0.95 },
      emphasis: { focus: 'series' },
    }
  })
  const series = actualSeries.concat(predictedSeries, [futureSeries])
  return forecastBaseOption({ chartDates, start, end, series })
}
