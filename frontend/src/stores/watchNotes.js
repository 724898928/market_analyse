import { reactive } from 'vue'
import { api } from '../api/client'

export const watchNotes = reactive({
  visible: false,
  symbol: '',
  name: '',
  title: '',
  items: [],
  status: '',
  statusKind: '',
  loading: false,
  editingId: null,
  editTitle: '',
  editContent: '',
})

export function setWatchNoteStatus(message, kind = '') {
  watchNotes.status = message
  watchNotes.statusKind = kind
}

export async function loadWatchNotes() {
  if (!watchNotes.symbol) return
  watchNotes.loading = true
  try {
    const data = await api.notes(watchNotes.symbol)
    watchNotes.items = data.items || []
  } catch (error) {
    watchNotes.items = []
    setWatchNoteStatus(`加载失败：${error.message}`, 'error')
  } finally {
    watchNotes.loading = false
  }
}

export async function openWatchNotes(symbol, name = '') {
  watchNotes.symbol = symbol
  watchNotes.name = String(name || '').trim()
  watchNotes.visible = true
  watchNotes.editingId = null
  watchNotes.editTitle = ''
  watchNotes.editContent = ''
  setWatchNoteStatus('')
  await loadWatchNotes()
}

export function closeWatchNotes() {
  watchNotes.visible = false
  watchNotes.name = ''
}

export async function addWatchNote(title, content) {
  if (!watchNotes.symbol) return false
  try {
    await api.addNote({ title, content, symbol: watchNotes.symbol, symbol_name: watchNotes.name })
    await loadWatchNotes()
    setWatchNoteStatus('已添加笔记', 'ok')
    return true
  } catch (error) {
    setWatchNoteStatus(`添加失败：${error.message}`, 'error')
    return false
  }
}

export function startWatchNoteEdit(note) {
  watchNotes.editingId = note.id
  watchNotes.editTitle = note.title || ''
  watchNotes.editContent = note.content || ''
}

export function cancelWatchNoteEdit() {
  watchNotes.editingId = null
  watchNotes.editTitle = ''
  watchNotes.editContent = ''
}

export async function saveWatchNote(note) {
  if (watchNotes.editingId == null) return false
  try {
    await api.updateNote({
      id: note.id,
      title: watchNotes.editTitle,
      content: watchNotes.editContent,
    })
    cancelWatchNoteEdit()
    await loadWatchNotes()
    setWatchNoteStatus('已保存笔记', 'ok')
    return true
  } catch (error) {
    setWatchNoteStatus(`保存失败：${error.message}`, 'error')
    return false
  }
}

export async function deleteWatchNote(note) {
  if (!window.confirm(`确定删除「${note.title || '未命名笔记'}」？`)) return false
  try {
    await api.removeNote(note.id)
    if (watchNotes.editingId === note.id) cancelWatchNoteEdit()
    await loadWatchNotes()
    setWatchNoteStatus('已删除笔记', 'ok')
    return true
  } catch (error) {
    setWatchNoteStatus(`删除失败：${error.message}`, 'error')
    return false
  }
}
