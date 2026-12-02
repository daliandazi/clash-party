import { ChildProcess, execFile, spawn } from 'child_process'
import { randomUUID } from 'crypto'
import { readFile, mkdir, rm, writeFile } from 'fs/promises'
import { promisify } from 'util'
import { setTimeout as delay } from 'timers/promises'
import path from 'path'
import os from 'os'
import { existsSync, watch, type FSWatcher as NodeFSWatcher } from 'fs'
import chokidar, { type FSWatcher as ChokidarWatcher } from 'chokidar'
import { app, ipcMain } from 'electron'
import { mainWindow } from '../window'
import {
  getAppConfig,
  getControledMihomoConfig,
  getProfileItem,
  patchControledMihomoConfig,
  setControledMihomoPorts,
  manageSmartOverride
} from '../config'
import {
  dataDir,
  coreLogPath,
  mihomoCoreDir,
  mihomoCorePath,
  mihomoProfileWorkDir,
  mihomoTestDir,
  mihomoWorkConfigPath,
  mihomoWorkDir
} from '../utils/dirs'
import { uploadRuntimeConfigIfChanged } from '../resolve/gistApi'
import { startMonitor } from '../resolve/trafficMonitor'
import { ensureRuntimeFiles, safeShowErrorBox } from '../utils/init'
import { parseAgeSecretKeys } from '../utils/age'
import i18next from '../../shared/i18n'
import { DEFAULT_MIHOMO_PORTS } from '../../shared/appConfig'
import { managerLogger } from '../utils/logger'
import { createCoreLogWritableStream } from '../utils/logFile'
import {
  startMihomoTraffic,
  startMihomoConnections,
  startMihomoLogs,
  startMihomoMemory,
  stopMihomoConnections,
  stopMihomoTraffic,
  stopMihomoLogs,
  stopMihomoMemory,
  patchMihomoConfig,
  getAxios,
  getMihomoRuntimeConfig
} from './mihomoApi'
import { generateProfile } from './factory'
import {
  checkAdminRestartForTun as checkAdminRestartForTunWithRestart,
  getSessionAdminStatus,
  setStopCoreBeforeAdminRestart
} from './permissions'
import {
  cleanupSocketFile,
  cleanupWindowsNamedPipes,
  validateWindowsPipeAccess,
  waitForCoreReady,
  verifyProcessOwner
} from './process'
import { setPublicDNS, recoverDNS } from './dns'
import { CORE_PORT_FIELDS, planPortReassignment, type CorePorts } from './portFallback'
import { triggerSysProxy } from '../sys/sysproxy'

// 重新导出权限相关函数
export {
  initAdminStatus,
  getSessionAdminStatus,
  checkAdminPrivileges,
  checkMihomoCorePermissions,
  checkHighPrivilegeCore,
  grantTunPermissions,
  restartAsAdmin,
  requestTunPermissions,
  showTunPermissionDialog,
  showErrorDialog,
  checkTunPermissions,
  manualGrantCorePermition
} from './permissions'

export { getDefaultDevice } from './dns'

const execFilePromise = promisify(execFile)
const ctlParam = process.platform === 'win32' ? '-ext-ctl-pipe' : '-ext-ctl-unix'
const coreHookTimeout = 30000
const automaticRestartDelay = 750
const coreProcessNames = ['mihomo', 'mihomo-alpha', 'mihomo-smart'] as const

let child: ChildProcess | null = null
let isRestarting = false
let coreOperationPhase: 'initializing' | 'ready' | 'blocked' | 'shutting-down' = 'ready'
let coreOperationTail: Promise<void> = Promise.resolve()
let pendingRestart: Promise<void> | null = null
let cancelActiveStartup: ((reason: Error) => void) | null = null
let automaticRestartController: AbortController | null = null

// 文件监听器
let coreWatcher: ChokidarWatcher | null = null

type CoreStartupMode = 'log' | 'post-up'

interface CoreStartupHook {
  hookDir: string
  upFile: string
  upFileName: string
  postUpCommand: string
  postDownCommand: string
}

interface CoreHookWaiter {
  promise: Promise<void>
  attachProcess: (process: ChildProcess) => void
}

export function hasCoreProcess(): boolean {
  return Boolean(child && !child.killed && child.exitCode === null && child.signalCode === null)
}

export function beginCoreInitialization(): void {
  coreOperationPhase = 'initializing'
}

export function completeCoreInitialization(canStart: boolean): void {
  if (coreOperationPhase !== 'shutting-down') {
    coreOperationPhase = canStart ? 'ready' : 'blocked'
  }
}

