import { broadcastEvent } from './server'

const webContentsProxy = {
  send(channel: string, ...args: unknown[]): void {
    broadcastEvent(channel, ...args)
  }
}

export const mainWindow = {
  webContents: webContentsProxy,
  setAlwaysOnTop: () => {},
  isAlwaysOnTop: () => false,
  setTitleBarOverlay: () => {},
  show: () => {},
  hide: () => {},
  close: () => {},
  focus: () => {},
  minimize: () => {},
  maximize: () => {},
  isMaximized: () => false,
  isMinimized: () => false,
  isVisible: () => false,
  isDestroyed: () => false,
  restore: () => {},
  setSize: () => {},
  getSize: () => [800, 600],
  setPosition: () => {},
  getPosition: () => [0, 0],
  setBounds: () => {},
  getBounds: () => ({ x: 0, y: 0, width: 800, height: 600 })
}

export const floatingWindow = {
  webContents: webContentsProxy,
  isDestroyed: () => false,
  show: () => {},
  hide: () => {},
  close: () => {}
}

export function showMainWindow(): void {
  /* noop */
}
export function closeMainWindow(): void {
  /* noop */
}
export function triggerMainWindow(): void {
  /* noop */
}
