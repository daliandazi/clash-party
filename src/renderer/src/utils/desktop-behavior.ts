// WKWebView 不认 -webkit-app-region，也没有 Electron 那样被清空的应用菜单，
// 这里把拖拽区、全选、右键菜单的行为补成桌面应用的样子
const NO_DRAG =
  '.app-nodrag, button, a, input, textarea, select, [role="button"], [contenteditable="true"], .sider-item, .outbound-segmented, .proxy-group-header, .proxy-node-item, .auto-switch-bar'
const EDITABLE = 'input, textarea, select, [contenteditable="true"], .select-text, .monaco-editor'

function isEditable(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest(EDITABLE) !== null
}

export function applyDesktopBehavior({ maximizeOnDoubleClick = true } = {}): void {
  const tauri = window.__TAURI__
  if (!tauri) return
  const win = tauri.window.getCurrentWindow()

  document.addEventListener('mousedown', (e) => {
    if (e.button !== 0 || !(e.target instanceof Element)) return
    const region = e.target.closest(`.app-drag, ${NO_DRAG}`)
    if (!region?.classList.contains('app-drag')) return
    e.preventDefault()
    if (e.detail === 2) {
      if (maximizeOnDoubleClick) win.toggleMaximize().catch(() => {})
    } else {
      win.startDragging().catch(() => {})
    }
  })

  document.addEventListener('keydown', (e) => {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'a' && !isEditable(e.target)) {
      e.preventDefault()
    }
  })

  document.addEventListener('contextmenu', (e) => {
    if (!isEditable(e.target)) e.preventDefault()
  })
}
