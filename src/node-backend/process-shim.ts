/**
 * `src/main/core/process` 的 shim（L2 part A）。
 *
 * 进程辅助（cleanupSocketFile / waitForCoreReady / verifyProcessOwner / IPC 路径）已迁到
 * Rust（`src-tauri/src/core_process.rs`）。Node 内部只剩 `trafficMonitor.ts` 用到
 * `verifyProcessOwner`，经 rust-bridge 走 Rust。
 */

import { rustInvoke } from './rust-bridge'

export async function verifyProcessOwner(
  pid: number,
  expectedNames: readonly string[]
): Promise<boolean> {
  return (await rustInvoke('verify_process_owner', [pid, expectedNames])) as boolean
}

// 以下符号只在 manager（已重定向）内使用，node-backend 不再直接引用；保留签名以防未来引用。
export async function cleanupSocketFile(): Promise<void> {
  await rustInvoke('cleanup_socket_file', [])
}
export async function waitForCoreReady(): Promise<void> {
  await rustInvoke('wait_for_core_ready', [])
}
export async function validateWindowsPipeAccess(pipePath: string): Promise<void> {
  await rustInvoke('validate_windows_pipe_access', [pipePath])
}
export async function cleanupWindowsNamedPipes(thorough = false): Promise<void> {
  await rustInvoke('cleanup_windows_named_pipes', [thorough])
}
