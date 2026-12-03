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

describe('bridge.send 事件型通道', () => {
  afterEach(() => {
    delete (globalThis as { window?: unknown }).window
    vi.resetModules()
  })

  it('除 updateAppConfig 外，事件型通道原样转发 channel（不再硬编码 appConfigUpdated）', async () => {
    const invoked: { command: string; args: unknown }[] = []
    ;(globalThis as { window?: unknown }).window = {
      __TAURI__: {
        core: {
          invoke: (command: string, args: unknown) => {
            invoked.push({ command, args })
            return Promise.resolve()
          }
        }
      }
    }
    const { send } = await import('./bridge')

    for (const channel of [
      'appConfigUpdated',
      'controledMihomoConfigUpdated',
      'profileConfigUpdated',
      'groupsUpdated'
    ]) {
      send(channel)
    }
    expect(invoked.map((v) => (v.args as { channel: string }).channel)).toEqual([
      'appConfigUpdated',
      'controledMihomoConfigUpdated',
      'profileConfigUpdated',
      'groupsUpdated'
    ])
    expect(invoked.every((v) => v.command === 'emit_config_event')).toBe(true)
  })

  it('updateAppConfig 仍映射为 appConfigUpdated（Electron 语义）', async () => {
    const invoked: { command: string; args: unknown }[] = []
    ;(globalThis as { window?: unknown }).window = {
      __TAURI__: {
        core: {
          invoke: (command: string, args: unknown) => {
            invoked.push({ command, args })
            return Promise.resolve()
          }
        }
      }
    }
    const { send } = await import('./bridge')
    send('updateAppConfig')
    expect(invoked).toEqual([
      { command: 'emit_config_event', args: { channel: 'appConfigUpdated' } }
    ])
  })
})
