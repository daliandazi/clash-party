import { registerHandlers, startServer } from './server'

async function cleanup(): Promise<void> {
  try {
    const { stopCoreForExit } = await import('../main/core/manager')
    const { triggerSysProxy } = await import('../main/sys/sysproxy')
    await Promise.allSettled([
      stopCoreForExit(),
      triggerSysProxy(false, { helperTimeout: 750, force: true })
    ])
  } catch {
    // 退出时 best-effort，不抛错
  }
}

async function main(): Promise<void> {
  // 直接传 0 给 startServer，让 OS 分配端口，避免 TOCTOU 竞争
  const port = parseInt(process.env.NODE_BACKEND_PORT || '0', 10)

  // 与 Electron 主进程一致：先建数据目录和默认配置，再加载 i18n
  const { initBasic } = await import('../main/utils/init')
  const { getAppConfig } = await import('../main/config')
  const { initI18n } = await import('../shared/i18n')
  await initBasic()
  const { language } = await getAppConfig()
  await initI18n({ lng: language || 'zh-CN' })

  const { asyncHandlers, syncHandlers } = await import('./handlers')

  registerHandlers(asyncHandlers, true)
  registerHandlers(syncHandlers, false)

  const { port: serverPort } = await startServer(port)

  // 先输出端口让 Tauri sidecar 知道服务就绪，再启动后台服务
  process.stdout.write(`__PORT__=${serverPort}\n`)

  // 退出时停止内核并关闭系统代理，避免留下孤儿进程和代理残留
  const handleExit = (): void => {
    cleanup().finally(() => process.exit(0))
  }
  process.once('SIGTERM', handleExit)
  process.once('SIGINT', handleExit)

  // 后台服务异步启动，不阻塞端口就绪
  const { startBackgroundServices } = await import('./startup')
  startBackgroundServices().catch((err) => {
    console.error('[node-backend] Background services startup error:', err)
  })
}

main().catch((err) => {
  console.error('[node-backend] Fatal error:', err)
  process.exit(1)
})
