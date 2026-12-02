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
  mihomoRulesDisable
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
  showErrorDialog,
  triggerSysProxyChecked
} from '../main/core/manager'
import { triggerSysProxy } from '../main/sys/sysproxy'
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
import { registerShortcut } from '../main/resolve/shortcut'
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
import { closeFloatingWindow, showContextMenu, showFloatingWindow } from './floating-window-shim'
import {
  closeTrayIcon,
  copyEnv,
  showTrayIcon,
  updateTrayIcon,
  updateTrayIconImmediate
} from './tray-shim'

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
  restartCore,
  mihomoHotReloadConfig,
  startMonitor,
  quitWithoutCore,
  triggerSysProxy: triggerSysProxyChecked,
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
  copyEnv,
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
  showTrayIcon,
  closeTrayIcon,
  updateTrayIcon,
  showFloatingWindow,
  closeFloatingWindow,
  showContextMenu,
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
  setTitleBarOverlay,
  registerShortcut
}

export const syncHandlers: Record<string, SyncFn> = {
  resetAppConfig,
  setNativeTheme,
  updateTrayIconImmediate,
  createHeapSnapshot: () => v8.writeHeapSnapshot(path.join(logDir(), `${Date.now()}.heapsnapshot`))
}