function ensureCoreOperationAllowed(): void {
  if (coreOperationPhase === 'initializing') {
    throw new Error('Core is still initializing')
  }
  if (coreOperationPhase === 'blocked') {
    throw new Error('Core startup is unavailable because startup safety checks did not pass')
  }
  if (coreOperationPhase === 'shutting-down') {
    throw new Error('Core startup was cancelled because the application is shutting down')
  }
}

function ensureNotShuttingDown(): void {
  if (coreOperationPhase === 'shutting-down') {
    throw new Error('Core startup was cancelled because the application is shutting down')
  }
}

function runCoreOperation<T>(operation: () => Promise<T>): Promise<T> {
  const current = coreOperationTail.then(operation, operation)
  coreOperationTail = current.then(
    () => undefined,
    () => undefined
  )
  return current
}

function cancelAutomaticRestart(): void {
  automaticRestartController?.abort()
  automaticRestartController = null
}

function shellQuote(value: string): string {
  return `'${value.replace(/'/g, "'\\''")}'`
}

function hookTouchCommand(file: string): string {
  return process.platform === 'win32' ? `type nul > ${file}` : `: > ${shellQuote(file)}`
}

function coreHookDir(): string {
  if (process.platform === 'win32' && process.env.ProgramData) {
    return path.join(process.env.ProgramData, 'mihomo-party', 'core-hooks')
  }

  return path.join(dataDir(), 'core-hooks')
}

async function createCoreStartupHook(): Promise<CoreStartupHook> {
  const runId = randomUUID()
  const hookDir = coreHookDir()

  await rm(hookDir, { recursive: true, force: true })
  await mkdir(hookDir, { recursive: true })

  const upFileName = `${runId}.up`
  const downFileName = `${runId}.down`
  const upFile = path.join(hookDir, upFileName)
  const downFile = path.join(hookDir, downFileName)

  return {
    hookDir,
    upFile,
    upFileName,
    postUpCommand: hookTouchCommand(upFile),
    postDownCommand: hookTouchCommand(downFile)
  }
}

function createCoreHookWaiter(hook: CoreStartupHook): CoreHookWaiter {
  let watcher: NodeFSWatcher | undefined
  let timer: NodeJS.Timeout | undefined
  let attachedProcess: ChildProcess | undefined
  let completed = false

  let resolvePromise: () => void
  let rejectPromise: (reason?: unknown) => void

  const cleanup = (): void => {
    if (timer) {
      clearTimeout(timer)
      timer = undefined
    }
    if (watcher) {
      watcher.close()
      watcher = undefined
    }
    if (attachedProcess) {
      attachedProcess.off('close', handleClose)
      attachedProcess = undefined
    }
  }

  const complete = (error?: unknown): void => {
    if (completed) return
    completed = true
    cleanup()
    if (error) {
      rejectPromise(error)
    } else {
      resolvePromise()
    }
  }

  const handleClose = (code: number | null, signal: NodeJS.Signals | null): void => {
    complete(new Error(`Core startup failed before post-up, code: ${code}, signal: ${signal}`))
  }

  const promise = new Promise<void>((resolve, reject) => {
    resolvePromise = resolve
    rejectPromise = reject

    watcher = watch(hook.hookDir, (_eventType, filename) => {
      const changedFile = filename?.toString()
      if (changedFile === hook.upFileName || (!changedFile && existsSync(hook.upFile))) {
        complete()
      }
    })

    watcher.on('error', complete)

    timer = setTimeout(() => {
      complete(new Error(`Timed out waiting for core post-up: ${coreHookTimeout}ms`))
    }, coreHookTimeout)
  })

  return {
    promise,
    attachProcess: (process) => {
      attachedProcess = process
      attachedProcess.once('close', handleClose)
    }
  }
}

async function stopPidFileCore(): Promise<void> {
  const pidPath = path.join(dataDir(), 'core.pid')
  if (!existsSync(pidPath)) return

  const pidString = await readFile(pidPath, 'utf-8').catch(() => '')
  const pid = parseInt(pidString.trim())
  if (!isNaN(pid)) {
    try {
      if (await verifyProcessOwner(pid, coreProcessNames)) {
        process.kill(pid, 'SIGINT')
        const deadline = Date.now() + 500
        let stillRunning = true
        while (stillRunning && Date.now() < deadline) {
          await new Promise((resolve) => setTimeout(resolve, 50))
          try {
            process.kill(pid, 0)
          } catch {
            stillRunning = false
          }
        }
        if (stillRunning) {
          try {
            process.kill(pid, 'SIGKILL')
          } catch {
            // ignore
          }
        }
      } else {
        managerLogger.info(`PID ${pid} is not a known mihomo process, skipping kill`)
      }
    } catch {
      // ignore
    }
  }

  await rm(pidPath).catch(() => {})
}

