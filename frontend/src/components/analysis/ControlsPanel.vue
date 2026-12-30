<script setup>
import { ref } from 'vue'
import { market } from '../../stores/market'

const emit = defineEmits(['load', 'auto-change'])

const autoRefresh = ref(false)

function changeAuto(event) {
  autoRefresh.value = event.target.checked
  emit('auto-change', autoRefresh.value)
}
</script>

<template>
  <section class="panel controls">
    <label>股票名称和代码
      <input v-model="market.controls.symbol" placeholder="贵州茅台 / 600519 / sh600000 / 腾讯控股 / AAPL" autocomplete="off" @keydown.enter="emit('load')">
    </label>
    <label>数据源
      <select v-model="market.controls.source">
        <option value="auto">自动（同花顺优先）</option>
        <option value="ths">同花顺</option>
        <option value="tencent">腾讯行情</option>
        <option value="eastmoney">东方财富</option>
      </select>
    </label>
    <label>K线周期
      <select v-model="market.controls.period">
        <option value="101">日K</option>
        <option value="102">周K</option>
        <option value="103">月K</option>
        <option value="60">60分钟</option>
        <option value="30">30分钟</option>
        <option value="15">15分钟</option>
        <option value="5">5分钟</option>
        <option value="1">1分钟</option>
      </select>
    </label>
    <label>复权方式
      <select v-model="market.controls.adjust">
        <option value="1">前复权</option>
        <option value="0">不复权</option>
        <option value="2">后复权</option>
      </select>
    </label>
    <label>K线数量
      <input v-model.number="market.controls.limit" type="number" min="10" max="2000" step="10">
    </label>
    <label>平滑窗口
      <input v-model.number="market.controls.smooth" type="number" min="1" max="60" step="1" title="1 表示不额外平滑；大于 1 时对均线再做简单移动平均再求导">
    </label>
    <label>时间变量
      <select v-model="market.controls.mode">
        <option value="time">真实时间间隔</option>
        <option value="trading">交易时间（剔除休市）</option>
        <option value="index">K线序号</option>
      </select>
    </label>
    <button type="button" :disabled="market.loading" @click="emit('load')">获取行情</button>
    <label class="checkbox"><input type="checkbox" :checked="autoRefresh" @change="changeAuto"> 自动刷新（15秒）</label>
  </section>
</template>
