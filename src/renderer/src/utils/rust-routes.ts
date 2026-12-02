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
  quitApp: { command: 'quit_app', args: noArgs }
}

export function resolveRustRoute(channel: string, args: unknown[]): RustRoute | null {
  if (!Object.prototype.hasOwnProperty.call(routes, channel)) return null
  const route = routes[channel]
  return { command: route.command, args: route.args(args) }
}
