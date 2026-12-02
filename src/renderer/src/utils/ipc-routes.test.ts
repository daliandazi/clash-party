import { describe, expect, it } from 'vitest'
import { IPC_API_CHANNELS } from './ipc'
import { ROUTED_CHANNELS } from './rust-routes'

/**
 * 校验 `IpcApi` 接口的每个 key 都有对应的 Rust 路由（见 rust-routes.ts）。
 * Electron-only 的 channel（仍需走 src/main 的 Electron IPC，不迁 Rust）在这里显式豁免并注明原因。
 */
describe('IpcApi → Rust route coverage', () => {
  // Electron-only channel 的显式 allowlist（key → 原因）。
  // Node 已移除，Tauri 模式只走 Rust；这些 channel 仅在 Electron 版存在或为 noop。
  const ELECTRON_ONLY: Record<string, string> = {}

  it('every IpcApi key has a Rust route or an explicit Electron-only exception', () => {
    const missing: string[] = []
    for (const channel of IPC_API_CHANNELS) {
      if (ROUTED_CHANNELS.has(channel)) continue
      if (channel in ELECTRON_ONLY) continue
      missing.push(channel)
    }
    expect(missing).toEqual([])
  })

  it('the Electron-only allowlist only contains real IpcApi keys', () => {
    for (const channel of Object.keys(ELECTRON_ONLY)) {
      expect(IPC_API_CHANNELS).toContain(channel)
    }
  })
})
