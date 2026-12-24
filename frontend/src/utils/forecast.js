import { MOMENTUM_DECAY, SERIES } from './constants'
import { movingAverage } from './format'

export function momentumChange(closes, ma, index, horizon) {
  if (index <= 0 || !Number.isFinite(ma[index]) || !Number.isFinite(ma[index - 1])) return null
  const maChange = ma[index] - ma[index - 1]
  const closeChange = closes[index] - closes[index - 1]
  const damping = maChange * closeChange > 0 ? 1 : 0.3
  return maChange * horizon * MOMENTUM_DECAY * damping
}

export function futureDates(data, count) {
  const last = data.bars[data.bars.length - 1]
  const period = String(data.period || '101')
  const pad = (value) => String(value).padStart(2, '0')
  const result = []
  if (['1', '5', '15', '30', '60'].includes(period)) {
    const minutes = Number(period)
    for (let index = 1; index <= count; index += 1) {
      const date = new Date(last.t + minutes * 60000 * index)
      result.push(`${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`)
    }
    return result
  }
  const parts = String(last.date || '').slice(0, 10).split('-').map(Number)
  if (parts.length !== 3 || parts.some((value) => !Number.isFinite(value))) {
    for (let index = 1; index <= count; index += 1) result.push(`预测+${index}`)
    return result
  }
  let year = parts[0]
  let month = parts[1] - 1
  let day = parts[2]
  for (let index = 1; index <= count; index += 1) {
    const cursor = new Date(Date.UTC(year, month, day))
    if (period === '103') {
      month += 1
      if (month > 11) {
        month = 0
        year += 1
      }
      day = Math.min(day, new Date(Date.UTC(year, month + 1, 0)).getUTCDate())
    } else if (period === '102') {
      cursor.setUTCDate(cursor.getUTCDate() + 7)
      year = cursor.getUTCFullYear()
      month = cursor.getUTCMonth()
      day = cursor.getUTCDate()
    } else {
      do {
        cursor.setUTCDate(cursor.getUTCDate() + 1)
      } while (cursor.getUTCDay() === 0 || cursor.getUTCDay() === 6)
      year = cursor.getUTCFullYear()
      month = cursor.getUTCMonth()
      day = cursor.getUTCDate()
    }
    result.push(`${year}-${pad(month + 1)}-${pad(day)}`)
  }
  return result
}

export function compareSeries(data, series) {
  const count = data.bars.length
  const closes = data.bars.map((bar) => bar.close)
  const ma = movingAverage(closes, series.window)
  const predicted = new Array(count + 3).fill(null)
  const errors = []
  for (let index = 0; index < count - 1; index += 1) {
    if (!Number.isFinite(ma[index]) || !Number.isFinite(ma[index + 1])) continue
    const change = momentumChange(closes, ma, index, 1)
    if (change == null) continue
    const value = ma[index] + change
    predicted[index + 1] = value
    errors.push(Math.abs(value - ma[index + 1]))
  }
  const last = count - 1
  if (Number.isFinite(ma[last])) {
    for (let horizon = 1; horizon <= 3; horizon += 1) {
      const change = momentumChange(closes, ma, last, horizon)
      if (change != null) predicted[last + horizon] = ma[last] + change
    }
  }
  return { ma, predicted, errors }
}

export function compareResults(data) {
  const results = {}
  SERIES.forEach((series) => {
    results[series.key] = compareSeries(data, series)
  })
  return results
}

export function futurePointsSeries(data, results, lastIndex, labels) {
  const points = []
  const symbols = ['circle', 'diamond', 'triangle']
  SERIES.forEach((series, seriesIndex) => {
    for (let horizon = 1; horizon <= 3; horizon += 1) {
      const value = results[series.key].predicted[lastIndex + horizon]
      if (!Number.isFinite(value)) continue
      points.push({
        name: `${series.name} ${labels[horizon - 1]}`,
        value: [labels[horizon - 1], value],
        symbol: symbols[seriesIndex],
        symbolSize: 10,
        itemStyle: { color: '#facc15', borderColor: '#111827', borderWidth: 1 },
        label: { show: false },
      })
    }
  })
  return {
    name: '未来预测',
    type: 'scatter',
    data: points,
    emphasis: { focus: 'series', scale: 1.4 },
    z: 10,
  }
}
