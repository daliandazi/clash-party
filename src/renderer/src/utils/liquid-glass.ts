// 系统 Liquid Glass 铺在 WebView 之下，只有 Rust 侧确认生效后才让侧栏透明，否则保留实色底
export async function initLiquidGlass(): Promise<void> {
  const tauri = window.__TAURI__
  if (!tauri) return
  const enabled = await tauri.core.invoke<boolean>('liquid_glass_enabled').catch(() => false)
  document.documentElement.classList.toggle('liquid-glass', enabled)
}

// 玻璃明暗跟随 NSWindow 外观；应用主题与系统不一致时要同步过去，否则亮玻璃上压浅色文字
export function syncWindowTheme(theme: 'system' | 'light' | 'dark'): void {
  const tauri = window.__TAURI__
  if (!tauri) return
  tauri.window
    .getCurrentWindow()
    .setTheme(theme === 'system' ? null : theme)
    .catch(() => {})
}
