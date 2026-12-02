/**
 * `src/main/core/factory` 的 shim（L1 part C）。
 *
 * profile 生成与运行时配置缓存已迁到 Rust（`src-tauri/src/factory.rs`）。Node 内部的
 * 调用方（config/controledMihomo、config/profile、resolve/gistApi 等）通过 rust-bridge
 * 走 Rust。签名与 `src/main/core/factory.ts` 导出的符号一致。
 */

import { rustInvoke } from './rust-bridge'

interface GenerateProfileOptions {
  profileId?: string
  baseProfile?: IMihomoConfig
  ageSecretKey?: string
  profileOverrideIds?: string[]
  outputPath?: string
  updateRuntimeConfig?: boolean
}

export async function generateProfile(
  pendingControledMihomoConfig?: Partial<IMihomoConfig>,
  options: GenerateProfileOptions = {}
): Promise<string | undefined> {
  return (await rustInvoke('generate_profile', [pendingControledMihomoConfig ?? null, options])) as
    string | undefined
}

export async function getRuntimeConfig(): Promise<IMihomoConfig> {
  return (await rustInvoke('get_runtime_config', [])) as IMihomoConfig
}

export async function getRuntimeConfigStr(): Promise<string> {
  return (await rustInvoke('get_runtime_config_str', [])) as string
}
