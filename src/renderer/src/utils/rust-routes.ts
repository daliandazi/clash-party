/**
 * 已迁移到 Rust（Tauri command）的 IPC channel。
 *
 * 前端仍按 Electron 风格调用 `invoke(channel, ...args)`；这里把位置参数映射成
 * Tauri command 的具名参数（Tauri 会把 camelCase 键转换为 Rust 的 snake_case 参数）。
 * 不在表中的 channel 继续走 node-backend。迁移计划见 docs/plans/2026-12-02-rust-backend-migration.md
 */

export interface RustRoute {
  command: string
  args: Record<string, unknown>
}

type ArgMapper = (args: unknown[]) => Record<string, unknown>

const noArgs: ArgMapper = () => ({})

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
  triggerMainWindow: { command: 'trigger_main_window', args: ([force]) => ({ force }) },
  setAlwaysOnTop: { command: 'set_always_on_top', args: ([onTop]) => ({ onTop }) },
  isAlwaysOnTop: { command: 'is_always_on_top', args: noArgs },
  openDevTools: { command: 'open_devtools', args: noArgs },
  relaunchApp: { command: 'relaunch_app', args: noArgs },
  quitApp: { command: 'quit_app', args: noArgs },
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
  getAppConfig: { command: 'get_app_config', args: ([force]) => ({ force }) },
  patchAppConfig: { command: 'patch_app_config', args: ([patch]) => ({ patch }) },
  getControledMihomoConfig: {
    command: 'get_controled_mihomo_config',
    args: ([force]) => ({ force })
  },
  patchControledMihomoConfig: {
    command: 'patch_controled_mihomo_config',
    args: ([patch]) => ({ patch })
  },
  getProfileConfig: { command: 'get_profile_config', args: ([force]) => ({ force }) },
  setProfileConfig: { command: 'set_profile_config', args: ([config]) => ({ config }) },
  getProfileItem: { command: 'get_profile_item', args: ([id]) => ({ id }) },
  getCurrentProfileItem: { command: 'get_current_profile_item', args: noArgs },
  updateProfileItem: { command: 'update_profile_item', args: ([item]) => ({ item }) },
  removeProfileItem: { command: 'remove_profile_item', args: ([id]) => ({ id }) },
  setProfileStr: { command: 'set_profile_str', args: ([id, str]) => ({ id, str }) },
  addProfileItem: { command: 'add_profile_item', args: ([item]) => ({ item }) },
  changeCurrentProfile: { command: 'change_current_profile', args: ([id]) => ({ id }) },
  convertMrsRuleset: {
    command: 'convert_mrs_ruleset',
    args: ([filePath, behavior]) => ({ filePath, behavior })
  },
  getOverrideConfig: { command: 'get_override_config', args: ([force]) => ({ force }) },
  setOverrideConfig: { command: 'set_override_config', args: ([config]) => ({ config }) },
  getOverrideItem: { command: 'get_override_item', args: ([id]) => ({ id }) },
  addOverrideItem: { command: 'add_override_item', args: ([item]) => ({ item }) },
  removeOverrideItem: { command: 'remove_override_item', args: ([id]) => ({ id }) },
  updateOverrideItem: { command: 'update_override_item', args: ([item]) => ({ item }) },
  getPluginConfig: { command: 'get_plugin_config', args: ([force]) => ({ force }) },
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
  setupFirewall: { command: 'setup_firewall_cmd', args: noArgs }
}

export function resolveRustRoute(channel: string, args: unknown[]): RustRoute | null {
  if (!Object.prototype.hasOwnProperty.call(routes, channel)) return null
  const route = routes[channel]
  return { command: route.command, args: route.args(args) }
}
