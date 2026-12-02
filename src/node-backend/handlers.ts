/* eslint-disable @typescript-eslint/no-explicit-any */
import path from 'path'
import v8 from 'v8'
import { checkUpdate, downloadAndInstallUpdate } from '../main/resolve/autoUpdater'
import { resetAppConfig, setNativeTheme } from '../main/sys/misc'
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
import {
  exportGistAgeSecretKey,
  generateGistAgeKeyPair,
  getGistUrl,
  scheduleRuntimeConfigUpload
} from '../main/resolve/gistApi'
import { startMonitor } from '../main/resolve/trafficMonitor'
import {
  previewPlugin,
  installPlugin,
  loginPlugin,
  removePlugin,
  updatePluginProfile,
  patchPluginItem
} from '../main/resolve/plugin'
import { getImageDataURL } from '../main/utils/image'
import { get as httpGet } from '../main/utils/chromeRequest'
import { getIconDataURL } from '../main/utils/icon'
import { getAppName } from '../main/utils/appName'
import { logDir } from '../main/utils/dirs'
import { installMihomoCore, getGitHubTags, clearVersionCache } from '../main/utils/github'
import i18next from '../shared/i18n'

type AsyncFn = (...args: any[]) => Promise<any>
type SyncFn = (...args: any[]) => any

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
  scheduleRuntimeConfigUpload,
  startMonitor,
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