// 记录所有由 Party 启动的 core，不只记录「轻量模式」core。
//
// 背景：
// - 旧实现只在 quitWithoutCore()/keepCoreAlive() 场景写 core.pid；
// - Linux attached core 额外用一个 watchdog 监听主进程 stdin，主进程异常退出后
//   watchdog 会 kill -9 mihomo；
// - 这让 Electron 主进程 crash 时，代理也会被一并杀掉，用户看到的是“APP 崩溃后代理失效”。
//
// 新策略：
// - attached/detached core 都写 core.pid；
// - 正常退出仍通过 stopCoreForExit()/stopCore() 显式清理；
// - 异常退出时不再依赖 watchdog 杀 core，让已启动的代理尽量继续服务；
// - 下次启动时 stopPidFileCore() 会在“新配置已成功生成并校验”之后接管/清理旧 core。
//
// 不要轻易恢复旧 watchdog。恢复它会重新引入“主进程崩溃 => core 被杀 => 代理断开”的故障模式。
async function writeCorePidFile(pid: number | undefined): Promise<void> {
  if (!pid) return

  try {
    await writeFile(path.join(dataDir(), 'core.pid'), pid.toString())
  } catch (error) {
    managerLogger.warn('Failed to write core pid file', error)
  }
}

// 初始化核心文件监听
export function initCoreWatcher(): void {
  if (coreWatcher) return

  coreWatcher = chokidar.watch(path.join(mihomoCoreDir(), 'meta-update'), {})
  coreWatcher.on('unlinkDir', async () => {
    // 等待核心自我更新完成，避免与核心自动重启产生竞态
    await new Promise((resolve) => setTimeout(resolve, 3000))
    try {
      await restartCore(true)
    } catch (e) {
      safeShowErrorBox('mihomo.error.coreStartFailed', `${e}`)
    }
  })

  // 监听 restartCore 事件（用于 DNS 状态恢复等场景，避免循环依赖）
  ipcMain.removeAllListeners('restartCore')
  ipcMain.on('restartCore', async () => {
    await restartCore()
    mainWindow?.webContents.send('appConfigUpdated')
  })
}

// 清理核心文件监听
export function cleanupCoreWatcher(): void {
  if (coreWatcher) {
    coreWatcher.close()
    coreWatcher = null
  }
}

// 动态生成 IPC 路径
export const getMihomoIpcPath = (): string => {
  if (process.platform === 'win32') {
    const isAdmin = getSessionAdminStatus()
    const sessionId = process.env.SESSIONNAME || process.env.USERNAME || 'default'
    const processId = process.pid

    return isAdmin
      ? `\\\\.\\pipe\\MihomoParty\\mihomo-admin-${sessionId}-${processId}`
      : `\\\\.\\pipe\\MihomoParty\\mihomo-user-${sessionId}-${processId}`
  }

  const uid = process.getuid?.() || 'unknown'
  const processId = process.pid
  return `/tmp/mihomo-party-${uid}-${processId}.sock`
}

// 核心配置接口
interface CoreConfig {
  corePath: string
  workDir: string
  safePath?: string
  ipcPath: string
  logLevel: LogLevel
  tunEnabled: boolean
  autoSetDNS: boolean
  cpuPriority: string
  ageSecretKey?: string
  detached: boolean
  startupMode: CoreStartupMode
  startupHook?: CoreStartupHook
}

function buildCoreEnv(safePath?: string, ageSecretKey?: string): NodeJS.ProcessEnv {
  const env = { ...process.env }
  const normalizedAgeSecretKey = parseAgeSecretKeys(ageSecretKey).join('\n')
  if (normalizedAgeSecretKey) {
    env.CLASH_AGE_SECRET_KEY = normalizedAgeSecretKey
  }
  if (!safePath) return env

  const existingSafePaths = env.SAFE_PATHS?.split(path.delimiter).filter(Boolean) ?? []
  env.SAFE_PATHS = existingSafePaths.includes(safePath)
    ? existingSafePaths.join(path.delimiter)
    : [...existingSafePaths, safePath].join(path.delimiter)
  return env
}

// 运行时切换阶段只放“会影响当前 core/系统网络状态”的动作。
//
// 这些动作必须和配置生成/校验解耦：
// - cleanupSocketFile() 可能移除当前 IPC socket；
// - setPublicDNS() 会修改系统 DNS；
// - stopCoreInternal() 会杀掉当前 core。
//
// 如果在配置校验之前执行这些动作，一份坏配置就能把原本可用的代理打断。
// 因此 prepareCore() 负责生成和校验，prepareCoreRuntime() 只在确认要切换到新 core 后执行。
async function prepareCoreRuntime(config: CoreConfig): Promise<void> {
  await cleanupSocketFile()

  if (config.tunEnabled && config.autoSetDNS) {
    ensureNotShuttingDown()
    try {
      await setPublicDNS()
    } catch (error) {
      managerLogger.error('set dns failed', error)
    }
    ensureNotShuttingDown()
  }
}

