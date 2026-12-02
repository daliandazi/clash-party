/**
 * `src/main/sys/autoRun` 的 shim（L2 part B：开机启动）。
 *
 * `checkAutoRun` / `enableAutoRun` / `disableAutoRun` 已迁到 Rust
 * （`src-tauri/src/autorun.rs`）。Node 内部对这些符号的调用经 rust-bridge 走 Rust。
 */

import { rustInvoke } from './rust-bridge'

export async function checkAutoRun(): Promise<boolean> {
  return (await rustInvoke('check_auto_run', [])) as boolean
}

export async function enableAutoRun(): Promise<void> {
  await rustInvoke('enable_auto_run', [])
}

export async function disableAutoRun(): Promise<void> {
  await rustInvoke('disable_auto_run', [])
}
