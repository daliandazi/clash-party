/**
 * `src/main/config/smartOverride` 的 shim（L1 part C）。
 *
 * Smart 内核覆写配置已迁到 Rust（`src-tauri/src/config/smart_override.rs`）。
 * 签名与 `src/main/config/smartOverride.ts` 导出的符号一致。
 */

import { rustInvoke } from './rust-bridge'

export async function createSmartOverride(): Promise<void> {
  await rustInvoke('create_smart_override', [])
}

export async function removeSmartOverride(): Promise<void> {
  await rustInvoke('remove_smart_override', [])
}

export async function manageSmartOverride(): Promise<void> {
  await rustInvoke('manage_smart_override', [])
}

export async function isSmartOverrideExists(): Promise<boolean> {
  return (await rustInvoke('is_smart_override_exists', [])) as boolean
}
