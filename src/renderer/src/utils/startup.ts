import { send as ipcSend } from '../utils/bridge'
type InitialContentPart = 'route' | 'sider'

const readyParts = new Set<InitialContentPart>()
const contentReadyListeners = new Set<() => void>()
const contentReady = false

export function onInitialContentReady(listener: () => void): () => void {
  if (contentReady) {
    listener()
    return (): void => {}
  }

  contentReadyListeners.add(listener)
  return (): void => {
    contentReadyListeners.delete(listener)
  }
}

export function markInitialContentPartReady(part: InitialContentPart): void {
  readyParts.add(part)
  if (readyParts.size < 2 || contentReady) return

  ipcSend('rendererFirstContentReady')

  if (window.__TAURI__) {
    window.__TAURI__.core.invoke('show_main_window').catch(() => {})
  }

  contentReadyListeners.forEach((listener) => listener())
  contentReadyListeners.clear()
}
