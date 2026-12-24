<script setup>
import { ref } from 'vue'

const emit = defineEmits(['save-selection', 'command', 'block', 'font-size', 'color', 'image-files'])

const block = ref('p')
const fontSize = ref('')
const color = ref('#e5e7eb')
const imageInput = ref(null)

function onMousedown(event) {
  emit('save-selection')
  if (event.target.closest('button')) event.preventDefault()
}

function onToolbarClick(event) {
  const button = event.target.closest('button[data-command]')
  if (!button) return
  event.preventDefault()
  emit('command', button.dataset.command)
}

function onBlockChange() {
  emit('block', block.value)
}

function onFontSizeChange() {
  emit('font-size', fontSize.value)
  fontSize.value = ''
}

function onColorInput() {
  emit('color', color.value)
}

function onImageClick() {
  if (imageInput.value) imageInput.value.click()
}

function onImageChange(event) {
  const files = Array.from(event.target.files || [])
  event.target.value = ''
  emit('image-files', files)
}
</script>

<template>
  <div id="noteToolbar" class="note-toolbar" @mousedown="onMousedown" @click="onToolbarClick">
    <button type="button" data-command="bold" title="加粗（Ctrl+B）"><b>B</b></button>
    <button type="button" data-command="italic" title="斜体（Ctrl+I）"><i>I</i></button>
    <button type="button" data-command="underline" title="下划线（Ctrl+U）"><u>U</u></button>
    <button type="button" data-command="strikeThrough" title="删除线"><s>S</s></button>
    <span class="toolbar-divider"></span>
    <select id="noteBlock" v-model="block" title="段落格式" @change="onBlockChange">
      <option value="p">正文</option>
      <option value="h2">标题</option>
      <option value="h3">小标题</option>
      <option value="blockquote">引用</option>
    </select>
    <select id="noteFontSize" v-model="fontSize" title="字号" @change="onFontSizeChange">
      <option value="">字号</option>
      <option value="2">小</option>
      <option value="3">正常</option>
      <option value="4">中</option>
      <option value="5">大</option>
      <option value="6">特大</option>
      <option value="7">超大</option>
    </select>
    <label class="note-color" title="字体颜色">A
      <input id="noteColor" v-model="color" type="color" @input="onColorInput">
    </label>
    <button type="button" id="noteImageBtn" title="插入图片" @click="onImageClick">插入图片</button>
    <span class="toolbar-divider"></span>
    <button type="button" data-command="insertUnorderedList" title="无序列表">• 列表</button>
    <button type="button" data-command="insertOrderedList" title="有序列表">1. 列表</button>
    <button type="button" data-command="justifyLeft" title="左对齐">左对齐</button>
    <button type="button" data-command="justifyCenter" title="居中">居中</button>
    <button type="button" data-command="justifyRight" title="右对齐">右对齐</button>
    <button type="button" data-command="removeFormat" title="清除格式">清除格式</button>
    <input ref="imageInput" id="noteImageInput" type="file" accept="image/png,image/jpeg,image/gif,image/webp,image/bmp" multiple hidden @change="onImageChange">
  </div>
</template>
