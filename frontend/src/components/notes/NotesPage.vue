<script setup>
import { computed, onMounted } from 'vue'
import {
  addNote,
  deleteNote,
  enterEditMode,
  loadNotes,
  noteById,
  notePreviews,
  notes,
  refreshNotes,
  saveNotePinLimit,
  selectNote,
  toggleNotePin,
} from '../../stores/notes'
import { toggleNotesSidebar, ui } from '../../stores/ui'
import { fmtNoteTime, noteContentToHtml } from '../../utils/noteHtml'
import NoteEditor from './NoteEditor.vue'

const previews = computed(() => notePreviews())
const currentNote = computed(() => noteById(notes.currentId))
const sidebarLabel = computed(() => (ui.notesSidebarCollapsed ? '展开边栏' : '收起边栏'))
const noteCountText = computed(() => {
  if (notes.loading) return '正在加载笔记…'
  if (!notes.items.length) return '暂无笔记'
  const pinned = notes.items.filter((note) => note.pinned).length
  return '共 ' + notes.items.length + ' 篇 · 置顶 ' + pinned + ' / ' + notes.pinLimit
})
function noteSymbolLabel(note) {
  if (!note || !note.symbol) return ''
  const name = String(note.symbol_name || '').trim()
  return name && name !== note.symbol ? note.symbol + ' ' + name : note.symbol
}

const viewMeta = computed(() => {
  const note = currentNote.value
  if (!note) return ''
  let text = '创建于 ' + fmtNoteTime(note.created_at) + ' · 更新于 ' + fmtNoteTime(note.updated_at)
  if (note.symbol) text += ' · 关联 ' + noteSymbolLabel(note)
  return text
})

function onNoteClick(id) {
  selectNote(id)
}

function onPinClick(note) {
  toggleNotePin(note.id, !note.pinned)
}

async function onPinLimitChange(event) {
  const ok = await saveNotePinLimit(event.target.value)
  if (!ok) event.target.value = notes.pinLimit
}

onMounted(() => {
  if (!notes.loaded) loadNotes()
})
</script>

<template>
  <main id="notesMain">
    <section class="panel notes-page">
      <div class="notes-head">
        <div>
          <h2>心得铁律</h2>
          <p class="hint">记录交易心得与纪律 · 内容保存在本地 SQLite 数据库 · 支持富文本样式与嵌入图片 · 可新增、修改、删除</p>
        </div>
        <div class="notes-actions">
          <label class="pin-limit" title="可置顶的笔记数量">置顶数 <input id="notePinLimit" type="number" min="0" max="50" step="1" :value="notes.pinLimit" @change="onPinLimitChange"></label>
          <button id="noteSidebarToggle" class="ghost" type="button" @click="toggleNotesSidebar">{{ sidebarLabel }}</button>
          <button id="noteNew" type="button" :disabled="notes.busy" @click="addNote">新建笔记</button>
          <button id="noteRefresh" class="ghost" type="button" @click="refreshNotes">刷新</button>
        </div>
      </div>
      <div class="status notes-status" :class="notes.statusKind">{{ notes.status }}</div>
      <div id="notesLayout" class="notes-layout" :class="{ 'sidebar-collapsed': ui.notesSidebarCollapsed }">
        <aside class="notes-sidebar">
          <div id="noteCount" class="hint notes-count">{{ noteCountText }}</div>
          <div id="noteList" class="note-list">
            <template v-if="previews.length">
              <div v-for="note in previews" :key="note.id" class="note-item-wrap">
                <button
                  type="button"
                  class="note-item"
                  :class="{ pinned: note.pinned, active: note.id === notes.currentId }"
                  @click="onNoteClick(note.id)"
                >
                  <span class="note-item-title">{{ note.title || '未命名笔记' }} <span v-if="note.symbol" class="tag">{{ noteSymbolLabel(note) }}</span></span>
                  <span class="note-item-preview">{{ note.preview }}</span>
                  <span class="note-item-time">{{ fmtNoteTime(note.updated_at) }}</span>
                </button>
                <button
                  type="button"
                  class="ghost note-pin"
                  :class="{ active: note.pinned }"
                  :title="note.pinned ? '取消置顶' : '置顶'"
                  @click.stop="onPinClick(note)"
                >{{ note.pinned ? '★' : '☆' }}</button>
              </div>
            </template>
            <div v-else class="notes-list-empty">还没有笔记</div>
          </div>
        </aside>
        <div class="notes-editor">
          <div v-if="notes.mode === 'empty'" id="noteEmpty" class="notes-empty">暂无笔记，点击“新建笔记”开始记录。</div>
          <div v-else-if="notes.mode === 'view' && currentNote" id="noteView" class="note-view">
            <div class="note-view-head">
              <h3 id="noteViewTitle">{{ currentNote.title || '未命名笔记' }}</h3>
              <div class="note-view-actions">
                <button id="noteEdit" class="ghost" type="button" @click="enterEditMode(currentNote)">编辑</button>
                <button id="noteViewDelete" class="danger" type="button" @click="deleteNote">删除</button>
              </div>
            </div>
            <div id="noteViewMeta" class="hint note-view-meta">{{ viewMeta }}</div>
            <div id="noteViewContent" class="note-view-content" v-html="noteContentToHtml(notes.html)"></div>
          </div>
          <NoteEditor v-else-if="notes.mode === 'edit'" />
        </div>
      </div>
    </section>
  </main>
</template>
