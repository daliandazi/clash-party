/* eslint-disable @typescript-eslint/no-explicit-any */
import path from 'path'
import v8 from 'v8'
import {
  getAutoProxySwitchState,
  restartAutoProxySwitch,
  runAutoProxySwitchCheck
} from '../main/core/autoProxySwitch'
import {
  mihomoChangeProxy,
  mihomoCloseAllConnections,
  mihomoCloseConnection,
  mihomoGroupDelay,
  mihomoGroups,
  mihomoProxies,
  mihomoProxyDelay,
  mihomoProxyProviders,
  mihomoRuleProviders,
  mihomoRules,
  mihomoUnfixedProxy,
  mihomoUpdateProxyProviders,
  mihomoUpdateRuleProviders,
  mihomoUpgrade,
  mihomoUpgradeGeo,
  mihomoUpgradeUI,
  mihomoHotReloadConfig,
  mihomoVersion,
  patchMihomoConfig,
  mihomoSmartGroupWeights,
  mihomoSmartFlushCache,
  mihomoRulesDisable,
  getMihomoRuntimeConfig
} from '../main/core/mihomoApi'
import { checkAutoRun, disableAutoRun, enableAutoRun } from '../main/sys/autoRun'
import {
  getAppConfig,
  patchAppConfig,
  getControledMihomoConfig,
  patchControledMihomoConfig,
  getProfileConfig,
  getCurrentProfileItem,
  getProfileItem,
  addProfileItem,
  removeProfileItem,
  changeCurrentProfile,
  setProfileStr,
  updateProfileItem,
  setProfileConfig,
  getOverrideConfig,
  setOverrideConfig,
  getOverrideItem,
  addOverrideItem,
  removeOverrideItem,
  updateOverrideItem,
  convertMrsRuleset
} from '../main/config'
import {
  quitWithoutCore,
  restartCore,
  checkTunPermissions,
  grantTunPermissions,
  manualGrantCorePermition,
  checkAdminPrivileges,
  restartAsAdmin,
  checkMihomoCorePermissions,
  requestTunPermissions,
  checkHighPrivilegeCore,
  showTunPermissionDialog,
  showErrorDialog
} from '../main/core/manager'
import { checkUpdate, downloadAndInstallUpdate } from '../main/resolve/autoUpdater'
import { openUWPTool, resetAppConfig, setNativeTheme, setupFirewall } from '../main/sys/misc'
import { getRuntimeConfig, getRuntimeConfigStr } from '../main/core/factory'
import {
  listWebdavBackups,
  webdavBackup,
  webdavDelete,
  webdavRestore,
  exportLocalBackup,
  importLocalBackup,
  reinitScheduler
} from '../main/resolve/backup'
import { applyTheme, fetchThemes, importThemes, resolveThemes } from '../main/resolve/theme'
import { exportGistAgeSecretKey, generateGistAgeKeyPair, getGistUrl } from '../main/resolve/gistApi'
import { startMonitor } from '../main/resolve/trafficMonitor'
import { addProfileUpdater, removeProfileUpdater } from '../main/core/profileUpdater'
import {
  previewPlugin,
  installPlugin,
  loginPlugin,
  removePlugin,
  updatePluginProfile,
  patchPluginItem
} from '../main/resolve/plugin'
import { getPluginConfig } from '../main/config/plugin'
import { getImageDataURL } from '../main/utils/image'
import { get as httpGet } from '../main/utils/chromeRequest'
import { getIconDataURL } from '../main/utils/icon'
import { getAppName } from '../main/utils/appName'
import { logDir } from '../main/utils/dirs'
import { installMihomoCore, getGitHubTags, clearVersionCache } from '../main/utils/github'
import i18next from '../shared/i18n'

type AsyncFn = (...args: any[]) => Promise<any>
type SyncFn = (...args: any[]) => any

async function getSmartOverrideContent(): Promise<string | null> {
  try {
    const override = await getOverrideItem('smart-core-override')
    return override?.file || null
  } catch {
    return null
  }
}

async function fetchIPInfo(url: string): Promise<unknown> {
  const res = await httpGet<unknown>(url, { timeout: 10000, responseType: 'json' })
  return res.data
}

async function measureLatency(url: string): Promise<number | null> {
  try {
    const t0 = Date.now()
    await httpGet<unknown>(url, { timeout: 5000, responseType: 'text' })
    return Date.now() - t0
  } catch {
    return null
  }
}