interface PrepareCoreOptions {
  // true 表示只准备“可启动的新 core 配置”，暂不触碰当前运行时。
  //
  // restartCore() 使用这个模式实现两阶段切换：
  //   1. 先 generateProfile + mihomo -t 校验候选配置；
  //   2. 校验通过后，才停旧 core、清 socket、设置 DNS、启动新 core。
  //
  // 这个开关是稳定性边界，不是性能优化。它防止订阅节点改名、override 引用过期等
  // 配置错误把当前可用 core 先杀掉。
  deferRuntimeSwitch?: boolean
}

// 准备核心配置
async function prepareCore(
  detached: boolean,
  skipStop = false,
  options: PrepareCoreOptions = {}
): Promise<CoreConfig> {
  await ensureRuntimeFiles()

  const [appConfig, mihomoConfig] = await Promise.all([getAppConfig(), getControledMihomoConfig()])

  const {
    core = 'mihomo',
    autoSetDNS = true,
    diffWorkDir = false,
    mihomoCpuPriority = 'PRIORITY_NORMAL',
    coreStartupMode = 'log',
    testProfileOnStart = true
  } = appConfig

  const { 'log-level': logLevel = 'info' as LogLevel, tun } = mihomoConfig

  // 管理 Smart 内核覆写配置
  await manageSmartOverride()

  // 端口被占用时内核仍能启动，但对应入站不会监听（运行时端口变成 0），系统代理会
  // 指向死端口。启动前检查，被占用就换到附近的空闲端口并写回配置，让后续生成的
  // profile 和系统代理都使用新端口。
  await reassignOccupiedPorts(mihomoConfig)

  // generateProfile 会把当前 profile/override 合成 work/config.yaml。
  // checkProfile() 紧随其后做 mihomo -t 语义校验；这一步可能因为代理组引用
  // 不存在节点而失败。失败时必须只返回错误，不应该影响仍在运行的旧 core。
  const current = await generateProfile()
  const ageSecretKey = (await getProfileItem(current))?.ageSecretKey || ''
  if (testProfileOnStart) {
    await checkProfile(current, core, diffWorkDir, ageSecretKey)
  }

  // 获取动态 IPC 路径
  const ipcPath = getMihomoIpcPath()
  managerLogger.info(`Using IPC path: ${ipcPath}`)

  if (process.platform === 'win32') {
    await validateWindowsPipeAccess(ipcPath)
  }

  const startupMode: CoreStartupMode = coreStartupMode === 'post-up' ? 'post-up' : 'log'
  const startupHook =
    !detached && startupMode === 'post-up' ? await createCoreStartupHook() : undefined

  const config = {
    corePath: mihomoCorePath(core),
    workDir: diffWorkDir ? mihomoProfileWorkDir(current) : mihomoWorkDir(),
    safePath: diffWorkDir ? mihomoWorkDir() : undefined,
    ipcPath,
    logLevel,
    tunEnabled: tun?.enable ?? false,
    autoSetDNS,
    cpuPriority: mihomoCpuPriority,
    ageSecretKey,
    detached,
    startupMode,
    startupHook
  }

  if (!options.deferRuntimeSwitch) {
    if (!skipStop && hasCoreProcess()) {
      // 普通 startCore() 语义保持不变：启动前先停止已有 child。
      // restartCore() 不走这里，它会先 deferRuntimeSwitch 完成候选配置校验。
      await stopCoreInternal()
    } else {
      // 清理轻量模式或上次异常退出遗留的后台核心。必须在配置校验通过之后执行，
      // 避免新配置坏掉时杀死仍可用的旧核心。
      await stopPidFileCore()
    }
    await prepareCoreRuntime(config)
  }

  return config
}

async function reassignOccupiedPorts(mihomoConfig: Partial<IMihomoConfig>): Promise<void> {
  // 本应用自己的旧内核（运行中的 child，或轻量模式/异常退出留下的 core.pid）稍后会被
  // 停掉，它占着的端口不算冲突，否则每次重启都会把端口挪走。
  if (hasCoreProcess() || existsSync(path.join(dataDir(), 'core.pid'))) return

  const ports: CorePorts = {}
  for (const field of CORE_PORT_FIELDS) {
    const value = mihomoConfig[field]
    if (typeof value === 'number') ports[field] = value
  }
  const changes = await planPortReassignment(ports)
  if (changes.length === 0) return

  for (const { field, from, to } of changes) {
    managerLogger.warn(`${field} ${from} is in use by another program, switching to ${to}`)
  }
  await setControledMihomoPorts(Object.fromEntries(changes.map((c) => [c.field, c.to])))
  mainWindow?.webContents.send('controledMihomoConfigUpdated')
}

