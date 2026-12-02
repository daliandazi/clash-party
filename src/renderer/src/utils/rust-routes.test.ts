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
})
