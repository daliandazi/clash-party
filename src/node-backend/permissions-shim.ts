/**
 * `src/main/core/permissions` 的 shim（L2 part B：TUN 权限）。
 *
 * 权限检测/授权/提权重启/对话框已迁到 Rust（`src-tauri/src/permissions.rs` +
 * `admin.rs`）。Node 内部对这些符号的调用经 rust-bridge 走 Rust。
 * 签名与 `src/main/core/permissions.ts` 导出的符号一致。
 */

import { rustInvoke } from './rust-bridge'

// 会话管理员状态缓存（对照 permissions.ts 的 sessionAdminStatus）。
let sessionAdminStatus: boolean | null = null

export async function initAdminStatus(): Promise<void> {
  sessionAdminStatus = (await rustInvoke('check_admin_privileges', [])) as boolean
}

export function getSessionAdminStatus(): boolean {
  return sessionAdminStatus ?? true
}

export async function checkAdminPrivileges(): Promise<boolean> {
  return (await rustInvoke('check_admin_privileges', [])) as boolean
}

export async function checkMihomoCorePermissions(): Promise<boolean> {
  return (await rustInvoke('check_mihomo_core_permissions', [])) as boolean
}

export async function checkHighPrivilegeCore(): Promise<boolean> {
  return (await rustInvoke('check_high_privilege_core', [])) as boolean
}

export async function grantTunPermissions(): Promise<void> {
  await rustInvoke('grant_tun_permissions', [])
}

export async function restartAsAdmin(forTun = true): Promise<void> {
  await rustInvoke('restart_as_admin', [forTun])
}

export async function requestTunPermissions(): Promise<void> {
  await rustInvoke('request_tun_permissions', [])
}

export async function showTunPermissionDialog(): Promise<boolean> {
  return (await rustInvoke('show_tun_permission_dialog', [])) as boolean
}

export async function showErrorDialog(title: string, message: string): Promise<void> {
  await rustInvoke('show_error_dialog', [title, message])
}

export async function checkTunPermissions(): Promise<boolean> {
  return (await rustInvoke('check_tun_permissions', [])) as boolean
}

export async function manualGrantCorePermition(): Promise<void> {
  await rustInvoke('manual_grant_core_permition', [])
}

// 以下符号仅在 Electron main（index.ts / manager.ts 内部）使用，node-backend 不解包；
// 保留签名以满足类型，行为为 no-op / 原语义。
export function isValidCoreName(core: string): boolean {
  return ['mihomo', 'mihomo-alpha', 'mihomo-smart'].includes(core)
}
export function validateCorePath(_corePath: string): void {
  // no-op：仅 Electron 用
}
export function setStopCoreBeforeAdminRestart(_stopCore: (force?: boolean) => Promise<void>): void {
  // no-op：仅 Electron 用
}
export async function validateTunPermissionsOnStartup(
  _restartCore: () => Promise<void>
): Promise<void> {
  // no-op：仅 Electron 用
}
export async function checkAdminRestartForTun(): Promise<void> {
  // no-op：仅 Electron 用
}
