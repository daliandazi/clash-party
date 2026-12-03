import { describe, expect, it } from 'vitest'
import { resolveRustRoute } from './rust-routes'

describe('resolveRustRoute', () => {
  it('returns null for channels without a Rust route', () => {
    expect(resolveRustRoute('createProfile', [])).toBeNull()
  })

  it('maps positional IPC args to named Tauri command args', () => {
    expect(resolveRustRoute('readTextFile', ['/tmp/a.yaml'])).toEqual({
      command: 'read_text_file',
      args: { filePath: '/tmp/a.yaml' }
    })
    expect(resolveRustRoute('getFilePath', [['yml', 'yaml'], 'Title', 'YAML'])).toEqual({
      command: 'pick_files',
      args: { ext: ['yml', 'yaml'], title: 'Title', filterName: 'YAML' }
    })
    expect(resolveRustRoute('openFile', ['override', 'abc', 'js'])).toEqual({
      command: 'open_data_file',
      args: { kind: 'override', id: 'abc', ext: 'js' }
    })
    expect(resolveRustRoute('setAlwaysOnTop', [true])).toEqual({
      command: 'set_always_on_top',
      args: { onTop: true }
    })
  })

  it('omits optional args that the caller did not pass', () => {
    expect(resolveRustRoute('getFilePath', [['css']])).toEqual({
      command: 'pick_files',
      args: { ext: ['css'], title: undefined, filterName: undefined }
    })
    expect(resolveRustRoute('triggerMainWindow', [])).toEqual({
      command: 'trigger_main_window',
      args: { force: undefined }
    })
  })

  it('routes argument-less window and lifecycle channels', () => {
    for (const [channel, command] of [
      ['getVersion', 'get_version'],
      ['platform', 'get_platform'],
      ['showMainWindow', 'show_main_window'],
      ['closeMainWindow', 'hide_main_window'],
      ['isAlwaysOnTop', 'is_always_on_top'],
      ['openDevTools', 'open_devtools'],
      ['relaunchApp', 'relaunch_app'],
      ['quitApp', 'quit_app']
    ]) {
      expect(resolveRustRoute(channel, [])).toEqual({ command, args: {} })
    }
  })

  it('does not treat inherited object keys as channels', () => {
    expect(resolveRustRoute('toString', [])).toBeNull()
    expect(resolveRustRoute('__proto__', [])).toBeNull()
  })

  it('maps phase 2 file read/write channels', () => {
    expect(resolveRustRoute('getRuleStr', ['abc'])).toEqual({
      command: 'get_rule_str',
      args: { id: 'abc' }
    })
    expect(resolveRustRoute('setRuleStr', ['abc', 'rules: []'])).toEqual({
      command: 'set_rule_str',
      args: { id: 'abc', str: 'rules: []' }
    })
    expect(resolveRustRoute('getOverride', ['abc', 'js'])).toEqual({
      command: 'get_override',
      args: { id: 'abc', ext: 'js' }
    })
    expect(resolveRustRoute('setOverride', ['abc', 'yaml', 'a: 1'])).toEqual({
      command: 'set_override',
      args: { id: 'abc', ext: 'yaml', str: 'a: 1' }
    })
    expect(resolveRustRoute('getProfileStr', ['default'])).toEqual({
      command: 'get_profile_str',
      args: { id: 'default' }
    })
    expect(resolveRustRoute('readTheme', ['default.css'])).toEqual({
      command: 'read_theme',
      args: { theme: 'default.css' }
    })
    expect(resolveRustRoute('writeTheme', ['default.css', 'body{}'])).toEqual({
      command: 'write_theme',
      args: { theme: 'default.css', css: 'body{}' }
    })
    expect(resolveRustRoute('readImageFileDataURL', ['/tmp/a.png'])).toEqual({
      command: 'read_image_data_url',
      args: { filePath: '/tmp/a.png' }
    })
    expect(resolveRustRoute('getFileStr', ['config.yaml'])).toEqual({
      command: 'get_work_file_str',
      args: { path: 'config.yaml' }
    })
    expect(resolveRustRoute('setFileStr', ['config.yaml', 'x: 1'])).toEqual({
      command: 'set_work_file_str',
      args: { path: 'config.yaml', content: 'x: 1' }
    })
  })

  it('maps argument-less getInterfaces channel', () => {
    expect(resolveRustRoute('getInterfaces', [])).toEqual({
      command: 'get_interfaces',
      args: {}
    })
  })

  it('maps phase 3a tray and copyEnv channels', () => {
    expect(resolveRustRoute('showTrayIcon', [])).toEqual({
      command: 'show_tray_icon',
      args: {}
    })
    expect(resolveRustRoute('closeTrayIcon', [])).toEqual({
      command: 'close_tray_icon',
      args: {}
    })
    expect(resolveRustRoute('updateTrayIcon', [])).toEqual({
      command: 'update_tray_icon',
      args: {}
    })
    expect(resolveRustRoute('updateTrayIconImmediate', [true, false])).toEqual({
      command: 'update_tray_icon_immediate',
      args: { sysProxyEnabled: true, tunEnabled: false }
    })
    expect(resolveRustRoute('copyEnv', ['bash'])).toEqual({
      command: 'copy_env',
      args: { envType: 'bash' }
    })
  })

  it('maps phase 3b shortcut and floating window channels', () => {
    expect(resolveRustRoute('registerShortcut', ['old', 'new', 'showWindowShortcut'])).toEqual({
      command: 'register_shortcut',
      args: { oldShortcut: 'old', newShortcut: 'new', action: 'showWindowShortcut' }
    })
    expect(resolveRustRoute('showFloatingWindow', [])).toEqual({
      command: 'show_floating_window',
      args: {}
    })
    expect(resolveRustRoute('closeFloatingWindow', [])).toEqual({
      command: 'close_floating_window',
      args: {}
    })
    expect(resolveRustRoute('showContextMenu', [])).toEqual({
      command: 'show_context_menu',
      args: {}
    })
  })

  it('maps phase 4a triggerSysProxy channel', () => {
    expect(resolveRustRoute('triggerSysProxy', [true])).toEqual({
      command: 'trigger_sys_proxy_checked',
      args: { enable: true }
    })
    expect(resolveRustRoute('triggerSysProxy', [false])).toEqual({
      command: 'trigger_sys_proxy_checked',
      args: { enable: false }
    })
  })

  it('maps L1 config channels', () => {
    expect(resolveRustRoute('getAppConfig', [])).toEqual({
      command: 'get_app_config',
      args: { force: undefined }
    })
    expect(resolveRustRoute('patchAppConfig', [{ sysProxy: { enable: true } }])).toEqual({
      command: 'patch_app_config',
      args: { patch: { sysProxy: { enable: true } } }
    })
    expect(resolveRustRoute('getControledMihomoConfig', [])).toEqual({
      command: 'get_controled_mihomo_config',
      args: { force: undefined }
    })
    expect(resolveRustRoute('patchControledMihomoConfig', [{ mode: 'global' }])).toEqual({
      command: 'patch_controled_mihomo_config',
      args: { patch: { mode: 'global' } }
    })
    expect(resolveRustRoute('getProfileConfig', [])).toEqual({
      command: 'get_profile_config',
      args: { force: undefined }
    })
    // SWR 会把 key 字符串当第一个参数传给 fetcher，不能原样传给 Rust 的 Option<bool>
    expect(resolveRustRoute('getProfileConfig', ['getProfileConfig'])).toEqual({
      command: 'get_profile_config',
      args: { force: undefined }
    })
    expect(resolveRustRoute('getAppConfig', [true])).toEqual({
      command: 'get_app_config',
      args: { force: true }
    })
    expect(resolveRustRoute('setProfileConfig', [{ items: [] }])).toEqual({
      command: 'set_profile_config',
      args: { config: { items: [] } }
    })
    expect(resolveRustRoute('getProfileItem', ['abc'])).toEqual({
      command: 'get_profile_item',
      args: { id: 'abc' }
    })
    expect(resolveRustRoute('getCurrentProfileItem', [])).toEqual({
      command: 'get_current_profile_item',
      args: {}
    })
    expect(resolveRustRoute('updateProfileItem', [{ id: 'a' }])).toEqual({
      command: 'update_profile_item',
      args: { item: { id: 'a' } }
    })
    expect(resolveRustRoute('removeProfileItem', ['a'])).toEqual({
      command: 'remove_profile_item',
      args: { id: 'a' }
    })
    expect(resolveRustRoute('getOverrideConfig', [])).toEqual({
      command: 'get_override_config',
      args: { force: undefined }
    })
    expect(resolveRustRoute('setOverrideConfig', [{ items: [] }])).toEqual({
      command: 'set_override_config',
      args: { config: { items: [] } }
    })
    expect(resolveRustRoute('getOverrideItem', ['abc'])).toEqual({
      command: 'get_override_item',
      args: { id: 'abc' }
    })
    expect(resolveRustRoute('addOverrideItem', [{ id: 'a' }])).toEqual({
      command: 'add_override_item',
      args: { item: { id: 'a' } }
    })
    expect(resolveRustRoute('removeOverrideItem', ['a'])).toEqual({
      command: 'remove_override_item',
      args: { id: 'a' }
    })
    expect(resolveRustRoute('updateOverrideItem', [{ id: 'a' }])).toEqual({
      command: 'update_override_item',
      args: { item: { id: 'a' } }
    })
    expect(resolveRustRoute('getPluginConfig', [])).toEqual({
      command: 'get_plugin_config',
      args: { force: undefined }
    })
  })

  it('maps L1 part B mihomo API channels', () => {
    expect(resolveRustRoute('mihomoVersion', [])).toEqual({
      command: 'mihomo_version_cmd',
      args: {}
    })
    expect(resolveRustRoute('mihomoCloseConnection', ['conn-id'])).toEqual({
      command: 'mihomo_close_connection_cmd',
      args: { id: 'conn-id' }
    })
    expect(resolveRustRoute('mihomoCloseAllConnections', [])).toEqual({
      command: 'mihomo_close_all_connections_cmd',
      args: {}
    })
    expect(resolveRustRoute('mihomoRules', [])).toEqual({
      command: 'mihomo_rules_cmd',
      args: {}
    })
    expect(resolveRustRoute('mihomoRulesDisable', [{ '0': false }])).toEqual({
      command: 'mihomo_rules_disable_cmd',
      args: { rules: { '0': false } }
    })
    expect(resolveRustRoute('mihomoProxies', [])).toEqual({
      command: 'mihomo_proxies_cmd',
      args: {}
    })
    expect(resolveRustRoute('mihomoGroups', [])).toEqual({
      command: 'mihomo_groups_cmd',
      args: { includeHidden: undefined }
    })
    expect(resolveRustRoute('mihomoGroups', [true])).toEqual({
      command: 'mihomo_groups_cmd',
      args: { includeHidden: true }
    })
    expect(resolveRustRoute('mihomoGroupsCompact', [])).toEqual({
      command: 'mihomo_groups_compact_cmd',
      args: { includeHidden: undefined }
    })
    expect(resolveRustRoute('mihomoGroupsCompact', [true])).toEqual({
      command: 'mihomo_groups_compact_cmd',
      args: { includeHidden: true }
    })
    expect(resolveRustRoute('mihomoProxyProviders', [])).toEqual({
      command: 'mihomo_proxy_providers_cmd',
      args: {}
    })
    expect(resolveRustRoute('mihomoUpdateProxyProviders', ['p1'])).toEqual({
      command: 'mihomo_update_proxy_providers_cmd',
      args: { name: 'p1' }
    })
    expect(resolveRustRoute('mihomoRuleProviders', [])).toEqual({
      command: 'mihomo_rule_providers_cmd',
      args: {}
    })
    expect(resolveRustRoute('mihomoUpdateRuleProviders', ['r1'])).toEqual({
      command: 'mihomo_update_rule_providers_cmd',
      args: { name: 'r1' }
    })
    expect(resolveRustRoute('mihomoChangeProxy', ['g', 'p'])).toEqual({
      command: 'mihomo_change_proxy_cmd',
      args: { group: 'g', proxy: 'p' }
    })
    expect(resolveRustRoute('mihomoUnfixedProxy', ['g'])).toEqual({
      command: 'mihomo_unfixed_proxy_cmd',
      args: { group: 'g' }
    })
    expect(resolveRustRoute('mihomoUpgradeGeo', [])).toEqual({
      command: 'mihomo_upgrade_geo_cmd',
      args: {}
    })
    expect(resolveRustRoute('mihomoUpgrade', [])).toEqual({
      command: 'mihomo_upgrade_cmd',
      args: {}
    })
    expect(resolveRustRoute('mihomoUpgradeUI', [])).toEqual({
      command: 'mihomo_upgrade_ui_cmd',
      args: {}
    })
    expect(resolveRustRoute('mihomoProxyDelay', ['p', 'http://x', 'prov'])).toEqual({
      command: 'mihomo_proxy_delay_cmd',
      args: { proxy: 'p', url: 'http://x', provider: 'prov' }
    })
    expect(resolveRustRoute('mihomoGroupDelay', ['g'])).toEqual({
      command: 'mihomo_group_delay_cmd',
      args: { group: 'g', url: undefined }
    })
    expect(resolveRustRoute('mihomoGroupDelayBatch', ['g', ['a', 'b']])).toEqual({
      command: 'mihomo_group_delay_batch_cmd',
      args: { group: 'g', names: ['a', 'b'], url: undefined }
    })
    expect(resolveRustRoute('mihomoGroupDelayBatch', ['g', ['a'], 'http://x'])).toEqual({
      command: 'mihomo_group_delay_batch_cmd',
      args: { group: 'g', names: ['a'], url: 'http://x' }
    })
    expect(resolveRustRoute('getDelayHistory', [['a', 'b']])).toEqual({
      command: 'get_delay_history',
      args: { names: ['a', 'b'] }
    })
    expect(resolveRustRoute('coreUptimeSecs', [])).toEqual({
      command: 'core_uptime_secs_cmd',
      args: {}
    })
    expect(resolveRustRoute('setStreamSubscription', ['connections', true])).toEqual({
      command: 'set_stream_subscription',
      args: { kind: 'connections', active: true }
    })
    expect(resolveRustRoute('patchMihomoConfig', [{ mode: 'global' }])).toEqual({
      command: 'patch_mihomo_config_cmd',
      args: { patch: { mode: 'global' } }
    })
    expect(resolveRustRoute('mihomoSmartGroupWeights', ['g'])).toEqual({
      command: 'mihomo_smart_group_weights_cmd',
      args: { groupName: 'g' }
    })
    expect(resolveRustRoute('mihomoSmartFlushCache', [])).toEqual({
      command: 'mihomo_smart_flush_cache_cmd',
      args: { configName: undefined }
    })
    expect(resolveRustRoute('mihomoHotReloadConfig', [])).toEqual({
      command: 'mihomo_hot_reload_config_cmd',
      args: {}
    })
  })

  it('maps L2 part A core manager channels', () => {
    expect(resolveRustRoute('restartCore', [])).toEqual({
      command: 'restart_core_cmd',
      args: {}
    })
    expect(resolveRustRoute('hasCoreProcess', [])).toEqual({
      command: 'has_core_process_cmd',
      args: {}
    })
    expect(resolveRustRoute('quitWithoutCore', [])).toEqual({
      command: 'quit_without_core_cmd',
      args: {}
    })
  })

  it('maps L1 part C runtime config channels', () => {
    expect(resolveRustRoute('getRuntimeConfig', [])).toEqual({
      command: 'get_runtime_config_cmd',
      args: {}
    })
    expect(resolveRustRoute('getRuntimeConfigStr', [])).toEqual({
      command: 'get_runtime_config_str_cmd',
      args: {}
    })
  })

  it('maps L2 part B permissions / autorun / misc channels', () => {
    expect(resolveRustRoute('checkAutoRun', [])).toEqual({
      command: 'check_auto_run_cmd',
      args: {}
    })
    expect(resolveRustRoute('enableAutoRun', [])).toEqual({
      command: 'enable_auto_run_cmd',
      args: {}
    })
    expect(resolveRustRoute('disableAutoRun', [])).toEqual({
      command: 'disable_auto_run_cmd',
      args: {}
    })
    expect(resolveRustRoute('checkTunPermissions', [])).toEqual({
      command: 'check_tun_permissions_cmd',
      args: {}
    })
    expect(resolveRustRoute('grantTunPermissions', [])).toEqual({
      command: 'grant_tun_permissions_cmd',
      args: {}
    })
    expect(resolveRustRoute('manualGrantCorePermition', [])).toEqual({
      command: 'manual_grant_core_permition_cmd',
      args: {}
    })
    expect(resolveRustRoute('checkAdminPrivileges', [])).toEqual({
      command: 'check_admin_privileges_cmd',
      args: {}
    })
    expect(resolveRustRoute('restartAsAdmin', [])).toEqual({
      command: 'restart_as_admin_cmd',
      args: {}
    })
    expect(resolveRustRoute('checkMihomoCorePermissions', [])).toEqual({
      command: 'check_mihomo_core_permissions_cmd',
      args: {}
    })
    expect(resolveRustRoute('requestTunPermissions', [])).toEqual({
      command: 'request_tun_permissions_cmd',
      args: {}
    })
    expect(resolveRustRoute('checkHighPrivilegeCore', [])).toEqual({
      command: 'check_high_privilege_core_cmd',
      args: {}
    })
    expect(resolveRustRoute('showTunPermissionDialog', [])).toEqual({
      command: 'show_tun_permission_dialog_cmd',
      args: {}
    })
    expect(resolveRustRoute('showErrorDialog', ['Title', 'Message'])).toEqual({
      command: 'show_error_dialog_cmd',
      args: { title: 'Title', message: 'Message' }
    })
    expect(resolveRustRoute('openUWPTool', [])).toEqual({
      command: 'open_uwp_tool_cmd',
      args: {}
    })
    expect(resolveRustRoute('setupFirewall', [])).toEqual({
      command: 'setup_firewall_cmd',
      args: {}
    })
  })

  it('maps L1 part D profile channels', () => {
    expect(resolveRustRoute('setProfileStr', ['abc', 'proxies: []'])).toEqual({
      command: 'set_profile_str',
      args: { id: 'abc', content: 'proxies: []' }
    })
    expect(resolveRustRoute('addProfileItem', [{ type: 'remote', url: 'http://x' }])).toEqual({
      command: 'add_profile_item',
      args: { item: { type: 'remote', url: 'http://x' } }
    })
    expect(resolveRustRoute('changeCurrentProfile', ['abc'])).toEqual({
      command: 'change_current_profile',
      args: { id: 'abc' }
    })
    expect(resolveRustRoute('convertMrsRuleset', ['/tmp/a.mrs', 'domain'])).toEqual({
      command: 'convert_mrs_ruleset',
      args: { filePath: '/tmp/a.mrs', behavior: 'domain' }
    })
  })

  it('maps L3 auto-switch / profile-updater channels', () => {
    expect(resolveRustRoute('getAutoProxySwitchState', [])).toEqual({
      command: 'get_auto_proxy_switch_state_cmd',
      args: {}
    })
    expect(resolveRustRoute('restartAutoProxySwitch', [])).toEqual({
      command: 'restart_auto_proxy_switch_cmd',
      args: {}
    })
    expect(resolveRustRoute('runAutoProxySwitchCheck', ['manual'])).toEqual({
      command: 'run_auto_proxy_switch_check_cmd',
      args: { reason: 'manual' }
    })
    expect(resolveRustRoute('runAutoProxySwitchCheck', [])).toEqual({
      command: 'run_auto_proxy_switch_check_cmd',
      args: { reason: undefined }
    })
    expect(resolveRustRoute('addProfileUpdater', [{ id: 'abc', type: 'remote' }])).toEqual({
      command: 'add_profile_updater_cmd',
      args: { item: { id: 'abc', type: 'remote' } }
    })
    expect(resolveRustRoute('removeProfileUpdater', ['abc'])).toEqual({
      command: 'remove_profile_updater_cmd',
      args: { id: 'abc' }
    })
    expect(resolveRustRoute('getSmartOverrideContent', [])).toEqual({
      command: 'get_smart_override_content',
      args: {}
    })
  })

  it('maps L3 part B backup and gist channels', () => {
    expect(resolveRustRoute('webdavBackup', [])).toEqual({
      command: 'webdav_backup_cmd',
      args: {}
    })
    expect(resolveRustRoute('webdavRestore', ['a.zip'])).toEqual({
      command: 'webdav_restore_cmd',
      args: { filename: 'a.zip' }
    })
    expect(resolveRustRoute('listWebdavBackups', [])).toEqual({
      command: 'list_webdav_backups_cmd',
      args: {}
    })
    expect(resolveRustRoute('webdavDelete', ['a.zip'])).toEqual({
      command: 'webdav_delete_cmd',
      args: { filename: 'a.zip' }
    })
    expect(resolveRustRoute('reinitWebdavBackupScheduler', [])).toEqual({
      command: 'reinit_webdav_backup_scheduler_cmd',
      args: {}
    })
    expect(resolveRustRoute('exportLocalBackup', [])).toEqual({
      command: 'export_local_backup_cmd',
      args: {}
    })
    expect(resolveRustRoute('importLocalBackup', [])).toEqual({
      command: 'import_local_backup_cmd',
      args: {}
    })
    expect(resolveRustRoute('getGistUrl', [])).toEqual({
      command: 'get_gist_url_cmd',
      args: {}
    })
    expect(resolveRustRoute('generateGistAgeKeyPair', [])).toEqual({
      command: 'generate_gist_age_key_pair_cmd',
      args: {}
    })
    expect(resolveRustRoute('exportGistAgeSecretKey', [])).toEqual({
      command: 'export_gist_age_secret_key_cmd',
      args: {}
    })
  })

  it('maps L3 part C plugin channels', () => {
    expect(resolveRustRoute('previewPlugin', ['aGVsbG8='])).toEqual({
      command: 'preview_plugin',
      args: { fileBytesB64: 'aGVsbG8=' }
    })
    expect(resolveRustRoute('installPlugin', ['aGVsbG8='])).toEqual({
      command: 'install_plugin',
      args: { fileBytesB64: 'aGVsbG8=' }
    })
    expect(resolveRustRoute('loginPlugin', ['abc'])).toEqual({
      command: 'login_plugin',
      args: { id: 'abc' }
    })
    expect(resolveRustRoute('removePlugin', ['abc'])).toEqual({
      command: 'remove_plugin',
      args: { id: 'abc' }
    })
    expect(resolveRustRoute('updatePluginProfile', ['abc', true])).toEqual({
      command: 'update_plugin_profile',
      args: { id: 'abc', force: true }
    })
    expect(resolveRustRoute('updatePluginProfile', ['abc'])).toEqual({
      command: 'update_plugin_profile',
      args: { id: 'abc', force: undefined }
    })
    expect(resolveRustRoute('patchPluginItem', ['abc', { useProxy: true }])).toEqual({
      command: 'resolve_patch_plugin_item',
      args: { id: 'abc', patch: { useProxy: true } }
    })
  })

  it('maps L3 part D remaining handlers', () => {
    expect(resolveRustRoute('startMonitor', [])).toEqual({
      command: 'start_monitor_cmd',
      args: {}
    })
    expect(resolveRustRoute('checkUpdate', [])).toEqual({
      command: 'check_update_cmd',
      args: {}
    })
    expect(resolveRustRoute('downloadAndInstallUpdate', ['1.2.3'])).toEqual({
      command: 'download_and_install_update_cmd',
      args: { version: '1.2.3' }
    })
    expect(resolveRustRoute('fetchMihomoTags', [])).toEqual({
      command: 'fetch_mihomo_tags_cmd',
      args: { forceRefresh: undefined }
    })
    expect(resolveRustRoute('fetchMihomoTags', [true])).toEqual({
      command: 'fetch_mihomo_tags_cmd',
      args: { forceRefresh: true }
    })
    expect(resolveRustRoute('installSpecificMihomoCore', ['v1.19.0'])).toEqual({
      command: 'install_specific_mihomo_core_cmd',
      args: { version: 'v1.19.0' }
    })
    expect(resolveRustRoute('clearMihomoVersionCache', [])).toEqual({
      command: 'clear_mihomo_version_cache_cmd',
      args: {}
    })
    expect(resolveRustRoute('resolveThemes', [])).toEqual({
      command: 'resolve_themes_cmd',
      args: {}
    })
    expect(resolveRustRoute('fetchThemes', [])).toEqual({
      command: 'fetch_themes_cmd',
      args: {}
    })
    expect(resolveRustRoute('importThemes', [['/tmp/a.css']])).toEqual({
      command: 'import_themes_cmd',
      args: { files: ['/tmp/a.css'] }
    })
    expect(resolveRustRoute('applyTheme', ['default.css'])).toEqual({
      command: 'apply_theme_cmd',
      args: { theme: 'default.css' }
    })
    expect(resolveRustRoute('fetchIPInfo', ['http://x'])).toEqual({
      command: 'fetch_ip_info_cmd',
      args: { url: 'http://x' }
    })
    expect(resolveRustRoute('measureLatency', ['http://x'])).toEqual({
      command: 'measure_latency_cmd',
      args: { url: 'http://x' }
    })
    expect(resolveRustRoute('getImageDataURL', ['http://x/i.png'])).toEqual({
      command: 'get_image_data_url_cmd',
      args: { url: 'http://x/i.png' }
    })
    expect(resolveRustRoute('getIconDataURL', ['/Applications/Foo.app'])).toEqual({
      command: 'get_icon_data_url_cmd',
      args: { appPath: '/Applications/Foo.app' }
    })
    expect(resolveRustRoute('getAppName', ['/Applications/Foo.app'])).toEqual({
      command: 'get_app_name_cmd',
      args: { appPath: '/Applications/Foo.app' }
    })
    expect(resolveRustRoute('changeLanguage', ['zh-CN'])).toEqual({
      command: 'change_language_cmd',
      args: { lng: 'zh-CN' }
    })
    expect(resolveRustRoute('setTitleBarOverlay', [{ height: 47 }])).toEqual({
      command: 'set_title_bar_overlay_cmd',
      args: { overlay: { height: 47 } }
    })
    expect(resolveRustRoute('resetAppConfig', [])).toEqual({
      command: 'reset_app_config_cmd',
      args: {}
    })
    expect(resolveRustRoute('setNativeTheme', ['dark'])).toEqual({
      command: 'set_native_theme_cmd',
      args: { theme: 'dark' }
    })
    expect(resolveRustRoute('createHeapSnapshot', [])).toEqual({
      command: 'create_heap_snapshot_cmd',
      args: {}
    })
  })
})
