import { useEffect } from 'react'
import { invoke } from '../utils/bridge'

export type StreamSubscriptionKind = 'connections' | 'logs'

/**
 * 主窗口的 connections/logs 页在挂载时订阅对应流、卸载时退订，
 * 让 Rust 只在有 UI 需要时才往 WebView 推这些高频事件（其余窗口不受影响）。
 */
export function useStreamSubscription(kind: StreamSubscriptionKind): void {
  useEffect(() => {
    invoke('setStreamSubscription', kind, true)
    return () => {
      invoke('setStreamSubscription', kind, false)
    }
  }, [kind])
}
