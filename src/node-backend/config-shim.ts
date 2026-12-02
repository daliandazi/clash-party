/**
 * `src/main/config` (index) 的 shim（L1 配置层）。
 *
 * 逐一列出 `src/main/config/index.ts` 导出的所有符号，签名一致。已迁到 Rust 的
 * （config.yaml / mihomo.yaml / profile.yaml / override.yaml / plugin.yaml 的缓存与
 * 写入）通过 rust-bridge 走 Rust，保证单一写者；仍需下载 / 内核重启 / 侧效用的
 * 符号（createProfile、changeCurrentProfile 等）保持原 Node 实现，由 Rust 侧通过
 * node_client 反向调用（见 config-*-shim 内的逐文件说明）。
 */

export { getAppConfig, patchAppConfig } from './config-app-shim'
export {
  getControledMihomoConfig,
  patchControledMihomoConfig,
  setControledMihomoPorts
} from './config-controled-mihomo-shim'
export {
  getProfile,
  getCurrentProfileItem,
  getProfileItem,
  getProfileConfig,
  getFileStr,
  setFileStr,
  setProfileConfig,
  addProfileItem,
  removeProfileItem,
  createProfile,
  getProfileStr,
  setProfileStr,
  changeCurrentProfile,
  updateProfileItem,
  convertMrsRuleset
} from './config-profile-shim'
export {
  getOverrideConfig,
  setOverrideConfig,
  getOverrideItem,
  addOverrideItem,
  removeOverrideItem,
  createOverride,
  getOverride,
  setOverride,
  updateOverrideItem
} from './config-override-shim'
export {
  createSmartOverride,
  removeSmartOverride,
  manageSmartOverride,
  isSmartOverrideExists
} from './smart-override-shim'
