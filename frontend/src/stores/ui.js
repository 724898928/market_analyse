import { reactive } from 'vue'

function readFlag(key, fallback) {
  try {
    return localStorage.getItem(key) === '1' ? true : localStorage.getItem(key) === '0' ? false : fallback
  } catch (error) {
    return fallback
  }
}

export const ui = reactive({
  page: 'analysis',
  status: '准备加载行情数据…',
  statusKind: '',
  notesSidebarCollapsed: readFlag('notesSidebarCollapsed', false),
  analysisSidebarCollapsed: readFlag('analysisSidebarCollapsed', false),
  analysisPanelVisible: {
    watch: readFlag('watchPanelOpen', true),
    leaders: readFlag('leadersPanelOpen', true),
  },
})

export function setStatus(message, kind = '') {
  ui.status = message
  ui.statusKind = kind
}

export function persistFlag(key, value) {
  try {
    localStorage.setItem(key, value ? '1' : '0')
  } catch (error) {
  }
}

export function persistPanel(key, visible) {
  try {
    localStorage.setItem(key, visible ? 'open' : 'closed')
  } catch (error) {
  }
}

export function toggleAnalysisSidebar() {
  ui.analysisSidebarCollapsed = !ui.analysisSidebarCollapsed
  persistFlag('analysisSidebarCollapsed', ui.analysisSidebarCollapsed)
  window.dispatchEvent(new Event('resize'))
}

export function toggleNotesSidebar() {
  ui.notesSidebarCollapsed = !ui.notesSidebarCollapsed
  persistFlag('notesSidebarCollapsed', ui.notesSidebarCollapsed)
  window.dispatchEvent(new Event('resize'))
}

export function toggleAnalysisPanel(key) {
  if (!(key in ui.analysisPanelVisible)) return
  ui.analysisPanelVisible[key] = !ui.analysisPanelVisible[key]
  persistPanel(key === 'watch' ? 'watchPanelOpen' : 'leadersPanelOpen', ui.analysisPanelVisible[key])
  window.dispatchEvent(new Event('resize'))
}
