/**
 * `src/main/config/controledMihomo` 的 shim（L1 配置层）。
 * `mihomo.yaml` 已由 Rust 持有缓存并单写。
 */

import { rustInvoke } from './rust-bridge'

export async function getControledMihomoConfig(force = false): Promise<Partial<IMihomoConfig>> {
  return (await rustInvoke('get_controled_mihomo_config', [force])) as Partial<IMihomoConfig>
}

export async function patchControledMihomoConfig(patch: Partial<IMihomoConfig>): Promise<void> {
  await rustInvoke('patch_controled_mihomo_config', [patch])
}

export async function setControledMihomoPorts(ports: Partial<IMihomoConfig>): Promise<void> {
  await rustInvoke('set_controled_mihomo_ports', [ports])
}
