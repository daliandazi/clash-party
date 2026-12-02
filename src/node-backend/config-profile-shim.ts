/**
 * `src/main/config/profile` 的 shim（L1 配置层）。
 *
 * `profile.yaml` 的 item CRUD、远程订阅下载（createProfile / addProfileItem /
 * setProfileStr / changeCurrentProfile / convertMrsRuleset）、插件 profile
 * 的 upsert/remove 均已迁到 Rust。getProfile（解析）与 getProfileStr / getFileStr /
 * setFileStr 仍走原 `src/main/config/profile.ts`。
 */

import * as original from '../main/config/profile'
import { rustInvoke } from './rust-bridge'

export async function getProfileConfig(force = false): Promise<IProfileConfig> {
  return (await rustInvoke('get_profile_config', [force])) as IProfileConfig
}

export async function setProfileConfig(config: IProfileConfig): Promise<void> {
  await rustInvoke('set_profile_config', [config])
}

export async function getProfileItem(id: string | undefined): Promise<IProfileItem | undefined> {
  return (await rustInvoke('get_profile_item', [id])) as IProfileItem | undefined
}

export async function getCurrentProfileItem(): Promise<IProfileItem> {
  return (await rustInvoke('get_current_profile_item', [])) as IProfileItem
}

export async function updateProfileItem(item: IProfileItem): Promise<void> {
  await rustInvoke('update_profile_item', [item])
}

export async function removeProfileItem(id: string): Promise<void> {
  await rustInvoke('remove_profile_item', [id])
}

export async function createProfile(item: Partial<IProfileItem>): Promise<IProfileItem> {
  return (await rustInvoke('create_profile', [item])) as IProfileItem
}

export async function addProfileItem(item: Partial<IProfileItem>): Promise<void> {
  await rustInvoke('add_profile_item', [item])
}

export async function setProfileStr(id: string, content: string): Promise<void> {
  await rustInvoke('set_profile_str', [id, content])
}

export async function changeCurrentProfile(id: string): Promise<void> {
  await rustInvoke('change_current_profile', [id])
}

export async function convertMrsRuleset(filePath: string, behavior: string): Promise<string> {
  return (await rustInvoke('convert_mrs_ruleset', [filePath, behavior])) as string
}

export async function upsertPluginProfile(
  meta: {
    profileId: string
    pluginId: string
    name: string
    interval?: number
    autoUpdate?: boolean
  },
  content: string
): Promise<void> {
  await rustInvoke('upsert_plugin_profile', [meta, content])
}

export async function removePluginProfileContent(profileId: string): Promise<void> {
  await rustInvoke('remove_plugin_profile_content', [profileId])
}

// 以下符号仍由 Node 实现（解析 / 文件读写）。
export const getProfile = original.getProfile
export const getFileStr = original.getFileStr
export const setFileStr = original.setFileStr
export const getProfileStr = original.getProfileStr
