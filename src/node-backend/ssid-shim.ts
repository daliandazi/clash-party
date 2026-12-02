/**
 * `src/main/sys/ssid` 的 shim（L2 part B：SSID 监听与切换）。
 *
 * `getCurrentSSID` / `startSSIDCheck` / `stopSSIDCheck` 已迁到 Rust（`src-tauri/src/ssid.rs`），
 * 监听由 Rust 在 setup 时自行开启。Node 内部对这些符号的调用经 rust-bridge 走 Rust；
 * `startSSIDCheck` 走 Rust 但监听本身由 Rust 负责，这里不再重复启停（与「由 Rust 开启监听」一致）。
 */

import { rustInvoke } from './rust-bridge'

export async function getCurrentSSID(): Promise<string | undefined> {
  const v = await rustInvoke('get_current_ssid', [])
  return typeof v === 'string' ? v : undefined
}

export async function startSSIDCheck(): Promise<void> {
  await rustInvoke('start_ssid_check', [])
}

export function stopSSIDCheck(): void {
  void rustInvoke('stop_ssid_check', [])
}
