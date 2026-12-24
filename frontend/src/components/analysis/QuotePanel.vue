<script setup>
import { computed } from 'vue'
import { market } from '../../stores/market'
import { fmtCompact, fmtPrice, fmtQuoteTime } from '../../utils/format'
import { DOWN, UP } from '../../utils/constants'

const quote = computed(() => {
  const data = market.data
  return data && data.quote && data.quote.price != null ? data.quote : null
})

const name = computed(() => (quote.value && quote.value.name) || (market.data && market.data.name) || '-')
const code = computed(() => (quote.value && quote.value.code) || (market.data && market.data.symbol) || '-')
const priceText = computed(() => (quote.value ? fmtPrice(quote.value.price) : '-'))

const up = computed(() => {
  if (!quote.value) return true
  return ((quote.value.change_pct ?? quote.value.change ?? 0) >= 0)
})

const color = computed(() => (up.value ? UP : DOWN))

const changeText = computed(() => {
  if (!quote.value || quote.value.change == null) return '-'
  const pct = quote.value.change_pct
  const pctText = pct == null ? '' : `  ${pct >= 0 ? '+' : ''}${pct.toFixed(2)}%`
  return `${up.value ? '+' : ''}${fmtPrice(quote.value.change)}${pctText}`
})

const meta = computed(() => {
  if (!quote.value) return []
  const item = quote.value
  return [
    ['今开', fmtPrice(item.open)],
    ['最高', fmtPrice(item.high)],
    ['最低', fmtPrice(item.low)],
    ['昨收', fmtPrice(item.prev_close)],
    ['成交量', fmtCompact(item.volume)],
    ['成交额', fmtCompact(item.amount)],
    ['更新', (market.data && market.data.fetched_at) || fmtQuoteTime(item.time)],
    ['行情', item.delayed ? '延迟' : '实时'],
  ]
})
</script>

<template>
  <section class="panel quote" :class="{ hidden: !quote }">
    <div class="quote-name">
      <span>{{ name }}</span>
      <span class="tag">{{ code }}</span>
    </div>
    <div class="quote-price" :style="{ color }">{{ priceText }}</div>
    <div class="quote-change" :style="{ color }">{{ changeText }}</div>
    <div class="quote-meta">
      <span v-for="entry in meta" :key="entry[0]"><em>{{ entry[0] }}</em>{{ entry[1] }}</span>
    </div>
  </section>
</template>
