import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

/**
 * 只测 usePluginFileOpen 与 plugin-file-open 的接线：
 * 1. 挂载时消费 pending 文件；
 * 2. 收到事件时取出文件并回调。
 * 不渲染 React 组件，用 shim 的 useEffect 直接执行回调。
 */
describe('usePluginFileOpen', () => {
  let pending: unknown = null
  const listeners = new Set<() => void>()
  let subscribe: ReturnType<typeof vi.fn>
  let effect: ReturnType<typeof vi.fn>

  beforeEach(() => {
    vi.resetModules()
    pending = null
    listeners.clear()
    effect = vi.fn()
    subscribe = vi.fn((listener: () => void) => {
      listeners.add(listener)
      return () => listeners.delete(listener)
    })

    vi.doMock('react', () => ({
      useEffect: (fn: () => void) => {
        effect.mockImplementation(fn)
      },
      useRef: (v: unknown) => ({ current: v })
    }))
    vi.doMock('@renderer/utils/plugin-file-open', () => ({
      hasPendingPluginFile: () => pending !== null,
      takePendingPluginFile: () => {
        const p = pending
        pending = null
        return p
      },
      subscribePluginFile: subscribe
    }))
  })

  afterEach(() => {
    vi.resetModules()
    vi.doUnmock('react')
    vi.doUnmock('@renderer/utils/plugin-file-open')
  })

  it('挂载时消费 pending 文件并回调', async () => {
    pending = { name: 'a.cpx', fileBytesB64: 'abc' }
    const { usePluginFileOpen } = await import('./plugin-open')
    const onOpen = vi.fn()

    usePluginFileOpen(onOpen)
    effect()

    expect(onOpen).toHaveBeenCalledWith({ name: 'a.cpx', fileBytesB64: 'abc' })
  })

  it('事件触发后取出 pending 文件并回调', async () => {
    const { usePluginFileOpen } = await import('./plugin-open')
    const onOpen = vi.fn()

    usePluginFileOpen(onOpen)
    effect()

    pending = { name: 'b.cpx', fileBytesB64: 'xyz' }
    listeners.forEach((listener) => listener())

    expect(onOpen).toHaveBeenCalledWith({ name: 'b.cpx', fileBytesB64: 'xyz' })
  })

  it('没有 pending 文件时挂载不回调', async () => {
    const { usePluginFileOpen } = await import('./plugin-open')
    const onOpen = vi.fn()

    usePluginFileOpen(onOpen)
    effect()

    expect(onOpen).not.toHaveBeenCalled()
    expect(subscribe).toHaveBeenCalledTimes(1)
  })
})
