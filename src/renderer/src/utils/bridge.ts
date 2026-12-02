/* eslint-disable @typescript-eslint/no-explicit-any */

/**
 * Tauri 模式的 IPC bridge
 *
 * 将 Electron IPC 转换为:
 * 1. HTTP POST /api/invoke/:channel (替代 ipcRenderer.invoke)
 * 2. WebSocket /ws/events 订阅 (替代 ipcRenderer.on)
 * 3. WebSocket.send 发送 (替代 ipcRenderer.send)
 */

import { resolveRustRoute } from './rust-routes'

interface EventHandler {
  (...args: any[]): void
}

class TauriBridge {
  private nodeBackendPort: number | null = null
  private portPromise: Promise<number> | null = null
  private ws: WebSocket | null = null
  private reconnectTimer: number | null = null
  private eventHandlers: Map<string, Set<EventHandler>> = new Map()
  // Tauri 事件监听器（event.listen 返回的 unlisten 函数），按 handler 保存。
  private tauriEventUnlisteners: Map<string, Map<EventHandler, () => void>> = new Map()
  private isConnected = false
  // 队列：WS 未就绪时暂存待发消息，最多 100 条防止内存泄漏
  private sendQueue: Array<{ channel: string; args: any[] }> = []
  private readonly MAX_QUEUE = 100

  async getPort(): Promise<number> {
    if (this.nodeBackendPort) return this.nodeBackendPort
    // 复用同一个 Promise，避免并发时发出多次 Tauri invoke
    if (!this.portPromise) {
      this.portPromise = (async () => {
        if (!window.__TAURI__) throw new Error('Tauri runtime not available')
        const { invoke } = window.__TAURI__.core
        const port = await invoke<number>('get_node_backend_port')
        this.nodeBackendPort = port
        return port
      })()
      this.portPromise.catch(() => {
        this.portPromise = null
      })
    }
    return this.portPromise
  }

  async invoke(channel: string, ...args: any[]): Promise<any> {
    const port = await this.getPort()
    const url = `http://127.0.0.1:${port}/api/invoke/${encodeURIComponent(channel)}`

    const response = await fetch(url, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Connection: 'keep-alive' },
      body: JSON.stringify({ args })
    })

    if (!response.ok) {
      throw new Error(`HTTP ${response.status}: ${response.statusText}`)
    }

    const json = await response.json()

    if ('invokeError' in json) {
      throw new Error(json.invokeError)
    }

    return json.result
  }

  on(channel: string, handler: EventHandler): void {
    if (!this.eventHandlers.has(channel)) {
      this.eventHandlers.set(channel, new Set())
    }
    const handlers = this.eventHandlers.get(channel)
    if (handlers) handlers.add(handler)

    // Tauri 模式下，同时用 event.listen 订阅 Rust 发出的同名事件。
    if (window.__TAURI__?.event?.listen) {
      const unlistenPromise = window.__TAURI__.event.listen(channel, (payload) => {
        // payload 为 null 时 args 为空数组，与 Node WS handler({}, ...args) 一致
        const args = payload ? [payload] : []
        handler({}, ...args)
      })
      if (!this.tauriEventUnlisteners.has(channel)) {
        this.tauriEventUnlisteners.set(channel, new Map())
      }
      const map = this.tauriEventUnlisteners.get(channel)
      if (map && !map.has(handler)) {
        unlistenPromise.then((unlisten) => {
          // handler 可能在 await 期间被 removeListener，此时立即注销
          const current = this.tauriEventUnlisteners.get(channel)
          if (current?.has(handler)) {
            current.set(handler, unlisten)
          } else {
            unlisten()
          }
        })
        // 占位；真正的 unlisten 在 then 里 set
        map.set(handler, () => {})
      }
    }

    // 首次订阅事件时,确保 WebSocket 已连接
    if (!this.isConnected && !this.ws) {
      this.connectWebSocket().catch((err) => {
        console.error('[bridge] WebSocket connection failed:', err)
      })
    }
  }

  removeListener(channel: string, handler: EventHandler): void {
    const handlers = this.eventHandlers.get(channel)
    if (!handlers) return
    handlers.delete(handler)
    if (handlers.size === 0) {
      this.eventHandlers.delete(channel)
    }

    // 注销对应的 Tauri 事件监听
    const unlisteners = this.tauriEventUnlisteners.get(channel)
    if (unlisteners) {
      const unlisten = unlisteners.get(handler)
      if (unlisten) {
        unlisten()
        unlisteners.delete(handler)
      }
      if (unlisteners.size === 0) {
        this.tauriEventUnlisteners.delete(channel)
      }
    }
  }

  send(channel: string, ...args: any[]): void {
    if (this.ws && this.ws.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify({ channel, args }))
      return
    }

    // WS 未就绪时入队，最多保留 MAX_QUEUE 条，超出后丢弃最旧的
    if (this.sendQueue.length >= this.MAX_QUEUE) {
      this.sendQueue.shift()
    }
    this.sendQueue.push({ channel, args })

    if (!this.isConnected && !this.ws) {
      this.connectWebSocket().catch((err) => {
        console.error('[bridge] WebSocket connection failed:', err)
      })
    }
  }

  private flushQueue(): void {
    while (this.sendQueue.length > 0 && this.ws?.readyState === WebSocket.OPEN) {
      const item = this.sendQueue.shift()!
      this.ws.send(JSON.stringify({ channel: item.channel, args: item.args }))
    }
  }

  private async connectWebSocket(): Promise<void> {
    // bun 构建的 node-backend 事件 WS 在单独端口，由 Rust 上报
    const port = await window.__TAURI__!.core.invoke<number>('get_node_ws_port')
    const wsUrl = `ws://127.0.0.1:${port}/ws/events`

    this.ws = new WebSocket(wsUrl)

    this.ws.onopen = () => {
      // eslint-disable-next-line no-console
      console.log('[bridge] WebSocket connected')
      this.isConnected = true
      if (this.reconnectTimer) {
        clearTimeout(this.reconnectTimer)
        this.reconnectTimer = null
      }
      // 连接成功后 flush 积压的发送队列
      this.flushQueue()
    }

    this.ws.onmessage = (event) => {
      try {
        const msg: { channel: string; args: any[] } = JSON.parse(event.data)
        const handlers = this.eventHandlers.get(msg.channel)
        if (handlers) {
          handlers.forEach((handler) => {
            try {
              handler({}, ...msg.args)
            } catch (err) {
              console.error(`[bridge] Handler error for ${msg.channel}:`, err)
            }
          })
        }
      } catch (err) {
        console.error('[bridge] WebSocket message parse error:', err)
      }
    }

    this.ws.onerror = (error) => {
      console.error('[bridge] WebSocket error:', error)
    }

    this.ws.onclose = () => {
      console.warn('[bridge] WebSocket closed, reconnecting in 2s...')
      this.isConnected = false
      this.reconnectTimer = window.setTimeout(() => {
        this.connectWebSocket().catch((err) => {
          console.error('[bridge] WebSocket reconnect failed:', err)
        })
      }, 2000)
    }
  }
}

