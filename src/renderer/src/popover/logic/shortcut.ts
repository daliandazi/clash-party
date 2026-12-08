/**
 * 快捷键录制纯逻辑：把浏览器 KeyboardEvent 转成 Electron 加速键字符串。
 * 规则与旧设置页 shortcut-config.tsx 的 parseShortcut 完全一致，
 * 抽出来方便 vitest 单独验证转换结果。
 */

/** 只依赖 KeyboardEvent 里用到的字段，方便在测试里构造事件。 */
export interface ShortcutKeyEvent {
  code: string
  key: string
  ctrlKey: boolean
  shiftKey: boolean
  metaKey: boolean
  altKey: boolean
}

/**
 * 特殊按键 code → Electron 加速键名。
 * 其它按键按 code 前缀（Key/Digit/Arrow/Intl/Numpad/F\d+）自动处理。
 */
export const keyMap: Record<string, string> = {
  Backquote: '`',
  Backslash: '\\',
  BracketLeft: '[',
  BracketRight: ']',
  Comma: ',',
  Equal: '=',
  Minus: '-',
  Plus: 'PLUS',
  Period: '.',
  Quote: "'",
  Semicolon: ';',
  Slash: '/',
  Backspace: 'Backspace',
  CapsLock: 'Capslock',
  ContextMenu: 'Contextmenu',
  Space: 'Space',
  Tab: 'Tab',
  Convert: 'Convert',
  Delete: 'Delete',
  End: 'End',
  Help: 'Help',
  Home: 'Home',
  PageDown: 'Pagedown',
  PageUp: 'Pageup',
  Escape: 'Esc',
  PrintScreen: 'Printscreen',
  ScrollLock: 'Scrolllock',
  Pause: 'Pause',
  Insert: 'Insert',
  Suspend: 'Suspend'
}

/**
 * 把一次按键转成 Electron 加速键字符串。
 * Backspace 返回空字符串（用于清除），无法识别的按键也返回空字符串。
 */
export function keyEventToAccelerator(
  event: ShortcutKeyEvent,
  targetPlatform: NodeJS.Platform | string
): string {
  if (event.code === 'Backspace') return ''

  let code = event.code
  const key = event.key

  // 修饰键按固定顺序拼前缀：Ctrl / Shift / Command(Super) / Alt
  let mod = ''
  if (event.ctrlKey) mod = 'Ctrl'
  if (event.shiftKey) mod += `${mod.length > 0 ? '+' : ''}Shift`
  if (event.metaKey) {
    mod += `${mod.length > 0 ? '+' : ''}${targetPlatform === 'darwin' ? 'Command' : 'Super'}`
  }
  if (event.altKey) mod += `${mod.length > 0 ? '+' : ''}Alt`

  if (code.startsWith('Key')) {
    code = code.substring(3)
  } else if (code.startsWith('Digit')) {
    code = code.substring(5)
  } else if (code.startsWith('Arrow')) {
    code = code.substring(5)
  } else if (key.startsWith('Arrow')) {
    code = key.substring(5)
  } else if (code.startsWith('Intl')) {
    code = code.substring(4)
  } else if (code.startsWith('Numpad')) {
    // Electron 加速键表只接受 num0-num9/numdec/numadd/numsub/nummult/numdiv，
    // 整体转小写；'NumSubtract' 这类驼峰名匹配不上会导致注册失败
    if (code === 'NumpadAdd') code = 'numadd'
    else if (code === 'NumpadSubtract') code = 'numsub'
    else if (code === 'NumpadMultiply') code = 'nummult'
    else if (code === 'NumpadDivide') code = 'numdiv'
    else if (code === 'NumpadDecimal') code = 'numdec'
    else if (key.length === 1) code = 'Num' + code.substring(6)
    else code = key
  } else if (/F\d+/.test(code)) {
    // f1-f12 保持原样
  } else if (keyMap[code] !== undefined) {
    code = keyMap[code]
  } else {
    code = ''
  }

  return `${mod}${mod.length > 0 && code.length > 0 ? '+' : ''}${code}`
}
