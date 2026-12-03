import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { hasMacOverlayTitleBar } from './desktop-behavior'

const g = globalThis as { window?: { __TAURI__?: unknown } }

describe('hasMacOverlayTitleBar', () => {
  beforeEach(() => {
    g.window = {}
  })
  afterEach(() => {
    delete g.window
  })

  it('非 macOS 不留红绿灯空间', () => {
    expect(hasMacOverlayTitleBar('win32', false)).toBe(false)
    expect(hasMacOverlayTitleBar('linux', true)).toBe(false)
  })

  it('Electron 版按 useWindowFrame 决定', () => {
    expect(hasMacOverlayTitleBar('darwin', false)).toBe(true)
    expect(hasMacOverlayTitleBar('darwin', true)).toBe(false)
  })

  it('Tauri 版红绿灯总是叠在内容上，忽略 useWindowFrame', () => {
    g.window = { __TAURI__: {} }
    expect(hasMacOverlayTitleBar('darwin', true)).toBe(true)
  })
})
