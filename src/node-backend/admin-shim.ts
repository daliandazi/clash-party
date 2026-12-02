/**
 * `src/main/core/admin` 的 shim（L2 part B：管理员权限检测）。
 *
 * `checkAdminPrivileges` / `primeAdminPrivilegesCache` 已迁到 Rust
 * （`src-tauri/src/admin.rs`）。Node 内部对这些符号的调用经 rust-bridge 走 Rust。
 */

import { rustInvoke } from './rust-bridge'

export async function checkAdminPrivileges(): Promise<boolean> {
  return (await rustInvoke('check_admin_privileges', [])) as boolean
}

// 同步检测结果直接填入 Rust 侧缓存，避免重复跑 fltmc。
export function primeAdminPrivilegesCache(value: boolean): void {
  void rustInvoke('prime_admin_privileges_cache', [value])
}
