/**
 * `src/main/config/plugin` 的 shim（L1 配置层）。
 * `plugin.yaml` 的 CRUD 已由 Rust 持有缓存并单写。
 */

import { rustInvoke } from './rust-bridge'

export async function getPluginConfig(force = false): Promise<IPluginConfig> {
  return (await rustInvoke('get_plugin_config', [force])) as IPluginConfig
}

export async function getPluginItem(id: string): Promise<IPluginItem | undefined> {
  return (await rustInvoke('get_plugin_item', [id])) as IPluginItem | undefined
}

export async function addPluginItem(newItem: IPluginItem): Promise<void> {
  await rustInvoke('add_plugin_item', [newItem])
}

export async function updatePluginItem(newItem: IPluginItem): Promise<void> {
  await rustInvoke('update_plugin_item', [newItem])
}

export async function patchPluginItem(id: string, patch: Partial<IPluginItem>): Promise<void> {
  await rustInvoke('patch_plugin_item', [id, patch])
}

export async function removePluginItem(id: string): Promise<void> {
  await rustInvoke('remove_plugin_item', [id])
}