// 启动核心进程
function spawnCoreProcess(config: CoreConfig): ChildProcess {
  const {
    corePath,
    workDir,
    safePath,
    ipcPath,
    cpuPriority,
    ageSecretKey,
    detached,
    startupMode,
    startupHook
  } = config

  const args = ['-d', workDir, ctlParam, ipcPath]
  if (startupHook) {
    args.push('-post-up', startupHook.postUpCommand, '-post-down', startupHook.postDownCommand)
    managerLogger.info(`Core startup mode: post-up, post-up command: ${startupHook.postUpCommand}`)
  } else if (!detached) {
    managerLogger.info(`Core startup mode: ${startupMode}`)
  }

  const proc = spawn(corePath, args, {
    detached,
    stdio: detached ? 'ignore' : undefined,
    env: buildCoreEnv(safePath, ageSecretKey)
  })

  if (process.platform === 'win32' && proc.pid) {
    os.setPriority(
      proc.pid,
      os.constants.priority[cpuPriority as keyof typeof os.constants.priority]
    )
  }

  if (!detached) {
    const fileOut = createCoreLogWritableStream(coreLogPath)
    const fileErr = createCoreLogWritableStream(coreLogPath)
    // 不用 pipe()——pipe 会消费 stdout 使 setupCoreListeners 的 data 监听器收不到数据
    // 改为手动 on('data')，同时写文件和保留 data 事件
    proc.stdout?.on('data', (chunk: Buffer) => fileOut.write(chunk))
    proc.stderr?.on('data', (chunk: Buffer) => fileErr.write(chunk))
    proc.stdout?.on('end', () => fileOut.end())
    proc.stderr?.on('end', () => fileErr.end())
  }

  return proc
}

// 让内核监听 expectedPort：运行时端口不符（如被占用后为 0）就 PATCH 重绑，返回最终端口。
// 直接用 axios 而非 patchMihomoConfig，避免触发 restartCore 逻辑
async function bindMixedPort(
  expectedPort: number,
  maxRetries: number,
  baseDelayMs: number
): Promise<number | undefined> {
  for (let attempt = 1; ; attempt++) {
    const { 'mixed-port': actualPort } = await getMihomoRuntimeConfig()
    if (actualPort === expectedPort) {
      if (attempt > 1) {
        managerLogger.info(`mixed-port ${expectedPort} bound successfully on attempt ${attempt}`)
      }
      return actualPort
    }
    if (attempt > maxRetries) return actualPort

    managerLogger.warn(
      `mixed-port mismatch: expected ${expectedPort}, got ${actualPort} (attempt ${attempt}/${maxRetries})`
    )
    await new Promise((r) => setTimeout(r, baseDelayMs * attempt))
    try {
      const instance = await getAxios()
      await instance.patch('/configs', { 'mixed-port': expectedPort })
    } catch (e) {
      managerLogger.warn(`PATCH mixed-port failed on attempt ${attempt}:`, e)
    }
  }
}

// 验证 mixed-port 是否绑定成功，失败时重试 PATCH
// 场景：旧进程退出后端口处于 TIME_WAIT，新核心启动时绑定失败
async function verifyPortBinding(): Promise<void> {
  const { 'mixed-port': expectedPort } = await getControledMihomoConfig()
  if (!expectedPort) return

  const MAX_RETRIES = 3
  const actualPort = await bindMixedPort(expectedPort, MAX_RETRIES, 1000)
  if (actualPort !== expectedPort) {
    managerLogger.error(
      `Failed to bind mixed-port ${expectedPort} after ${MAX_RETRIES} retries, ` +
        `current port: ${actualPort}. System proxy may not work.`
    )
  }
}

// 开启系统代理前调用：内核没在 mixed-port 上监听时，系统代理会指向一个死端口导致断网，
// 必须如实报错而不是假装成功
export async function ensureMixedPortListening(): Promise<void> {
  const { 'mixed-port': expectedPort = DEFAULT_MIHOMO_PORTS.mixed } =
    await getControledMihomoConfig()

  let actualPort: number | undefined
  try {
    actualPort = await bindMixedPort(expectedPort, 2, 300)
  } catch (e) {
    managerLogger.warn('Failed to query core runtime config', e)
    throw new Error(i18next.t('mihomo.error.coreNotRunning'))
  }
  if (actualPort !== expectedPort) {
    throw new Error(i18next.t('mihomo.error.mixedPortUnavailable', { port: expectedPort }))
  }
}

export async function triggerSysProxyChecked(enable: boolean): Promise<void> {
  if (enable) await ensureMixedPortListening()
  await triggerSysProxy(enable)
}

