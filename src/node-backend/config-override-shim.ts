/**
 * `src/main/config/override` 的 shim（L1 配置层）。
 * `override.yaml` 的 item CRUD 已由 Rust 持有缓存并单写；createOverride 下载、
 * getOverride/setOverride 文件读写等仍走原实现。
 */

import * as original from '../main/config/override'
import { rustInvoke } from './rust-bridge'

export async function getOverrideConfig(force = false): Promise<IOverrideConfig> {
  return (await rustInvoke('get_override_config', [force])) as IOverrideConfig
}

export async function setOverrideConfig(config: IOverrideConfig): Promise<void> {
  await rustInvoke('set_override_config', [config])
}

export async function getOverrideItem(id: string | undefined): Promise<IOverrideItem | undefined> {
  return (await rustInvoke('get_override_item', [id])) as IOverrideItem | undefined
}

export async function updateOverrideItem(item: IOverrideItem): Promise<void> {
  await rustInvoke('update_override_item', [item])
}

export async function addOverrideItem(item: Partial<IOverrideItem>): Promise<void> {
  await rustInvoke('add_override_item', [item])
}

export async function removeOverrideItem(id: string): Promise<void> {
  await rustInvoke('remove_override_item', [id])
}

export async function createOverride(item: Partial<IOverrideItem>): Promise<IOverrideItem> {
  return (await rustInvoke('create_override', [item])) as IOverrideItem
}

// 仍由 Node 实现。
export const getOverride = original.getOverride
export const setOverride = original.setOverride
