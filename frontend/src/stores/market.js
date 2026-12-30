import { reactive } from 'vue'
import { api } from '../api/client'
import { defaultStart } from '../utils/format'
import { setStatus } from './ui'

export const market = reactive({
  controls: {
    symbol: 'sh600000',
    source: 'auto',
    period: '101',
    adjust: '1',
    limit: 300,
    smooth: 1,
    mode: 'time',
  },
  data: null,
  history: null,
  loading: false,
  loaded: false,
  autoTimer: null,
  volumeCollapsed: false,
  zoom: { key: '', start: 0, end: 100 },
  historySeq: 0,
})

export function zoomStartFor(data) {
  const key = `${data.symbol}|${data.period}|${data.mode}`
  if (market.zoom.key === key) return market.zoom.start
  return defaultStart(data.bars.length)
}

export function zoomEndFor(data) {
  const key = `${data.symbol}|${data.period}|${data.mode}`
  return market.zoom.key === key ? market.zoom.end : 100
}

export function rememberZoom(data, start, end) {
  market.zoom = {
    key: `${data.symbol}|${data.period}|${data.mode}`,
    start: Number(start) || 0,
    end: Number(end) || 100,
  }
}

export async function loadMarket(symbolOverride) {
  if (market.loading) return
  const symbol = String(symbolOverride ?? market.controls.symbol).trim()
  if (!symbol) {
    setStatus('请输入股票名称或代码', 'error')
    return
  }
  market.controls.symbol = symbol
  market.loading = true
  setStatus('正在获取行情数据…', 'loading')
  try {
    const data = await api.kline({
      symbol,
      source: market.controls.source,
      period: market.controls.period,
      adjust: market.controls.adjust,
      limit: market.controls.limit || 300,
      smooth: market.controls.smooth || 1,
      mode: market.controls.mode,
    })
    market.data = data
    market.loaded = true
    if (data.symbol) market.controls.symbol = data.symbol
    const labels = {
      ths: '同花顺行情接口',
      tencent: '腾讯行情接口',
      eastmoney: '东方财富行情接口',
    }
    const source = labels[data.source] || data.source
    const quoteNote = data.quote ? '' : ' · 实时报价暂不可用'
    const adjustNote = data.adjust_note ? ` · ${data.adjust_note}` : ''
    setStatus(
      `已加载 ${data.name}（${data.symbol}） · ${data.period_label} · ${data.bars.length} 根K线 · 数据源：${source}${adjustNote}${quoteNote}`,
      'ok',
    )
    loadHistory(data)
    return data
  } catch (error) {
    setStatus(`加载失败：${error.message}`, 'error')
    return null
  } finally {
    market.loading = false
  }
}

export async function loadHistory(data = market.data) {
  if (!data) return
  const seq = ++market.historySeq
  try {
    const result = await api.predictions({
      symbol: data.symbol,
      period: data.period,
      source: data.source,
      mode: data.mode,
      limit: 160,
    })
    if (seq !== market.historySeq) return
    market.history = result
  } catch (error) {
    if (seq === market.historySeq) market.history = null
  }
}

export function toggleVolume() {
  market.volumeCollapsed = !market.volumeCollapsed
  window.dispatchEvent(new Event('resize'))
}

export function updateAutoRefresh(enabled, onTick) {
  if (market.autoTimer) {
    clearInterval(market.autoTimer)
    market.autoTimer = null
  }
  if (enabled) market.autoTimer = setInterval(onTick, 15_000)
}