// 设置核心进程事件监听
function setupCoreListeners(
  proc: ChildProcess,
  config: CoreConfig,
  hookWaiter: CoreHookWaiter | undefined,
  resolve: (value: Promise<void>[]) => void,
  reject: (reason: unknown) => void
): void {
  const { logLevel, startupMode } = config
  let startupSettled = false
  const startupTimer =
    startupMode === 'log'
      ? setTimeout(() => {
          rejectStartup(new Error(`Timed out waiting for core API readiness: ${coreHookTimeout}ms`))
        }, coreHookTimeout)
      : undefined

  const resolveStartup = (value: Promise<void>[]): void => {
    if (startupSettled) return
    startupSettled = true
    if (startupTimer) clearTimeout(startupTimer)
    resolve(value)
  }

  const rejectStartup = (reason: unknown): void => {
    if (startupSettled) return
    startupSettled = true
    if (startupTimer) clearTimeout(startupTimer)
    reject(reason)
  }

  const startMihomoApiStreams = async (): Promise<void> => {
    await waitForCoreReady()
    await getAxios(true)
    await Promise.all([
      startMihomoTraffic(),
      startMihomoConnections(),
      startMihomoLogs(),
      startMihomoMemory()
    ])
  }

  const completeCoreStartup = async (): Promise<void> => {
    try {
      mainWindow?.webContents.send('groupsUpdated')
      mainWindow?.webContents.send('rulesUpdated')
      await uploadRuntimeConfigIfChanged()
    } catch (error) {
      managerLogger.warn('Failed to sync runtime config to Gist', error)
    }
    await patchMihomoConfig({ 'log-level': logLevel })

    // 异步验证 mixed-port 绑定，不阻塞启动流程
    verifyPortBinding().catch((e) => {
      managerLogger.warn('Port binding verification failed:', e)
    })
  }

  proc.on('close', async (code, signal) => {
    managerLogger.info(`Core closed, code: ${code}, signal: ${signal}`)

    if (child === proc) {
      child = null
    }

    if (coreOperationPhase === 'shutting-down') {
      rejectStartup(new Error('Core closed because the application is shutting down'))
      return
    }

    if (isRestarting) {
      managerLogger.info('Core closed during restart, skipping auto-restart')
      rejectStartup(new Error('Core startup was interrupted by restart'))
      return
    }

    if (coreOperationPhase === 'ready') {
      managerLogger.info('Try Restart Core after unexpected exit')
      try {
        await restartCoreAfterUnexpectedExit()
        resolveStartup([])
      } catch (error) {
        managerLogger.error('Automatic core recovery failed', error)
        rejectStartup(error)
      }
    } else {
      await runCoreOperation(() => stopCoreInternal())
      rejectStartup(new Error(`Core exited before startup completed, code: ${code}`))
    }
  })

  proc.stdout?.on('data', async (data) => {
    const str = data.toString()

    // TUN 权限错误
    if (str.includes('configure tun interface: operation not permitted')) {
      patchControledMihomoConfig({ tun: { enable: false } })
      mainWindow?.webContents.send('controledMihomoConfigUpdated')
      ipcMain.emit('updateTrayMenu')
      rejectStartup(i18next.t('tun.error.tunPermissionDenied'))
      return
    }

    // 控制器监听错误
    const isControllerError =
      (process.platform !== 'win32' && str.includes('External controller unix listen error')) ||
      (process.platform === 'win32' && str.includes('External controller pipe listen error'))

    if (isControllerError) {
      managerLogger.error('External controller listen error detected:', str)

      if (process.platform === 'win32') {
        managerLogger.info('Attempting Windows pipe cleanup and retry...')
        try {
          await cleanupWindowsNamedPipes(true)
          await new Promise((r) => setTimeout(r, 2000))
        } catch (cleanupError) {
          managerLogger.error('Pipe cleanup failed:', cleanupError)
        }
      }

      rejectStartup(i18next.t('mihomo.error.externalControllerListenError'))
      return
    }

    if (startupMode === 'post-up') {
      return
    }

    // API 就绪
    const isApiReady =
      (process.platform !== 'win32' && str.includes('RESTful API unix listening at')) ||
      (process.platform === 'win32' && str.includes('RESTful API pipe listening at'))

    if (isApiReady) {
      resolveStartup([
        new Promise((innerResolve) => {
          proc.stdout?.on('data', async (innerData) => {
            if (
              innerData
                .toString()
                .toLowerCase()
                .includes('start initial compatible provider default')
            ) {
              completeCoreStartup()
                .then(() => innerResolve())
                .catch((error) => {
                  managerLogger.warn('Failed to complete core startup', error)
                  innerResolve()
                })
            }
          })
        })
      ])

      await startMihomoApiStreams()
    }
  })

  if (startupMode === 'post-up') {
    if (!hookWaiter) {
      rejectStartup(new Error('Core post-up startup mode requires a startup hook'))
      return
    }

    hookWaiter.promise
      .then(async () => {
        managerLogger.info('Core post-up hook triggered')
        await startMihomoApiStreams()
        resolveStartup([completeCoreStartup()])
      })
      .catch(rejectStartup)
  }

  cancelActiveStartup = (reason) => rejectStartup(reason)
}

