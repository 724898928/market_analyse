import { fmtPrice } from './format'

export function escapeHtml(value) {
  return String(value ?? '').replace(/[&<>"']/g, (character) => ({
    '&': '&amp;',
    '<': '&lt;',
    '>': '&gt;',
    '"': '&quot;',
    "'": '&#39;',
  })[character])
}

export function decodeHtmlEntities(value) {
  const textarea = document.createElement('textarea')
  let decoded = String(value ?? '')
  for (let pass = 0; pass < 3; pass += 1) {
    textarea.innerHTML = decoded.replace(/</g, '&lt;')
    if (textarea.value === decoded) break
    decoded = textarea.value
  }
  return decoded
}

const NOTE_ALLOWED_TAGS = new Set([
  'B', 'STRONG', 'I', 'EM', 'U', 'S', 'STRIKE', 'SPAN', 'FONT', 'DIV', 'P', 'BR', 'IMG',
  'UL', 'OL', 'LI', 'H1', 'H2', 'H3', 'H4', 'H5', 'H6', 'BLOCKQUOTE', 'PRE', 'CODE', 'MARK',
])
const NOTE_BLOCKED_TAGS = new Set([
  'SCRIPT', 'STYLE', 'IFRAME', 'OBJECT', 'EMBED', 'LINK', 'META', 'VIDEO', 'AUDIO',
  'SVG', 'MATH', 'FORM', 'INPUT', 'BUTTON', 'TEXTAREA', 'SELECT',
])
const NOTE_ALLOWED_STYLES = new Set([
  'color', 'background-color', 'font-size', 'font-weight', 'font-style',
  'text-decoration', 'text-decoration-line', 'text-align', 'line-height',
  'width', 'max-width', 'height', 'border-radius',
])
const NOTE_IMAGE_SRC = /^data:image\/(?:png|jpe?g|gif|webp|bmp);base64,[a-z0-9+/=]+$/i

export function looksLikeNoteHtml(value) {
  return /<\/?(?:b|strong|i|em|u|s|strike|span|font|div|p|br|img|ul|ol|li|h[1-6]|blockquote|pre|code|mark)\b[^>]*>/i.test(String(value || ''))
}

export function plainNoteToHtml(value) {
  return escapeHtml(decodeHtmlEntities(value)).replace(/\r\n|\r|\n/g, '<br>')
}

export function sanitizeNoteHtml(html) {
  const template = document.createElement('template')
  template.innerHTML = String(html || '')
  const sanitize = (parent) => {
    for (const child of Array.from(parent.childNodes)) {
      if (child.nodeType === Node.TEXT_NODE) continue
      if (child.nodeType !== Node.ELEMENT_NODE) {
        child.remove()
        continue
      }
      const tag = child.tagName
      if (NOTE_BLOCKED_TAGS.has(tag)) {
        child.remove()
        continue
      }
      if (!NOTE_ALLOWED_TAGS.has(tag)) {
        sanitize(child)
        const fragment = document.createDocumentFragment()
        while (child.firstChild) fragment.appendChild(child.firstChild)
        child.replaceWith(fragment)
        continue
      }
      for (const attribute of Array.from(child.attributes)) {
        const name = attribute.name.toLowerCase()
        if (name === 'style') {
          const safe = []
          for (let index = 0; index < child.style.length; index += 1) {
            const property = child.style[index]
            if (NOTE_ALLOWED_STYLES.has(property)) safe.push(`${property}:${child.style.getPropertyValue(property)}`)
          }
          if (safe.length) child.setAttribute('style', safe.join(';'))
          else child.removeAttribute('style')
        } else if (tag === 'IMG' && name === 'src') {
          if (!NOTE_IMAGE_SRC.test(attribute.value)) child.removeAttribute(attribute.name)
        } else if (tag === 'IMG' && (name === 'alt' || name === 'title')) {
          continue
        } else if (tag === 'IMG' && (name === 'width' || name === 'height')) {
          if (!/^\d{1,5}$/.test(attribute.value)) child.removeAttribute(attribute.name)
        } else if (tag === 'FONT' && name === 'color') {
          continue
        } else if (tag === 'FONT' && name === 'size') {
          if (!/^[1-7]$/.test(attribute.value)) child.removeAttribute(attribute.name)
        } else {
          child.removeAttribute(attribute.name)
        }
      }
      if (tag === 'IMG' && !child.getAttribute('src')) {
        child.remove()
        continue
      }
      sanitize(child)
    }
  }
  sanitize(template.content)
  return template.innerHTML
}

export function noteContentToHtml(value) {
  const text = String(value || '')
  if (!text) return ''
  return looksLikeNoteHtml(text) ? sanitizeNoteHtml(text) : plainNoteToHtml(text)
}

export function notePreviewText(value) {
  const text = String(value || '')
  if (!text) return '（空笔记）'
  if (!looksLikeNoteHtml(text)) {
    return decodeHtmlEntities(text).replace(/\s+/g, ' ').trim().slice(0, 60) || '（空笔记）'
  }
  const safe = sanitizeNoteHtml(text)
  const template = document.createElement('template')
  template.innerHTML = safe.replace(/<br\s*\/?>/gi, ' ')
  const plain = (template.content.textContent || '').replace(/\s+/g, ' ').trim()
  if (plain) return plain.slice(0, 60)
  return /<img\b/i.test(safe) ? '（含图片）' : '（空笔记）'
}

export function fmtNoteTime(value) {
  if (!value) return ''
  const date = new Date(value)
  if (Number.isNaN(date.getTime())) return String(value).slice(0, 16).replace('T', ' ')
  const pad = (part) => String(part).padStart(2, '0')
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`
}

export function fmtMoney(value) {
  return fmtPrice(value)
}
