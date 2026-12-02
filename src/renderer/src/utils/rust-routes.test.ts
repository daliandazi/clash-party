import { describe, expect, it } from 'vitest'
import { resolveRustRoute } from './rust-routes'

describe('resolveRustRoute', () => {
  it('returns null for channels still served by node-backend', () => {
    expect(resolveRustRoute('getAppConfig', [])).toBeNull()
    expect(resolveRustRoute('mihomoVersion', [])).toBeNull()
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
})
