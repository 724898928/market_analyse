<script setup>
import { nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import {
  watchNotes,
  addWatchNote,
  cancelWatchNoteEdit,
  closeWatchNotes,
  deleteWatchNote,
  saveWatchNote,
  setWatchNoteStatus,
  startWatchNoteEdit,
} from '../../stores/watchNotes'
import { fmtNoteTime, noteContentToHtml } from '../../utils/noteHtml'

const newTitle = ref('')
const newContent = ref('')
const adding = ref(false)
const contentInput = ref(null)

const modalTitle = () => {
  if (!watchNotes.symbol) return '股票笔记'
  const name = watchNotes.name ? `${watchNotes.name}（${watchNotes.symbol}）` : watchNotes.symbol
  return `${name} 的笔记`
}

function onKeydown(event) {
  if (event.key === 'Escape' && watchNotes.visible) closeWatchNotes()
}

onMounted(() => window.addEventListener('keydown', onKeydown))
onUnmounted(() => window.removeEventListener('keydown', onKeydown))

watch(() => watchNotes.visible, (visible) => {
  if (!visible) return
  newTitle.value = ''
  newContent.value = ''
  nextTick(() => contentInput.value && contentInput.value.focus())
})

async function handleAdd() {
  const content = newContent.value.trim()
  if (!content) {
    setWatchNoteStatus('请输入笔记内容', 'error')
    return
  }
  adding.value = true
  try {
    const ok = await addWatchNote(newTitle.value.trim(), content)
    if (ok) {
      newTitle.value = ''
      newContent.value = ''
    }
  } finally {
    adding.value = false
  }
}

async function handleSave(note) {
  if (!watchNotes.editContent.trim()) {
    setWatchNoteStatus('笔记内容不能为空', 'error')
    return
  }
  await saveWatchNote(note)
}
</script>

<template>
  <div v-if="watchNotes.visible" class="modal-overlay" @click.self="closeWatchNotes">
    <div class="modal" role="dialog" aria-modal="true">
      <div class="modal-head">
        <h3>{{ modalTitle() }}</h3>
        <button class="ghost" type="button" @click="closeWatchNotes">关闭</button>
      </div>
      <div class="status" :class="watchNotes.statusKind">{{ watchNotes.status }}</div>
      <div class="watch-note-list">
        <template v-if="watchNotes.items.length">
          <div v-for="note in watchNotes.items" :key="note.id" class="watch-note-item">
            <template v-if="watchNotes.editingId === note.id">
              <input v-model="watchNotes.editTitle" class="watch-note-edit-title" maxlength="120">
              <textarea v-model="watchNotes.editContent" class="watch-note-edit-content"></textarea>
              <div class="watch-note-edit-actions">
                <button class="ghost" type="button" @click="cancelWatchNoteEdit">取消</button>
                <button type="button" @click="handleSave(note)">保存</button>
              </div>
            </template>
            <template v-else>
              <div class="watch-note-item-head">
                <span class="watch-note-item-title">{{ note.title || '未命名笔记' }}</span>
                <span class="watch-note-actions">
                  <button class="ghost watch-note-action" type="button" @click="startWatchNoteEdit(note)">编辑</button>
                  <button class="ghost watch-note-action" type="button" @click="deleteWatchNote(note)">删除</button>
                </span>
              </div>
              <div class="watch-note-item-time">{{ fmtNoteTime(note.updated_at) }}</div>
              <div class="watch-note-item-body" v-html="noteContentToHtml(note.content)"></div>
            </template>
          </div>
        </template>
        <div v-else class="watch-note-empty">还没有笔记，在下方添加第一条</div>
      </div>
      <div class="watch-note-form">
        <label>标题（可选）
          <input v-model="newTitle" maxlength="120" placeholder="留空则自动生成" autocomplete="off">
        </label>
        <label>内容
          <textarea ref="contentInput" v-model="newContent" placeholder="写下这只股票的观察、计划与复盘…"></textarea>
        </label>
        <button type="button" :disabled="adding" @click="handleAdd">添加笔记</button>
      </div>
    </div>
  </div>
</template>