async function changeLanguage(lng: string): Promise<void> {
  await i18next.changeLanguage(lng)
}

async function setTitleBarOverlay(): Promise<void> {
  // Tauri 中由前端直接调用 Tauri command
}

async function fetchMihomoTags(
  forceRefresh = false
): Promise<{ name: string; zipball_url: string; tarball_url: string }[]> {
  return await getGitHubTags('MetaCubeX', 'mihomo', forceRefresh)
}

async function installSpecificMihomoCore(version: string): Promise<void> {
  clearVersionCache('MetaCubeX', 'mihomo')
  return await installMihomoCore(version)
}

async function clearMihomoVersionCache(): Promise<void> {
  clearVersionCache('MetaCubeX', 'mihomo')
}

// 返回内核运行时 `/configs`（含 mixed-port 等实际绑定状态）。供 Rust `trigger_sys_proxy_checked`
// 开启系统代理前确认内核确实在 mixed-port 监听（对应 manager.ts 的 getMihomoRuntimeConfig）。
async function mihomoRuntimeConfig(): Promise<unknown> {
  return await getMihomoRuntimeConfig()
}

export const asyncHandlers: Record<string, AsyncFn> = {
  mihomoVersion,
  mihomoCloseConnection,
  mihomoCloseAllConnections,
  mihomoRules,
  mihomoRulesDisable,
  mihomoProxies,
  mihomoGroups,
  mihomoProxyProviders,
  mihomoUpdateProxyProviders,
  mihomoRuleProviders,
  mihomoUpdateRuleProviders,
  mihomoChangeProxy,
  mihomoUnfixedProxy,
  mihomoUpgradeGeo,
  mihomoUpgrade,
  mihomoUpgradeUI,
  mihomoProxyDelay,
  mihomoGroupDelay,
  patchMihomoConfig,
  mihomoSmartGroupWeights,
  mihomoSmartFlushCache,
  getAutoProxySwitchState: async () => getAutoProxySwitchState(),
  restartAutoProxySwitch,
  runAutoProxySwitchCheck,
  checkAutoRun,
  enableAutoRun,
  disableAutoRun,
  getAppConfig,
  patchAppConfig,
  getControledMihomoConfig,
  patchControledMihomoConfig,
  getProfileConfig,
  setProfileConfig,
  getCurrentProfileItem,
  getProfileItem,
  setProfileStr,
  addProfileItem,
  removeProfileItem,
  updateProfileItem,
  changeCurrentProfile,
  addProfileUpdater,
  removeProfileUpdater,
  getOverrideConfig,
  setOverrideConfig,
  getOverrideItem,
  addOverrideItem,
  removeOverrideItem,
  updateOverrideItem,
  convertMrsRuleset,
  getRuntimeConfig,
  getRuntimeConfigStr,
  getSmartOverrideContent,
  mihomoRuntimeConfig,
  restartCore,
  mihomoHotReloadConfig,
  startMonitor,
  quitWithoutCore,
  checkTunPermissions,
  grantTunPermissions,
  manualGrantCorePermition,
  checkAdminPrivileges,
  restartAsAdmin,
  checkMihomoCorePermissions,
  requestTunPermissions,
  checkHighPrivilegeCore,
  showTunPermissionDialog,
  showErrorDialog,
  openUWPTool,
  setupFirewall,
  checkUpdate,
  downloadAndInstallUpdate,
  fetchMihomoTags,
  installSpecificMihomoCore,
  clearMihomoVersionCache,
  webdavBackup,
  webdavRestore,
  listWebdavBackups,
  webdavDelete,
  reinitWebdavBackupScheduler: reinitScheduler,
  exportLocalBackup,
  importLocalBackup,
  resolveThemes,
  fetchThemes,
  importThemes,
  applyTheme,
  getPluginConfig,
  previewPlugin,
  installPlugin,
  loginPlugin,
  removePlugin,
  updatePluginProfile,
  patchPluginItem,
  getGistUrl,
  generateGistAgeKeyPair,
  exportGistAgeSecretKey,
  fetchIPInfo,
  measureLatency,
  getImageDataURL,
  getIconDataURL,
  getAppName,
  changeLanguage,
  setTitleBarOverlay
}

export const syncHandlers: Record<string, SyncFn> = {
  resetAppConfig,
  setNativeTheme,
  createHeapSnapshot: () => v8.writeHeapSnapshot(path.join(logDir(), `${Date.now()}.heapsnapshot`))
}
