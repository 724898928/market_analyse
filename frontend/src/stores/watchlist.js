import { reactive } from 'vue'
import { api } from '../api/client'

export const watchlist = reactive({
  items: [],
  pinLimit: 5,
  loading: false,
  error: '',
})

export async function loadWatchlist() {
  watchlist.loading = true
  watchlist.error = ''
  try {
    const data = await api.watchlist()
    watchlist.items = data.items || []
    watchlist.pinLimit = data.pin_limit ?? 5
    return data
  } catch (error) {
    watchlist.error = error.message
    return null
  } finally {
    watchlist.loading = false
  }
}

export async function addWatch(symbol, name = '') {
  try {
    await api.addWatch(symbol, name)
    await loadWatchlist()
    return true
  } catch (error) {
    watchlist.error = error.message
    return false
  }
}

export async function removeWatch(symbol) {
  try {
    await api.removeWatch(symbol)
    await loadWatchlist()
    return true
  } catch (error) {
    watchlist.error = error.message
    return false
  }
}

export async function batchRemoveWatch(symbols) {
  try {
    await api.batchRemoveWatch(symbols)
    await loadWatchlist()
    return true
  } catch (error) {
    watchlist.error = error.message
    return false
  }
}

export async function toggleWatchPin(item) {
  try {
    await api.pinWatch(item.symbol, !item.pinned)
    await loadWatchlist()
    return true
  } catch (error) {
    watchlist.error = error.message
    return false
  }
}

export async function saveWatchPinLimit(value) {
  try {
    const result = await api.setWatchPinLimit(Number(value) || 0)
    watchlist.pinLimit = result.pin_limit ?? watchlist.pinLimit
    return true
  } catch (error) {
    watchlist.error = error.message
    return false
  }
}
