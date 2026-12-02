/**
 * `src/main/config/app` 的 shim（L1 配置层）。
 * `config.yaml` 已由 Rust 持有缓存并单写，这里把 getAppConfig / patchAppConfig
 * 重定向到 rust-bridge，签名与 `src/main/config/app.ts` 一致。
 */

import { rustInvoke } from './rust-bridge'

export async function getAppConfig(force = false): Promise<IAppConfig> {
  return (await rustInvoke('get_app_config', [force])) as IAppConfig
}

export async function patchAppConfig(patch: Partial<IAppConfig>): Promise<void> {
  await rustInvoke('patch_app_config', [patch])
}
