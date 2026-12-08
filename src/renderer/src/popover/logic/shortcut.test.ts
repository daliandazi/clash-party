import { describe, expect, it } from 'vitest'
import { keyEventToAccelerator, type ShortcutKeyEvent } from './shortcut'

function event(partial: Partial<ShortcutKeyEvent>): ShortcutKeyEvent {
  return {
    code: '',
    key: '',
    ctrlKey: false,
    shiftKey: false,
    metaKey: false,
    altKey: false,
    ...partial
  }
}

describe('keyEventToAccelerator', () => {
  it('Backspace 返回空字符串用于清除', () => {
    expect(keyEventToAccelerator(event({ code: 'Backspace', key: 'Backspace' }), 'darwin')).toBe('')
  })

  it('字母按键去掉 Key 前缀', () => {
    expect(keyEventToAccelerator(event({ code: 'KeyA', key: 'a' }), 'darwin')).toBe('A')
  })

  it('数字按键去掉 Digit 前缀', () => {
    expect(keyEventToAccelerator(event({ code: 'Digit1', key: '1' }), 'darwin')).toBe('1')
  })

  it('方向键去掉 Arrow 前缀', () => {
    expect(keyEventToAccelerator(event({ code: 'ArrowUp', key: 'ArrowUp' }), 'darwin')).toBe('Up')
  })

  it('组合键按 Ctrl / Shift / Command / Alt 顺序拼接', () => {
    expect(
      keyEventToAccelerator(
        event({ code: 'KeyA', key: 'a', ctrlKey: true, shiftKey: true, altKey: true }),
        'darwin'
      )
    ).toBe('Ctrl+Shift+Alt+A')
  })

  it('meta 键在 macOS 拼成 Command，其它平台拼成 Super', () => {
    expect(keyEventToAccelerator(event({ code: 'KeyS', key: 's', metaKey: true }), 'darwin')).toBe(
      'Command+S'
    )
    expect(keyEventToAccelerator(event({ code: 'KeyS', key: 's', metaKey: true }), 'win32')).toBe(
      'Super+S'
    )
  })

  it('功能键保持 F1-F12 原样', () => {
    expect(keyEventToAccelerator(event({ code: 'F5', key: 'F5' }), 'darwin')).toBe('F5')
  })

  it('特殊按键走 keyMap 映射', () => {
    expect(keyEventToAccelerator(event({ code: 'Space', key: ' ' }), 'darwin')).toBe('Space')
    expect(keyEventToAccelerator(event({ code: 'Backquote', key: '`' }), 'darwin')).toBe('`')
    expect(keyEventToAccelerator(event({ code: 'Escape', key: 'Escape' }), 'darwin')).toBe('Esc')
  })

  it('小键盘按键转成 Electron 接受的小写名', () => {
    expect(keyEventToAccelerator(event({ code: 'NumpadAdd', key: '+' }), 'darwin')).toBe('numadd')
    expect(keyEventToAccelerator(event({ code: 'Numpad1', key: '1' }), 'darwin')).toBe('Num1')
    expect(keyEventToAccelerator(event({ code: 'NumpadDecimal', key: '.' }), 'darwin')).toBe(
      'numdec'
    )
  })

  it('无法识别的按键返回空字符串', () => {
    expect(keyEventToAccelerator(event({ code: 'Enter', key: 'Enter' }), 'darwin')).toBe('')
  })
})
