<script setup>
import { computed } from 'vue'
import { ui, toggleAnalysisSidebar, toggleAnalysisPanel } from '../../stores/ui'

const menus = [
  { key: 'watch', label: '自选股' },
  { key: 'leaders', label: '每日龙头股' },
]

const collapseLabel = computed(() => (ui.analysisSidebarCollapsed ? '展开菜单' : '收起菜单'))

function arrowFor(key) {
  return ui.analysisPanelVisible[key] ? '▾' : '▸'
}
</script>

<template>
  <aside class="analysis-sidebar">
    <div class="side-head">
      <h3>数据面板</h3>
    </div>
    <button
      v-for="menu in menus"
      :key="menu.key"
      class="side-menu-item"
      type="button"
      :aria-expanded="ui.analysisPanelVisible[menu.key] ? 'true' : 'false'"
      @click="toggleAnalysisPanel(menu.key)"
    >
      <span class="side-arrow">{{ arrowFor(menu.key) }}</span><span>{{ menu.label }}</span>
    </button>
  </aside>
  <div class="analysis-content">
    <div class="analysis-toolbar">
      <button
        class="side-collapse"
        type="button"
        :aria-expanded="ui.analysisSidebarCollapsed ? 'false' : 'true'"
        title="收起/展开侧边菜单"
        @click="toggleAnalysisSidebar"
      >{{ collapseLabel }}</button>
    </div>
    <slot />
  </div>
</template>
