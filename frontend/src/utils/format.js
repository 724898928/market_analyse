export function fmtPrice(value) {
  if (value == null || !Number.isFinite(value)) return '-'
  return Number(Number(value).toFixed(4)).toString()
}

export function fmtDerivative(value) {
  if (value == null || !Number.isFinite(value)) return '-'
  const abs = Math.abs(value)
  if (abs === 0) return '0'
  if (abs >= 1000 || abs < 0.0001) return value.toExponential(3)
  return Number(value.toPrecision(5)).toString()
}

export function fmtCompact(value) {
  if (value == null || !Number.isFinite(value)) return '-'
  const abs = Math.abs(value)
  if (abs >= 1e8) return `${(value / 1e8).toFixed(2)}亿`
  if (abs >= 1e4) return `${(value / 1e4).toFixed(2)}万`
  return Number(value.toFixed(0)).toString()
}

export function fmtQuoteTime(value) {
  if (!value) return '-'
  const text = String(value)
  if (/^\d{14}$/.test(text)) {
    return `${text.slice(0, 4)}-${text.slice(4, 6)}-${text.slice(6, 8)} ${text.slice(8, 10)}:${text.slice(10, 12)}:${text.slice(12, 14)}`
  }
  return text
}

export function movingAverage(values, window) {
  const result = []
  let sum = 0
  for (let index = 0; index < values.length; index += 1) {
    sum += values[index]
    if (index >= window) sum -= values[index - window]
    result.push(index >= window - 1 ? Number((sum / window).toFixed(4)) : null)
  }
  return result
}

export function defaultStart(length) {
  if (length <= 150) return 0
  return Math.max(0, 100 - (150 / length) * 100)
}
