export function readNoteImageFile(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(String(reader.result || ''))
    reader.onerror = () => reject(new Error('读取图片失败'))
    reader.readAsDataURL(file)
  })
}

export function loadNoteImage(dataUrl) {
  return new Promise((resolve, reject) => {
    const image = new Image()
    image.onload = () => resolve(image)
    image.onerror = () => reject(new Error('图片解析失败'))
    image.src = dataUrl
  })
}

export async function prepareNoteImage(file) {
  if (!/^image\/(?:png|jpe?g|gif|webp|bmp)$/i.test(file.type)) {
    throw new Error('仅支持 PNG / JPEG / GIF / WebP / BMP 图片')
  }
  if (file.size > 10 * 1024 * 1024) throw new Error('单张图片不能超过 10MB')
  const dataUrl = await readNoteImageFile(file)
  if (file.type === 'image/gif') return dataUrl
  const image = await loadNoteImage(dataUrl)
  const maxWidth = 1400
  if (image.naturalWidth <= maxWidth && file.size <= 2 * 1024 * 1024) return dataUrl
  const scale = Math.min(1, maxWidth / image.naturalWidth)
  const canvas = document.createElement('canvas')
  canvas.width = Math.max(1, Math.round(image.naturalWidth * scale))
  canvas.height = Math.max(1, Math.round(image.naturalHeight * scale))
  const context = canvas.getContext('2d')
  if (!context) return dataUrl
  context.drawImage(image, 0, 0, canvas.width, canvas.height)
  const type = file.type === 'image/png' ? 'image/png' : 'image/jpeg'
  return canvas.toDataURL(type, 0.88)
}

export function imageFilesFromClipboard(data) {
  const imageFiles = []
  for (const item of Array.from(data.items || [])) {
    if (item.kind === 'file' && String(item.type || '').startsWith('image/')) {
      const file = item.getAsFile()
      if (file) imageFiles.push(file)
    }
  }
  if (!imageFiles.length) {
    for (const file of Array.from(data.files || [])) {
      if (String(file.type || '').startsWith('image/')) imageFiles.push(file)
    }
  }
  return imageFiles
}
