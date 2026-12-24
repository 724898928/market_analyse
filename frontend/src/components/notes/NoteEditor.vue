<script setup>
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import {
  deleteNote,
  noteById,
  notes,
  saveNote,
  selectNote,
  setNoteStatus,
} from '../../stores/notes'
import { escapeHtml, fmtNoteTime, noteContentToHtml, sanitizeNoteHtml } from '../../utils/noteHtml'
import { imageFilesFromClipboard, prepareNoteImage } from '../../utils/noteImage'
import NoteToolbar from './NoteToolbar.vue'

const editor = ref(null)
const titleInput = ref(null)
let savedRange = null

const currentNote = computed(() => noteById(notes.currentId))
const noteMeta = computed(() => {
  const note = currentNote.value
  if (!note) return ''
  return '更新于 ' + fmtNoteTime(note.updated_at) + (notes.dirty ? ' · 有未保存修改' : '')
})

function markDirty() {
  if (notes.currentId == null) return
  notes.dirty = true
  setNoteStatus('有未保存的修改 · Ctrl+S 保存', '')
}

function onTitleInput(event) {
  notes.title = event.target.value
  markDirty()
}

function saveSelection() {
  const element = editor.value
  if (!element) return
  const selection = window.getSelection()
  if (!selection || !selection.rangeCount || !element.contains(selection.anchorNode)) return
  savedRange = selection.getRangeAt(0).cloneRange()
}

function placeCaretAtEnd(element) {
  const range = document.createRange()
  range.selectNodeContents(element)
  range.collapse(false)
  const selection = window.getSelection()
  selection.removeAllRanges()
  selection.addRange(range)
  savedRange = range.cloneRange()
}

function restoreSelection() {
  const element = editor.value
  if (!element) return
  element.focus()
  if (!savedRange) {
    placeCaretAtEnd(element)
    return
  }
  const selection = window.getSelection()
  selection.removeAllRanges()
  selection.addRange(savedRange)
}

function execCommand(command, value = null) {
  if (notes.mode !== 'edit') return
  restoreSelection()
  document.execCommand('styleWithCSS', false, true)
  document.execCommand(command, false, value)
  saveSelection()
  markDirty()
}

function onCommand(command) {
  execCommand(command)
}

function onBlock(block) {
  if (block) execCommand('formatBlock', '<' + block + '>')
}

function onFontSize(size) {
  if (size) execCommand('fontSize', size)
}

function onColor(color) {
  execCommand('foreColor', color)
}

async function insertNoteImage(file) {
  const noteId = notes.currentId
  if (noteId == null) return
  try {
    setNoteStatus('正在处理图片…', 'loading')
    const dataUrl = await prepareNoteImage(file)
    if (!dataUrl) throw new Error('图片内容为空')
    if (notes.currentId !== noteId || notes.mode !== 'edit') return
    restoreSelection()
    const alt = escapeHtml(file.name || '笔记图片')
    document.execCommand('insertHTML', false, '<img src="' + dataUrl + '" alt="' + alt + '">')
    saveSelection()
    markDirty()
    setNoteStatus('图片已插入，保存笔记后生效', '')
  } catch (error) {
    setNoteStatus('插入图片失败：' + error.message, 'error')
  }
}

async function insertNoteImageFiles(files) {
  for (const file of files) {
    if (!file || !String(file.type || '').startsWith('image/')) continue
    await insertNoteImage(file)
  }
}

function onPaste(event) {
  const data = event.clipboardData
  if (!data) return
  const imageFiles = imageFilesFromClipboard(data)
  if (imageFiles.length) {
    event.preventDefault()
    insertNoteImageFiles(imageFiles)
    return
  }
  const html = data.getData('text/html')
  const text = data.getData('text/plain')
  if (html) {
    event.preventDefault()
    document.execCommand('insertHTML', false, sanitizeNoteHtml(html))
  } else if (text) {
    event.preventDefault()
    document.execCommand('insertText', false, text)
  }
}

function syncEditorContent() {
  const element = editor.value
  if (!element) return
  savedRange = null
  element.innerHTML = noteContentToHtml(notes.html)
}

function focusEditor() {
  nextTick(() => {
    if (!editor.value) return
    if (notes.dirty && titleInput.value) {
      titleInput.value.focus()
      titleInput.value.select()
    } else {
      editor.value.focus()
      placeCaretAtEnd(editor.value)
    }
  })
}

async function handleSave() {
  const html = sanitizeNoteHtml(editor.value ? editor.value.innerHTML : '')
  await saveNote(html, notes.title)
}

function handleCancel() {
  if (notes.dirty && !window.confirm('放弃未保存的修改吗？')) return
  const note = currentNote.value
  notes.dirty = false
  if (note) {
    selectNote(note.id, true)
    setNoteStatus('已取消编辑', '')
  } else {
    notes.mode = notes.items.length ? 'view' : 'empty'
    setNoteStatus('已取消编辑', '')
  }
}

function handleDelete() {
  deleteNote()
}

function onSelectionChange() {
  if (notes.mode !== 'edit') return
  saveSelection()
}

function onKeydown(event) {
  if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 's') return
  if (notes.mode !== 'edit' || notes.currentId == null) return
  event.preventDefault()
  handleSave()
}

onMounted(() => {
  syncEditorContent()
  document.addEventListener('selectionchange', onSelectionChange)
  document.addEventListener('keydown', onKeydown)
  focusEditor()
})

onUnmounted(() => {
  document.removeEventListener('selectionchange', onSelectionChange)
  document.removeEventListener('keydown', onKeydown)
})

watch(() => notes.currentId, () => {
  syncEditorContent()
  focusEditor()
})

watch(() => notes.mode, (mode) => {
  if (mode !== 'edit') return
  syncEditorContent()
  focusEditor()
})
</script>

<template>
  <div id="noteForm" class="note-form">
    <label>标题
      <input
        ref="titleInput"
        id="noteTitle"
        :value="notes.title"
        maxlength="120"
        placeholder="笔记标题"
        autocomplete="off"
        @input="onTitleInput"
      >
    </label>
    <div class="note-editor-shell">
      <NoteToolbar
        @save-selection="saveSelection"
        @command="onCommand"
        @block="onBlock"
        @font-size="onFontSize"
        @color="onColor"
        @image-files="insertNoteImageFiles"
      />
      <div
        ref="editor"
        id="noteEditor"
        contenteditable="true"
        role="textbox"
        aria-multiline="true"
        data-placeholder="写下你的交易心得、纪律与复盘…"
        @input="markDirty"
        @paste="onPaste"
      ></div>
    </div>
    <div class="note-editor-foot">
      <span id="noteMeta" class="hint">{{ noteMeta }}</span>
      <div class="note-editor-actions">
        <button id="noteSave" type="button" :disabled="notes.busy" @click="handleSave">保存</button>
        <button id="noteCancel" class="ghost" type="button" @click="handleCancel">取消</button>
        <button id="noteDelete" class="danger" type="button" :disabled="notes.busy" @click="handleDelete">删除</button>
      </div>
    </div>
  </div>
</template>