const bridge = new TauriBridge()

/**
 * 统一的 invoke 函数: Electron 模式用 electron IPC, Tauri 模式用 HTTP bridge
 */
export async function invoke(channel: string, ...args: any[]): Promise<any> {
  if (window.electron) {
    return await window.electron.ipcRenderer.invoke(channel, ...args)
  }
  if (window.__TAURI__) {
    const route = resolveRustRoute(channel, args)
    if (route) {
      return await window.__TAURI__.core.invoke(route.command, route.args)
    }
    return await bridge.invoke(channel, ...args)
  }
  throw new Error('Neither Electron nor Tauri runtime detected')
}

/**
 * 订阅事件
 */
export function on(channel: string, handler: EventHandler): void {
  if (window.electron) {
    window.electron.ipcRenderer.on(channel, handler)
    return
  }
  if (window.__TAURI__) {
    bridge.on(channel, handler)
    return
  }
  throw new Error('Neither Electron nor Tauri runtime detected')
}

/**
 * 取消订阅
 */
export function removeListener(channel: string, handler: EventHandler): void {
  if (window.electron) {
    window.electron.ipcRenderer.removeListener(channel, handler)
    return
  }
  if (window.__TAURI__) {
    bridge.removeListener(channel, handler)
    return
  }
  throw new Error('Neither Electron nor Tauri runtime detected')
}

/**
 * 发送事件
 */
export function send(channel: string, ...args: any[]): void {
  if (window.electron) {
    window.electron.ipcRenderer.send(channel, ...args)
    return
  }
  if (window.__TAURI__) {
    // macOS 流量图标：前端 push 的图标路由到 Rust 命令，其余 send 仍走 Node。
    if (channel === 'trayIconUpdate') {
      const [png, enabled] = args
      window.__TAURI__.core.invoke('tray_traffic_icon', { png, enabled }).catch((err) => {
        console.error(`[bridge] tray_traffic_icon failed: ${err}`)
      })
      return
    }
    if (channel === 'updateTrayMenu') {
      window.__TAURI__.core.invoke('update_tray_menu', {}).catch((err) => {
        console.error(`[bridge] update_tray_menu failed: ${err}`)
      })
      return
    }
    if (channel === 'updateFloatingWindow') {
      window.__TAURI__.core.invoke('update_floating_window', {}).catch((err) => {
        console.error(`[bridge] update_floating_window failed: ${err}`)
      })
      return
    }
    bridge.send(channel, ...args)
    return
  }
  throw new Error('Neither Electron nor Tauri runtime detected')
}

/**
 * 平台检测
 */
export const platform: NodeJS.Platform = (() => {
  if (window.electron) {
    return window.electron.process.platform
  }
  // Tauri 中,暂时硬编码为 darwin (后续可以通过 Tauri API 获取)
  return 'darwin'
})()

/**
 * 模拟 electron.process
 */
export const process = {
  platform
}
