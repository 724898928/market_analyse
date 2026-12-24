const API_BASE = import.meta.env.VITE_API_BASE || ''

async function parseResponse(response) {
  let data
  try {
    data = await response.json()
  } catch (error) {
    throw new Error('服务返回了无法解析的响应')
  }
  if (!response.ok) throw new Error(data.error || `HTTP ${response.status}`)
  return data
}

function withQuery(path, params = {}) {
  const query = new URLSearchParams()
  Object.entries(params).forEach(([key, value]) => {
    if (value !== undefined && value !== null && value !== '') query.set(key, String(value))
  })
  const text = query.toString()
  return text ? `${path}?${text}` : path
}

async function request(path, options = {}) {
  const response = await fetch(`${API_BASE}${path}`, options)
  return parseResponse(response)
}

function jsonRequest(path, payload, method = 'POST') {
  return request(path, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  })
}

export const api = {
  kline: (params) => request(withQuery('/api/kline', params)),
  predictions: (params) => request(withQuery('/api/predictions', params)),
  leaders: (params) => request(withQuery('/api/leaders', params)),
  task: () => request('/api/task'),

  watchlist: () => request('/api/watchlist'),
  addWatch: (symbol, name = '') => request(withQuery('/api/watchlist/add', { symbol, name }), { method: 'POST' }),
  removeWatch: (symbol) => request(withQuery('/api/watchlist/remove', { symbol }), { method: 'DELETE' }),
  batchRemoveWatch: (symbols) => jsonRequest('/api/watchlist/batch-remove', { symbols }),
  pinWatch: (symbol, pinned) => request(withQuery('/api/watchlist/pin', { symbol, pinned: pinned ? '1' : '0' }), { method: 'POST' }),
  setWatchPinLimit: (pin_limit) => jsonRequest('/api/watchlist/pin-limit', { pin_limit }),

  notes: (symbol) => request(withQuery('/api/notes', { symbol })),
  addNote: (payload) => jsonRequest('/api/notes/add', payload),
  updateNote: (payload) => jsonRequest('/api/notes/update', payload),
  removeNote: (id) => jsonRequest('/api/notes/remove', { id }),
  pinNote: (payload) => jsonRequest('/api/notes/pin', payload),
  setNotePinLimit: (pin_limit) => jsonRequest('/api/notes/pin-limit', { pin_limit }),
}
