import { reactive } from 'vue'
import { api } from '../api/client'

export const leaders = reactive({
  page: 1,
  pageSize: 10,
  total: 0,
  pages: 0,
  loading: false,
  view: 'list',
  industry: '',
  data: null,
  taskLoading: false,
  taskData: null,
  taskPage: 1,
  taskPageSize: 10,
  filters: { ma5: 'up', ma10: 'down', ma20: 'down' },
})

export async function loadLeaders(page = leaders.page) {
  if (leaders.loading) return
  leaders.loading = true
  try {
    const data = await api.leaders({
      page,
      page_size: leaders.pageSize,
      industry: leaders.industry,
    })
    leaders.data = data
    leaders.page = data.page || page
    leaders.pages = data.pages || 0
    leaders.total = data.total || 0
    return data
  } catch (error) {
    leaders.data = { items: [], industries: [], error: error.message }
    return null
  } finally {
    leaders.loading = false
  }
}

export async function loadTask(force = false) {
  if (leaders.taskLoading) return
  if (!force && leaders.taskData) return leaders.taskData
  leaders.taskLoading = true
  try {
    const data = await api.task()
    leaders.taskData = data
    leaders.taskPage = 1
    return data
  } catch (error) {
    leaders.taskData = { items: [], total: 0, error: error.message }
    return null
  } finally {
    leaders.taskLoading = false
  }
}

export function setLeaderView(view) {
  leaders.view = view
  if (view === 'task') loadTask()
}

export { api }
