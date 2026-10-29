/**
 * Tauri 模式的后台服务启动序列，与 Electron 版 app.whenReady() 后的逻辑等价。
 *
 * 启动顺序：
 *   1. startCoreForStartup()        — 拉起 mihomo 内核进程
 *   2. core 就绪后并行启动附属服务：
 *      - initProfileUpdater()       — 定时订阅更新
 *      - initWebdavBackupScheduler()— WebDAV 定时备份
 *      - startAutoProxySwitch()     — 自动代理切换
 *      - startRuntimeDiagnostics()  — 运行时健康检查
 *   3. startMonitor()               — 仅 Windows，流量监控进程
 *
 * 这个模块只启动一次，重复调用会被幂等保护拦截。
 */

import { createLogger } from '../main/utils/logger'

const log = createLogger('backend-startup')

let started = false
let startPromise: Promise<void> | null = null

export async function startBackgroundServices(): Promise<void> {
  if (started) return
  if (startPromise) return startPromise

  startPromise = (async () => {
    log.info('Starting background services')

    const { initCoreWatcher, startCoreForStartup } = await import('../main/core/manager')
    const { startMonitor } = await import('../main/resolve/trafficMonitor')
    const { initProfileUpdater } = await import('../main/core/profileUpdater')
    const { initWebdavBackupScheduler } = await import('../main/resolve/backup')
    const { startAutoProxySwitch } = await import('../main/core/autoProxySwitch')
    const { startRuntimeDiagnostics } = await import('../main/core/runtimeHealth')

    initCoreWatcher()

    let coreReadinessPromises: Promise<void>[]
    try {
      coreReadinessPromises = await startCoreForStartup()
    } catch (e) {
      log.error('Core startup failed', e)
      started = true
      return
    }

    log.info('Core process launched, waiting for readiness')

    // core 就绪后再启动附属服务，不阻塞主流程；
    // started 在附属服务全部完成后才置为 true，防止二次调用过早被拦截
    if (coreReadinessPromises.length > 0) {
      coreReadinessPromises[0]
        .then(async () => {
          log.info('Core ready, starting ancillary services')
          await Promise.allSettled([
            initProfileUpdater().catch((e) => log.warn('initProfileUpdater failed', e)),
            initWebdavBackupScheduler().catch((e) =>
              log.warn('initWebdavBackupScheduler failed', e)
            ),
            startAutoProxySwitch().catch((e) => log.warn('startAutoProxySwitch failed', e)),
            startRuntimeDiagnostics().catch((e) => log.warn('startRuntimeDiagnostics failed', e))
          ])
          log.info('Ancillary services started')
          started = true
          log.info('Background services startup complete')
        })
        .catch((e) => {
          log.warn('Core readiness rejected', e)
          started = true
        })
    } else {
      started = true
      log.info('Background services startup complete')
    }

    // Windows 专用流量监控
    startMonitor().catch((e) => log.warn('startMonitor failed', e))
  })()

  await startPromise
  startPromise = null
}

/** 仅测试用，重置启动状态 */
export function _resetForTest(): void {
  started = false
  startPromise = null
}
