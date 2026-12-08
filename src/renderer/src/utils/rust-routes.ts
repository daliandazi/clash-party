/**
 * 已迁移到 Rust（Tauri command）的 IPC channel。
 *
 * 前端仍按 Electron 风格调用 `invoke(channel, ...args)`；这里把位置参数映射成
 * Tauri command 的具名参数（Tauri 会把 camelCase 键转换为 Rust 的 snake_case 参数）。
 * 迁移计划见 docs/plans/2026-12-02-rust-backend-migration.md
 */

export interface RustRoute {
  command: string
  args: Record<string, unknown>
}

type ArgMapper = (args: unknown[]) => Record<string, unknown>

const noArgs: ArgMapper = () => ({})

/** Rust 侧是 `Option<bool>`：非布尔值（如 SWR 传进来的 key 字符串）一律当作未传，避免反序列化失败。 */
const forceArg: ArgMapper = ([force]) => ({
  force: typeof force === 'boolean' ? force : undefined
})

const routes: Record<string, { command: string; args: ArgMapper }> = {
  getVersion: { command: 'get_version', args: noArgs },
  platform: { command: 'get_platform', args: noArgs },
  readTextFile: { command: 'read_text_file', args: ([filePath]) => ({ filePath }) },
  getFilePath: {
    command: 'pick_files',
    args: ([ext, title, filterName]) => ({ ext, title, filterName })
  },
  openFile: { command: 'open_data_file', args: ([kind, id, ext]) => ({ kind, id, ext }) },
  showMainWindow: { command: 'show_main_window', args: noArgs },
  closeMainWindow: { command: 'hide_main_window', args: noArgs },
  triggerMainWindow: { command: 'trigger_main_window', args: forceArg },
  setAlwaysOnTop: { command: 'set_always_on_top', args: ([onTop]) => ({ onTop }) },
  isAlwaysOnTop: { command: 'is_always_on_top', args: noArgs },
  openDevTools: { command: 'open_devtools', args: noArgs },
  relaunchApp: { command: 'relaunch_app', args: noArgs },
  quitApp: { command: 'quit_app', args: noArgs },
  navigateMainWindow: { command: 'navigate_main_window', args: ([route]) => ({ route }) },
  openEditor: {
    command: 'open_editor',
    args: ([kind, id, title, extra]) => ({ kind, id, title, extra })
  },
  closeEditor: { command: 'close_editor', args: noArgs },
  queryTraffic: { command: 'query_traffic', args: ([start, end]) => ({ start, end }) },
  clearTraffic: { command: 'clear_traffic', args: noArgs },
  getRuleStr: { command: 'get_rule_str', args: ([id]) => ({ id }) },
  setRuleStr: { command: 'set_rule_str', args: ([id, str]) => ({ id, str }) },
  getOverride: { command: 'get_override', args: ([id, ext]) => ({ id, ext }) },
  setOverride: { command: 'set_override', args: ([id, ext, str]) => ({ id, ext, str }) },
  getProfileStr: { command: 'get_profile_str', args: ([id]) => ({ id }) },
  readTheme: { command: 'read_theme', args: ([theme]) => ({ theme }) },
  writeTheme: { command: 'write_theme', args: ([theme, css]) => ({ theme, css }) },
  readImageFileDataURL: { command: 'read_image_data_url', args: ([filePath]) => ({ filePath }) },
  getInterfaces: { command: 'get_interfaces', args: noArgs },
  getFileStr: { command: 'get_work_file_str', args: ([path]) => ({ path }) },
  setFileStr: { command: 'set_work_file_str', args: ([path, content]) => ({ path, content }) },
  showTrayIcon: { command: 'show_tray_icon', args: noArgs },
  closeTrayIcon: { command: 'close_tray_icon', args: noArgs },
  updateTrayIcon: { command: 'update_tray_icon', args: noArgs },
  updateTrayIconImmediate: {
    command: 'update_tray_icon_immediate',
    args: ([sysProxyEnabled, tunEnabled]) => ({ sysProxyEnabled, tunEnabled })
  },
  copyEnv: { command: 'copy_env', args: ([type]) => ({ envType: type }) },
  registerShortcut: {
    command: 'register_shortcut',
    args: ([oldShortcut, newShortcut, action]) => ({ oldShortcut, newShortcut, action })
  },
  showFloatingWindow: { command: 'show_floating_window', args: noArgs },
  closeFloatingWindow: { command: 'close_floating_window', args: noArgs },
  showContextMenu: { command: 'show_context_menu', args: noArgs },
  triggerSysProxy: { command: 'trigger_sys_proxy_checked', args: ([enable]) => ({ enable }) },
  getAppConfig: { command: 'get_app_config', args: forceArg },
  patchAppConfig: { command: 'patch_app_config', args: ([patch]) => ({ patch }) },
  getControledMihomoConfig: {
    command: 'get_controled_mihomo_config',
    args: forceArg
  },
  patchControledMihomoConfig: {
    command: 'patch_controled_mihomo_config',
    args: ([patch]) => ({ patch })
  },
  getProfileConfig: { command: 'get_profile_config', args: forceArg },
  setProfileConfig: { command: 'set_profile_config', args: ([config]) => ({ config }) },
  getProfileItem: { command: 'get_profile_item', args: ([id]) => ({ id }) },
  getCurrentProfileItem: { command: 'get_current_profile_item', args: noArgs },
  updateProfileItem: { command: 'update_profile_item', args: ([item]) => ({ item }) },
  removeProfileItem: { command: 'remove_profile_item', args: ([id]) => ({ id }) },
  // Rust 侧参数名是 content（见 config/profile.rs set_profile_str），不是 str
  setProfileStr: { command: 'set_profile_str', args: ([id, content]) => ({ id, content }) },
  addProfileItem: { command: 'add_profile_item', args: ([item]) => ({ item }) },
  changeCurrentProfile: { command: 'change_current_profile', args: ([id]) => ({ id }) },
  convertMrsRuleset: {
    command: 'convert_mrs_ruleset',
    args: ([filePath, behavior]) => ({ filePath, behavior })
  },
  getOverrideConfig: { command: 'get_override_config', args: forceArg },
  setOverrideConfig: { command: 'set_override_config', args: ([config]) => ({ config }) },
  getOverrideItem: { command: 'get_override_item', args: ([id]) => ({ id }) },
  addOverrideItem: { command: 'add_override_item', args: ([item]) => ({ item }) },
  removeOverrideItem: { command: 'remove_override_item', args: ([id]) => ({ id }) },
  updateOverrideItem: { command: 'update_override_item', args: ([item]) => ({ item }) },
  getPluginConfig: { command: 'get_plugin_config', args: forceArg },
  mihomoVersion: { command: 'mihomo_version_cmd', args: noArgs },
  mihomoCloseConnection: { command: 'mihomo_close_connection_cmd', args: ([id]) => ({ id }) },
  mihomoCloseAllConnections: { command: 'mihomo_close_all_connections_cmd', args: noArgs },
  mihomoRules: { command: 'mihomo_rules_cmd', args: noArgs },
  mihomoRulesDisable: { command: 'mihomo_rules_disable_cmd', args: ([rules]) => ({ rules }) },
  mihomoProxies: { command: 'mihomo_proxies_cmd', args: noArgs },
  mihomoGroups: {
    command: 'mihomo_groups_cmd',
    args: ([includeHidden]) => ({ includeHidden })
  },
  mihomoGroupsCompact: {
    command: 'mihomo_groups_compact_cmd',
    args: ([includeHidden]) => ({ includeHidden })
  },
  mihomoProxyProviders: { command: 'mihomo_proxy_providers_cmd', args: noArgs },
  mihomoUpdateProxyProviders: {
    command: 'mihomo_update_proxy_providers_cmd',
    args: ([name]) => ({ name })
  },
  mihomoRuleProviders: { command: 'mihomo_rule_providers_cmd', args: noArgs },
  mihomoUpdateRuleProviders: {
    command: 'mihomo_update_rule_providers_cmd',
    args: ([name]) => ({ name })
  },
  mihomoChangeProxy: {
    command: 'mihomo_change_proxy_cmd',
    args: ([group, proxy]) => ({ group, proxy })
  },
  mihomoUnfixedProxy: { command: 'mihomo_unfixed_proxy_cmd', args: ([group]) => ({ group }) },
  mihomoUpgradeGeo: { command: 'mihomo_upgrade_geo_cmd', args: noArgs },
  mihomoUpgrade: { command: 'mihomo_upgrade_cmd', args: noArgs },
  mihomoUpgradeUI: { command: 'mihomo_upgrade_ui_cmd', args: noArgs },
  mihomoProxyDelay: {
    command: 'mihomo_proxy_delay_cmd',
    args: ([proxy, url, provider]) => ({ proxy, url, provider })
  },
  mihomoGroupDelay: {
    command: 'mihomo_group_delay_cmd',
    args: ([group, url]) => ({ group, url })
  },
  mihomoGroupDelayBatch: {
    command: 'mihomo_group_delay_batch_cmd',
    args: ([group, names, url]) => ({ group, names, url })
  },
  getDelayHistory: {
    command: 'get_delay_history',
    args: ([names]) => ({ names })
  },
  coreUptimeSecs: { command: 'core_uptime_secs_cmd', args: noArgs },
  setStreamSubscription: {
    command: 'set_stream_subscription',
    args: ([kind, active]) => ({ kind, active })
  },
  patchMihomoConfig: { command: 'patch_mihomo_config_cmd', args: ([patch]) => ({ patch }) },
  mihomoSmartGroupWeights: {
    command: 'mihomo_smart_group_weights_cmd',
    args: ([groupName]) => ({ groupName })
  },
  mihomoSmartFlushCache: {
    command: 'mihomo_smart_flush_cache_cmd',
    args: ([configName]) => ({ configName })
  },
  mihomoHotReloadConfig: { command: 'mihomo_hot_reload_config_cmd', args: noArgs },
  getRuntimeConfig: { command: 'get_runtime_config_cmd', args: noArgs },
  getRuntimeConfigStr: { command: 'get_runtime_config_str_cmd', args: noArgs },
  restartCore: { command: 'restart_core_cmd', args: noArgs },
  hasCoreProcess: { command: 'has_core_process_cmd', args: noArgs },
  quitWithoutCore: { command: 'quit_without_core_cmd', args: noArgs },
  getAutoProxySwitchState: { command: 'get_auto_proxy_switch_state_cmd', args: noArgs },
  restartAutoProxySwitch: { command: 'restart_auto_proxy_switch_cmd', args: noArgs },
  runAutoProxySwitchCheck: {
    command: 'run_auto_proxy_switch_check_cmd',
    args: ([reason]) => ({ reason })
  },
  addProfileUpdater: { command: 'add_profile_updater_cmd', args: ([item]) => ({ item }) },
  removeProfileUpdater: { command: 'remove_profile_updater_cmd', args: ([id]) => ({ id }) },
  getSmartOverrideContent: { command: 'get_smart_override_content', args: noArgs },
  checkAutoRun: { command: 'check_auto_run_cmd', args: noArgs },
  enableAutoRun: { command: 'enable_auto_run_cmd', args: noArgs },
  disableAutoRun: { command: 'disable_auto_run_cmd', args: noArgs },
  checkTunPermissions: { command: 'check_tun_permissions_cmd', args: noArgs },
  grantTunPermissions: { command: 'grant_tun_permissions_cmd', args: noArgs },
  manualGrantCorePermition: { command: 'manual_grant_core_permition_cmd', args: noArgs },
  checkAdminPrivileges: { command: 'check_admin_privileges_cmd', args: noArgs },
  restartAsAdmin: { command: 'restart_as_admin_cmd', args: noArgs },
  checkMihomoCorePermissions: { command: 'check_mihomo_core_permissions_cmd', args: noArgs },
  requestTunPermissions: { command: 'request_tun_permissions_cmd', args: noArgs },
  checkHighPrivilegeCore: { command: 'check_high_privilege_core_cmd', args: noArgs },
  showTunPermissionDialog: { command: 'show_tun_permission_dialog_cmd', args: noArgs },
  showErrorDialog: {
    command: 'show_error_dialog_cmd',
    args: ([title, message]) => ({ title, message })
  },
  openUWPTool: { command: 'open_uwp_tool_cmd', args: noArgs },
  setupFirewall: { command: 'setup_firewall_cmd', args: noArgs },
  webdavBackup: { command: 'webdav_backup_cmd', args: noArgs },
  webdavRestore: { command: 'webdav_restore_cmd', args: ([filename]) => ({ filename }) },
  listWebdavBackups: { command: 'list_webdav_backups_cmd', args: noArgs },
  webdavDelete: { command: 'webdav_delete_cmd', args: ([filename]) => ({ filename }) },
  reinitWebdavBackupScheduler: { command: 'reinit_webdav_backup_scheduler_cmd', args: noArgs },
  exportLocalBackup: { command: 'export_local_backup_cmd', args: noArgs },
  importLocalBackup: { command: 'import_local_backup_cmd', args: noArgs },
  getGistUrl: { command: 'get_gist_url_cmd', args: noArgs },
  generateGistAgeKeyPair: { command: 'generate_gist_age_key_pair_cmd', args: noArgs },
  exportGistAgeSecretKey: { command: 'export_gist_age_secret_key_cmd', args: noArgs },
  previewPlugin: { command: 'preview_plugin', args: ([fileBytesB64]) => ({ fileBytesB64 }) },
  installPlugin: { command: 'install_plugin', args: ([fileBytesB64]) => ({ fileBytesB64 }) },
  loginPlugin: { command: 'login_plugin', args: ([id]) => ({ id }) },
  removePlugin: { command: 'remove_plugin', args: ([id]) => ({ id }) },
  updatePluginProfile: {
    command: 'update_plugin_profile',
    args: ([id, force]) => ({ id, force })
  },
  patchPluginItem: { command: 'resolve_patch_plugin_item', args: ([id, patch]) => ({ id, patch }) },
  startMonitor: { command: 'start_monitor_cmd', args: noArgs },
  checkUpdate: { command: 'check_update_cmd', args: noArgs },
  downloadAndInstallUpdate: {
    command: 'download_and_install_update_cmd',
    args: ([version]) => ({ version })
  },
  fetchMihomoTags: {
    command: 'fetch_mihomo_tags_cmd',
    args: ([forceRefresh]) => ({ forceRefresh })
  },
  installSpecificMihomoCore: {
    command: 'install_specific_mihomo_core_cmd',
    args: ([version]) => ({ version })
  },
  clearMihomoVersionCache: { command: 'clear_mihomo_version_cache_cmd', args: noArgs },
  resolveThemes: { command: 'resolve_themes_cmd', args: noArgs },
  fetchThemes: { command: 'fetch_themes_cmd', args: noArgs },
  importThemes: { command: 'import_themes_cmd', args: ([files]) => ({ files }) },
  applyTheme: { command: 'apply_theme_cmd', args: ([theme]) => ({ theme }) },
  fetchIPInfo: { command: 'fetch_ip_info_cmd', args: ([url]) => ({ url }) },
  measureLatency: { command: 'measure_latency_cmd', args: ([url]) => ({ url }) },
  getImageDataURL: { command: 'get_image_data_url_cmd', args: ([url]) => ({ url }) },
  getIconDataURL: { command: 'get_icon_data_url_cmd', args: ([appPath]) => ({ appPath }) },
  getAppName: { command: 'get_app_name_cmd', args: ([appPath]) => ({ appPath }) },
  changeLanguage: { command: 'change_language_cmd', args: ([lng]) => ({ lng }) },
  setTitleBarOverlay: { command: 'set_title_bar_overlay_cmd', args: ([overlay]) => ({ overlay }) },
  resetAppConfig: { command: 'reset_app_config_cmd', args: noArgs },
  setNativeTheme: { command: 'set_native_theme_cmd', args: ([theme]) => ({ theme }) },
  createHeapSnapshot: { command: 'create_heap_snapshot_cmd', args: noArgs }
}

export function resolveRustRoute(channel: string, args: unknown[]): RustRoute | null {
  if (!Object.prototype.hasOwnProperty.call(routes, channel)) return null
  const route = routes[channel]
  return { command: route.command, args: route.args(args) }
}

/** 已迁到 Rust 的 IPC channel 集合（供 vitest 校验 IpcApi 覆盖）。 */
export const ROUTED_CHANNELS: ReadonlySet<string> = new Set(Object.keys(routes))
