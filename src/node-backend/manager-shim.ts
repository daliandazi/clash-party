/**
 * `src/main/core/manager` 的 shim（L2 part A：core process manager）。
 *
 * 内核进程启停/重启/就绪等待/pid 文件/自动重启/轻量模式已迁到 Rust
 * （`src-tauri/src/core_manager.rs` + `core_process.rs` + `port_fallback.rs`）。Node 内部
 * 对这些符号的调用经 rust-bridge 走 Rust。权限（permissions）与 DNS 已迁到 Rust
 * （L2 part B），从对应 shim 重新导出。
 *
 * 签名与 `src/main/core/manager.ts` 导出的符号一致。
 */

import { rustInvoke } from './rust-bridge'

// 权限 / DNS 相关（已迁到 Rust），从对应 shim 重新导出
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
} from './permissions-shim'
export { getDefaultDevice } from './dns-shim'

export async function hasCoreProcess(): Promise<boolean> {
  return (await rustInvoke('has_core_process', [])) as boolean
}

export async function restartCore(forceStop = false): Promise<void> {
  await rustInvoke('restart_core', [forceStop])
}

export async function stopCore(force = false): Promise<void> {
  await rustInvoke('stop_core', [force])
}

export async function stopCoreForExit(): Promise<void> {
  await rustInvoke('stop_core_for_exit', [])
}

export async function startCore(detached = false, skipStop = false): Promise<Promise<void>[]> {
  // 阻塞直到内核就绪，再返回一个已 resolve 的 readiness promise
  await rustInvoke('start_core', [detached, skipStop])
  return [Promise.resolve()]
}

export async function startCoreForStartup(): Promise<Promise<void>[]> {
  // 阻塞直到内核就绪，再返回一个已 resolve 的 readiness promise，使 node 侧的附属服务
  // （订阅更新/自动切换/健康检查等，L5 未迁）在核心就绪后启动。
  await rustInvoke('start_core_for_startup', [])
  return [Promise.resolve()]
}

export async function quitWithoutCore(): Promise<void> {
  await rustInvoke('quit_without_core', [])
}

export async function keepCoreAlive(): Promise<boolean> {
  return (await rustInvoke('keep_core_alive', [])) as boolean
}

export async function checkProfileConfig(
  configPath: string,
  core = 'mihomo',
  ageSecretKey?: string
): Promise<void> {
  await rustInvoke('check_profile_config', [configPath, core, ageSecretKey ?? null])
}

export async function triggerSysProxyChecked(enable: boolean): Promise<void> {
  await rustInvoke('trigger_sys_proxy_checked', [enable])
}

export function getMihomoIpcPath(): string {
  return '' // 未在 Node 侧使用；IPC 路径由 Rust 计算
}

// 以下生命周期钩子只在 Electron main（index.ts）使用，node-backend 不解包；保留 no-op 以满足类型。
export function beginCoreInitialization(): void {
  // no-op：node-backend 不再驱动初始化阶段
}
export function completeCoreInitialization(_canStart: boolean): void {
  // no-op
}
export function initCoreWatcher(): void {
  // no-op：内核自更新监听未迁移到 Rust，由 node 侧不处理
}
export function cleanupCoreWatcher(): void {
  // no-op
}
export async function checkAdminRestartForTun(): Promise<void> {
  // no-op：仅 Electron main 使用
}
