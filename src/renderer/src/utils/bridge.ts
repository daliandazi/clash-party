/* eslint-disable @typescript-eslint/no-explicit-any */

/**
 * Tauri 模式的 IPC bridge
 *
 * 将 Electron IPC 转换为:
 * 1. Tauri invoke (替代 ipcRenderer.invoke)
 * 2. Tauri event.listen (替代 ipcRenderer.on)
 * 3. Tauri invoke 路由到 Rust 命令 (替代 ipcRenderer.send)
 *
 * Electron 模式保持不变。
 */

import { resolveRustRoute } from './rust-routes'

interface EventHandler {
  (...args: any[]): void
}

/**
 * `send()` 的事件型通道（原经 Node WS 广播给自己和悬浮窗）。
 * 这些通道没有调用参数，直接路由到 Rust 的 `emit_config_event`。
 */
const SEND_EVENT_CHANNELS = new Set([
  'appConfigUpdated',
  'controledMihomoConfigUpdated',
  'profileConfigUpdated',
  'groupsUpdated'
])

class TauriBridge {
  // Tauri 事件监听器（event.listen 返回的 unlisten 函数），按 handler 保存。
  private tauriEventUnlisteners: Map<string, Map<EventHandler, () => void>> = new Map()

  on(channel: string, handler: EventHandler): void {
    if (window.__TAURI__?.event?.listen) {
      const unlistenPromise = window.__TAURI__.event.listen(channel, (event) => {
        // 回调参数是 Tauri 事件对象 { event, id, payload }，数据在 payload 里。
        // payload 为 null 时 args 为空数组，与 Electron handler(event, ...args) 一致
        const payload = event?.payload
        const args = payload == null ? [] : [payload]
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
  }

  removeListener(channel: string, handler: EventHandler): void {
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

  /**
   * send(channel) → 按 channel 路由到 Rust 命令。需要参数的通道（trayIconUpdate）
   * 单独处理，其余事件型通道统一走 emit_config_event。
   */
  send(channel: string, ...args: any[]): void {
    if (!window.__TAURI__) return
    const { invoke } = window.__TAURI__.core

    if (channel === 'trayIconUpdate') {
      const [png, enabled] = args
      invoke('tray_traffic_icon', { png, enabled }).catch((err) => {
        console.error(`[bridge] tray_traffic_icon failed: ${err}`)
      })
      return
    }
    if (channel === 'updateTrayMenu') {
      invoke('update_tray_menu', {}).catch((err) => {
        console.error(`[bridge] update_tray_menu failed: ${err}`)
      })
      return
    }
    if (channel === 'updateFloatingWindow') {
      invoke('update_floating_window', {}).catch((err) => {
        console.error(`[bridge] update_floating_window failed: ${err}`)
      })
      return
    }
    // rendererFirstContentReady：渲染层首屏就绪信号，Tauri 用 lib.rs 里的 6s 兜底显示窗口，
    // 无需额外处理。
    if (channel === 'rendererFirstContentReady') {
      return
    }
    // 其余事件型/刷新型通道（updateAppConfig、appConfigUpdated 等）统一广播。
    // updateAppConfig 按 Electron 语义等价于广播 appConfigUpdated；其余通道原样转发。
    if (SEND_EVENT_CHANNELS.has(channel) || channel === 'updateAppConfig') {
      const event = channel === 'updateAppConfig' ? 'appConfigUpdated' : channel
      invoke('emit_config_event', { channel: event }).catch((err) => {
        console.error(`[bridge] emit_config_event(${channel}) failed: ${err}`)
      })
      return
    }
    console.warn(`[bridge] send channel not routed to Rust: ${channel}`)
  }
}

const bridge = new TauriBridge()

/**
 * 统一的 invoke 函数: Electron 模式用 electron IPC, Tauri 模式用 Tauri invoke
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
    throw new Error(`IPC channel not implemented in Rust: ${channel}`)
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
    bridge.send(channel, ...args)
    return
  }
  throw new Error('Neither Electron nor Tauri runtime detected')
}

/**
 * 平台检测
 */
export const platform: NodeJS.Platform = (() => {
  if (typeof window !== 'undefined' && window.electron) {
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