interface CoreStartAttempt {
  readiness: Promise<Promise<void>[]>
}

async function startCoreInternal(detached = false, skipStop = false): Promise<CoreStartAttempt> {
  ensureNotShuttingDown()
  const config = await prepareCore(detached, skipStop)
  return startPreparedCore(config)
}

async function startPreparedCore(config: CoreConfig): Promise<CoreStartAttempt> {
  ensureNotShuttingDown()
  const hookWaiter = config.startupHook ? createCoreHookWaiter(config.startupHook) : undefined
  const proc = spawnCoreProcess(config)
  hookWaiter?.attachProcess(proc)
  child = proc
  // 见 writeCorePidFile() 的注释：pid 文件现在是异常退出后的接管边界。
  // 它替代了 Linux watchdog 的“主进程退出即杀 core”策略。
  await writeCorePidFile(proc.pid)

  if (config.detached) {
    managerLogger.info(
      `Core process detached successfully on ${process.platform}, PID: ${proc.pid}`
    )
    proc.unref()
    return { readiness: Promise.resolve([new Promise(() => {})]) }
  }

  const readiness = new Promise<Promise<void>[]>((resolve, reject) => {
    setupCoreListeners(proc, config, hookWaiter, resolve, reject)
  })
  const activeCancel = cancelActiveStartup
  readiness.then(
    () => {
      if (cancelActiveStartup === activeCancel) cancelActiveStartup = null
    },
    () => {
      if (cancelActiveStartup === activeCancel) cancelActiveStartup = null
    }
  )

  return {
    readiness
  }
}

// 互斥只覆盖 prepare/spawn；API-ready 等待在队列外进行，避免 close handler 自重启死锁。
function queueCoreStart(detached = false, skipStop = false): Promise<Promise<void>[]> {
  return runCoreOperation(async () => {
    ensureNotShuttingDown()
    if (!detached && !skipStop && hasCoreProcess()) {
      return { readiness: Promise.resolve<Promise<void>[]>([]) }
    }
    return startCoreInternal(detached, skipStop)
  }).then((attempt) => attempt.readiness)
}

export function startCore(detached = false, skipStop = false): Promise<Promise<void>[]> {
  ensureCoreOperationAllowed()
  return queueCoreStart(detached, skipStop)
}

// 启动期唯一的例外入口：安全检查通过后由主流程调用，仍受退出状态保护。
export function startCoreForStartup(): Promise<Promise<void>[]> {
  if (coreOperationPhase === 'blocked') {
    throw new Error('Core startup is unavailable because startup safety checks did not pass')
  }
  ensureNotShuttingDown()
  return queueCoreStart()
}

async function stopCoreInternal(force = false, cancelStartup = true): Promise<void> {
  if (!force && process.platform === 'darwin') {
    try {
      await recoverDNS()
    } catch (error) {
      managerLogger.error('recover dns failed', error)
    }
  }

  stopCoreProcessAndStreams(cancelStartup)

  await cleanupStoppedCoreResources()
}

function stopCoreProcessAndStreams(cancelStartup = true): void {
  if (cancelStartup) {
    cancelActiveStartup?.(new Error('Core startup was cancelled by a stop request'))
    cancelActiveStartup = null
  }
  if (child) {
    child.removeAllListeners()
    child.kill('SIGINT')
    child = null
  }

  stopMihomoTraffic()
  stopMihomoConnections()
  stopMihomoLogs()
  stopMihomoMemory()
}

async function cleanupStoppedCoreResources(): Promise<void> {
  try {
    await getAxios(true)
  } catch (error) {
    managerLogger.warn('Failed to refresh axios instance:', error)
  }

  await stopPidFileCore()
  await cleanupSocketFile()
}

export async function stopCore(force = false): Promise<void> {
  ensureCoreOperationAllowed()
  cancelAutomaticRestart()
  return runCoreOperation(() => stopCoreInternal(force))
}

// 退出不排队等待启动/重启完成：先同步终止子进程，再做有界清理。
export async function stopCoreForExit(): Promise<void> {
  coreOperationPhase = 'shutting-down'
  cancelAutomaticRestart()
  stopCoreProcessAndStreams()
  await Promise.allSettled([
    recoverDNS({ force: true, timeout: 750 }),
    cleanupStoppedCoreResources()
  ])
}

setStopCoreBeforeAdminRestart(stopCore)

