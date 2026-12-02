/**
 * `src/main/core/profileUpdater` 的 shim（L3 part A）。
 *
 * 订阅定时更新的定时器已迁到 Rust（`src-tauri/src/profile_updater.rs`）。Node 内部
 * 对 `addProfileUpdater` / `removeProfileUpdater` 的调用（来自 config/profile.ts 等）
 * 经 rust-bridge 走 Rust。签名与 `src/main/core/profileUpdater.ts` 导出的符号一致。
 */

import { rustInvoke } from './rust-bridge'

export async function addProfileUpdater(item: IProfileItem): Promise<void> {
  await rustInvoke('add_profile_updater', [item])
}

export async function removeProfileUpdater(id: string): Promise<void> {
  await rustInvoke('remove_profile_updater', [id])
}

// initProfileUpdater 由 Rust 在核心就绪后自行启动，无需经 node 调用。
export async function initProfileUpdater(): Promise<void> {
  // no-op：由 Rust lib.rs 负责
}
