import { on as ipcOn } from '../utils/bridge'
type PluginFileListener = () => void

let pendingPluginFile: IPluginFilePayload | null = null
const listeners = new Set<PluginFileListener>()

function isPluginFilePayload(value: unknown): value is IPluginFilePayload {
  return (
    typeof value === 'object' &&
    value !== null &&
    typeof (value as IPluginFilePayload).name === 'string' &&
    typeof (value as IPluginFilePayload).fileBytesB64 === 'string'
  )
}

// 尽早注册监听，避免双击 .cpx 冷启动时事件早于弹窗挂载而丢失；
// 开发用 mock 桥在 import 时还没装好，那时推迟到第一次使用再注册。
let listening = false
function ensureListening(): void {
  if (listening) return
  listening = true
  ipcOn('openPluginFile', (_event, ...args) => {
    const payload = args[0]
    if (!isPluginFilePayload(payload)) return
    pendingPluginFile = payload
    listeners.forEach((listener) => listener())
  })
}

export function hasPendingPluginFile(): boolean {
  ensureListening()
  return pendingPluginFile !== null
}

export function takePendingPluginFile(): IPluginFilePayload | null {
  const payload = pendingPluginFile
  pendingPluginFile = null
  return payload
}

export function subscribePluginFile(listener: PluginFileListener): () => void {
  ensureListening()
  listeners.add(listener)
  return () => listeners.delete(listener)
}

if (typeof window !== 'undefined' && window.__TAURI__) ensureListening()