async function restartCoreOnce(forceStop: boolean): Promise<void> {
  const startAttempt = await runCoreOperation(async () => {
    // 两阶段重启，顺序不能反过来：
    //
    // 旧实现是 stop old core -> generate/check new config -> start new core。
    // 这个顺序在配置错误时会直接断网：旧 core 已经被 SIGINT，新 core 因 mihomo -t
    // 失败无法启动。典型错误是订阅节点改名后，override/proxy-group 仍引用旧节点名：
    //   proxy group[0]: 自动选择: 'xxx' not found
    //
    // 新实现先准备并校验候选配置。只有候选配置通过后，才真正停旧 core 并切换运行时。
    // 这样配置失败会暴露给 UI/日志，但当前代理继续运行。
    const config = await prepareCore(false, true, { deferRuntimeSwitch: true })
    await stopCoreInternal(forceStop)
    await prepareCoreRuntime(config)
    return startPreparedCore(config)
  })
  await startAttempt.readiness
}

function trackCoreRestart(operation: () => Promise<void>): Promise<void> {
  if (pendingRestart) return pendingRestart

  isRestarting = true
  const restart = operation().finally(() => {
    isRestarting = false
    if (pendingRestart === restart) pendingRestart = null
  })
  pendingRestart = restart
  return restart
}

async function restartCoreAfterUnexpectedExit(): Promise<void> {
  ensureCoreOperationAllowed()
  const controller = new AbortController()
  automaticRestartController = controller
  try {
    await trackCoreRestart(async () => {
      try {
        await restartCoreOnce(true)
      } catch (error) {
        if (controller.signal.aborted || coreOperationPhase === 'shutting-down') throw error

        managerLogger.warn('Automatic core restart failed (attempt 1/2), retrying', error)
        await delay(automaticRestartDelay, undefined, { signal: controller.signal })
        await restartCoreOnce(true)
      }
    })
  } finally {
    if (automaticRestartController === controller) automaticRestartController = null
  }
}

export function restartCore(forceStop = false): Promise<void> {
  ensureCoreOperationAllowed()
  return trackCoreRestart(() => restartCoreOnce(forceStop))
}

// 保持核心运行
export async function keepCoreAlive(): Promise<boolean> {
  try {
    await startCore(true)
    return Boolean(child?.pid)
  } catch (e) {
    safeShowErrorBox('mihomo.error.coreStartFailed', `${e}`)
    return false
  }
}

// 退出但保持核心运行
export async function quitWithoutCore(): Promise<void> {
  managerLogger.info(`Starting lightweight mode on platform: ${process.platform}`)
  if (!(await keepCoreAlive())) return
  await startMonitor(true)
  managerLogger.info('Exiting main process, core will continue running in background')
  app.exit()
}

// 检查配置文件
async function checkProfile(
  current: string | undefined,
  core: string = 'mihomo',
  diffWorkDir: boolean = false,
  ageSecretKey?: string
): Promise<void> {
  await checkProfileConfig(
    diffWorkDir ? mihomoWorkConfigPath(current) : mihomoWorkConfigPath('work'),
    core,
    ageSecretKey
  )
}

export async function checkProfileConfig(
  configPath: string,
  core: string = 'mihomo',
  ageSecretKey?: string
): Promise<void> {
  const corePath = mihomoCorePath(core)

  try {
    await execFilePromise(corePath, ['-t', '-f', configPath, '-d', mihomoTestDir()], {
      env: buildCoreEnv(undefined, ageSecretKey)
    })
  } catch (error) {
    managerLogger.error('Profile check failed', error)

    if (error instanceof Error && 'stdout' in error) {
      const { stdout, stderr } = error as { stdout: string; stderr?: string }
      managerLogger.info('Profile check stdout', stdout)
      managerLogger.info('Profile check stderr', stderr)

      const errorLines = stdout
        .split('\n')
        .filter((line) => line.includes('level=error') || line.includes('error'))
        .map((line) => {
          if (line.includes('level=error')) {
            return line.split('level=error')[1]?.trim() || line
          }
          return line.trim()
        })
        .filter((line) => line.length > 0)

      if (errorLines.length === 0) {
        const allLines = stdout.split('\n').filter((line) => line.trim().length > 0)
        throw new Error(`${i18next.t('mihomo.error.profileCheckFailed')}:\n${allLines.join('\n')}`)
      } else {
        throw new Error(
          `${i18next.t('mihomo.error.profileCheckFailed')}:\n${errorLines.join('\n')}`
        )
      }
    } else {
      throw new Error(`${i18next.t('mihomo.error.profileCheckFailed')}: ${error}`)
    }
  }
}

// 权限检查入口（从 permissions.ts 调用）
export async function checkAdminRestartForTun(): Promise<void> {
  await checkAdminRestartForTunWithRestart(restartCore)
}
