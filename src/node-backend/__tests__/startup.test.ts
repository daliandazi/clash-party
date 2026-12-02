import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { _resetForTest, startBackgroundServices } from '../startup'

// ── mock 所有外部依赖 ──────────────────────────────────────────────────────────

const mocks = vi.hoisted(() => ({
  // manager.ts
  initCoreWatcher: vi.fn(),
  startCoreForStartup: vi.fn<[], Promise<Promise<void>[]>>(),
  // trafficMonitor.ts
  startMonitor: vi.fn<[], Promise<void>>(),
  // backup.ts
  initWebdavBackupScheduler: vi.fn<[], Promise<void>>()
}))

vi.mock('../../main/core/manager', () => ({
  initCoreWatcher: mocks.initCoreWatcher,
  startCoreForStartup: mocks.startCoreForStartup
}))
vi.mock('../../main/resolve/trafficMonitor', () => ({
  startMonitor: mocks.startMonitor
}))
vi.mock('../../main/resolve/backup', () => ({
  initWebdavBackupScheduler: mocks.initWebdavBackupScheduler
}))
vi.mock('../../main/utils/logger', () => ({
  createLogger: () => ({
    info: vi.fn(),
    warn: vi.fn(),
    error: vi.fn()
  })
}))

// ── 辅助：等异步 microtask 和 macrotask 全部跑完 ──────────────────────────────
function flushAll(): Promise<void> {
  return new Promise<void>((resolve) => setTimeout(resolve, 20))
}

// ── setup / teardown ─────────────────────────────────────────────────────────

beforeEach(() => {
  vi.clearAllMocks()
  _resetForTest()
  // 默认：core 立即就绪
  mocks.startCoreForStartup.mockResolvedValue([Promise.resolve()])
  mocks.startMonitor.mockResolvedValue(undefined)
  mocks.initWebdavBackupScheduler.mockResolvedValue(undefined)
})

afterEach(() => {
  _resetForTest()
})

// ── 测试 ─────────────────────────────────────────────────────────────────────

describe('startBackgroundServices', () => {
  it('调用 initCoreWatcher 和 startCoreForStartup', async () => {
    await startBackgroundServices()
    expect(mocks.initCoreWatcher).toHaveBeenCalledOnce()
    expect(mocks.startCoreForStartup).toHaveBeenCalledOnce()
  })

  it('core 就绪后启动 WebDAV 定时备份', async () => {
    await startBackgroundServices()
    await flushAll()

    expect(mocks.initWebdavBackupScheduler).toHaveBeenCalledOnce()
  })

  it('调用 startMonitor（Windows 条件由 trafficMonitor 自己判断）', async () => {
    await startBackgroundServices()
    await flushAll()
    expect(mocks.startMonitor).toHaveBeenCalledOnce()
  })

  it('幂等：多次调用只执行一次', async () => {
    await Promise.all([
      startBackgroundServices(),
      startBackgroundServices(),
      startBackgroundServices()
    ])
    expect(mocks.startCoreForStartup).toHaveBeenCalledOnce()
  })

  it('核心启动失败时静默处理，不抛出', async () => {
    mocks.startCoreForStartup.mockRejectedValue(new Error('core failed'))
    // 不抛就是对的
    await expect(startBackgroundServices()).resolves.toBeUndefined()
    // 附属服务不应被调用
    await flushAll()
    expect(mocks.initWebdavBackupScheduler).not.toHaveBeenCalled()
  })

  it('附属服务失败时，其他服务仍然继续', async () => {
    mocks.initWebdavBackupScheduler.mockRejectedValue(new Error('backup failed'))
    await startBackgroundServices()
    await flushAll()

    expect(mocks.initWebdavBackupScheduler).toHaveBeenCalledOnce()
  })

  it('startCoreForStartup 返回空数组时，附属服务不被调用', async () => {
    mocks.startCoreForStartup.mockResolvedValue([])
    await startBackgroundServices()
    await flushAll()

    expect(mocks.initWebdavBackupScheduler).not.toHaveBeenCalled()
  })

  it('core 就绪前附属服务尚未启动（确认不提前触发）', async () => {
    let resolveCoreReady!: () => void
    const coreReady = new Promise<void>((r) => {
      resolveCoreReady = r
    })
    mocks.startCoreForStartup.mockResolvedValue([coreReady])

    await startBackgroundServices()
    // 此时 core 尚未 ready
    expect(mocks.initWebdavBackupScheduler).not.toHaveBeenCalled()

    // 触发 core ready
    resolveCoreReady()
    await flushAll()
    expect(mocks.initWebdavBackupScheduler).toHaveBeenCalledOnce()
  })
})
