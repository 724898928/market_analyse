import { reactive } from 'vue'
import { api } from '../api/client'
import { notePreviewText } from '../utils/noteHtml'

export const notes = reactive({
  items: [],
  currentId: null,
  pinLimit: 5,
  loaded: false,
  loading: false,
  dirty: false,
  busy: false,
  status: '',
  statusKind: '',
  mode: 'empty',
  title: '',
  html: '',
})

export function setNoteStatus(message, kind = '') {
  notes.status = message
  notes.statusKind = kind
}

export function sortNotes() {
  notes.items.sort((left, right) => {
    if (!!right.pinned !== !!left.pinned) return right.pinned ? 1 : -1
    if (left.pinned && right.pinned && left.pin_order !== right.pin_order) return left.pin_order - right.pin_order
    return String(right.updated_at || '').localeCompare(String(left.updated_at || ''))
  })
}

export function noteById(id) {
  return notes.items.find((item) => item.id === id) || null
}

export function notePreviews(items = notes.items) {
  return items.map((item) => ({ ...item, preview: notePreviewText(item.content) }))
}

export async function loadNotes(selectId = null) {
  if (notes.loading) return
  notes.loading = true
  setNoteStatus('正在加载笔记…', 'loading')
  try {
    const data = await api.notes()
    notes.items = Array.isArray(data.items) ? data.items : []
    notes.pinLimit = Number(data.pin_limit) || 0
    notes.loaded = true
    sortNotes()
    const target = selectId == null ? notes.currentId : selectId
    if (target != null && noteById(target)) {
      selectNote(target, true)
    } else if (notes.items.length) {
      selectNote(notes.items[0].id, true)
    } else {
      notes.currentId = null
      notes.dirty = false
      notes.mode = 'empty'
    }
    setNoteStatus(notes.items.length ? `已加载 ${notes.items.length} 篇笔记` : '暂无笔记', '')
  } catch (error) {
    setNoteStatus(`笔记加载失败：${error.message}`, 'error')
  } finally {
    notes.loading = false
  }
}

export function selectNote(id, force = false) {
  if (!force && notes.dirty && notes.currentId !== id && !window.confirm('当前笔记有未保存的修改，确定切换吗？')) return
  const note = noteById(id)
  if (!note) return
  notes.currentId = id
  notes.dirty = false
  notes.title = note.title || ''
  notes.html = String(note.content || '')
  notes.mode = 'view'
}

export function enterEditMode(note, isNew = false) {
  notes.currentId = note.id
  notes.title = note.title || ''
  notes.html = String(note.content || '')
  notes.mode = 'edit'
  notes.dirty = isNew
}

export async function addNote() {
  if (notes.busy) return
  if (notes.dirty && !window.confirm('当前笔记有未保存的修改，确定放弃并新建吗？')) return
  notes.busy = true
  setNoteStatus('正在新建笔记…', 'loading')
  try {
    const note = await api.addNote({ title: '新的心得', content: '' })
    notes.items.unshift(note)
    sortNotes()
    notes.loaded = true
    notes.dirty = false
    enterEditMode(note, true)
    setNoteStatus('已新建笔记，编辑后请点击保存', 'ok')
  } catch (error) {
    setNoteStatus(`新建笔记失败：${error.message}`, 'error')
  } finally {
    notes.busy = false
  }
}

export async function saveNote(html, title = notes.title) {
  const id = notes.currentId
  if (id == null || notes.busy) return
  notes.busy = true
  setNoteStatus('正在保存…', 'loading')
  try {
    const note = await api.updateNote({ id, title, content: html })
    if (!note) throw new Error('笔记不存在或已被删除')
    const index = notes.items.findIndex((item) => item.id === id)
    if (index >= 0) notes.items[index] = note
    sortNotes()
    notes.dirty = false
    notes.title = note.title
    notes.html = String(note.content || '')
    notes.mode = 'view'
    setNoteStatus('已保存到数据库', 'ok')
  } catch (error) {
    setNoteStatus(`保存失败：${error.message}`, 'error')
  } finally {
    notes.busy = false
  }
}

export async function deleteNote() {
  const note = noteById(notes.currentId)
  if (!note || notes.busy) return
  if (!window.confirm(`确定删除「${note.title || '未命名笔记'}」？该操作不可恢复。`)) return
  notes.busy = true
  setNoteStatus('正在删除…', 'loading')
  try {
    await api.removeNote(note.id)
    notes.items = notes.items.filter((item) => item.id !== note.id)
    notes.currentId = null
    notes.dirty = false
    notes.mode = notes.items.length ? 'view' : 'empty'
    if (notes.items.length) selectNote(notes.items[0].id, true)
    setNoteStatus('已删除笔记', 'ok')
  } catch (error) {
    setNoteStatus(`删除失败：${error.message}`, 'error')
  } finally {
    notes.busy = false
  }
}

export async function refreshNotes() {
  if (notes.loading) return
  if (notes.dirty && !window.confirm('当前笔记有未保存的修改，刷新后将丢失，确定继续吗？')) return
  notes.dirty = false
  await loadNotes(notes.currentId)
}

export async function toggleNotePin(id, pinned) {
  try {
    const result = await api.pinNote({ id, pinned })
    setNoteStatus(`${pinned ? '已置顶' : '已取消置顶'}笔记（${result.pinned_count} / ${result.pin_limit}）`, 'ok')
    await loadNotes(notes.currentId)
  } catch (error) {
    setNoteStatus(`置顶操作失败：${error.message}`, 'error')
  }
}

export async function saveNotePinLimit(limit) {
  const value = Number(limit)
  if (!Number.isInteger(value) || value < 0 || value > 50) {
    setNoteStatus('置顶数量需为 0 到 50 的整数', 'error')
    return false
  }
  try {
    const result = await api.setNotePinLimit(value)
    notes.pinLimit = result.pin_limit
    await loadNotes(notes.currentId)
    setNoteStatus(`已设置置顶数量为 ${result.pin_limit}`, 'ok')
    return true
  } catch (error) {
    setNoteStatus(`设置置顶数量失败：${error.message}`, 'error')
    return false
  }
}
