import { afterEach, describe, expect, it, vi } from 'vitest'

type Listener = (event: { event: string; id: number; payload: unknown }) => void

describe('Tauri 事件订阅', () => {
  afterEach(() => {
    delete (globalThis as { window?: unknown }).window
    vi.resetModules()
  })

  it('把 Tauri 事件对象的 payload 作为 handler 的参数', async () => {
    const listeners = new Map<string, Listener>()
    ;(globalThis as { window?: unknown }).window = {
      __TAURI__: {
        event: {
          listen: (channel: string, cb: Listener) => {
            listeners.set(channel, cb)
            return Promise.resolve(() => {})
          }
        }
      }
    }
    const { on } = await import('./bridge')
    const handler = vi.fn()
    on('mihomoTraffic', handler)
    listeners.get('mihomoTraffic')?.({
      event: 'mihomoTraffic',
      id: 1,
      payload: { up: 1, down: 2 }
    })
    expect(handler).toHaveBeenCalledWith({}, { up: 1, down: 2 })

    const empty = vi.fn()
    on('groupsUpdated', empty)
    listeners.get('groupsUpdated')?.({ event: 'groupsUpdated', id: 2, payload: null })
    expect(empty).toHaveBeenCalledWith({})
  })
})
