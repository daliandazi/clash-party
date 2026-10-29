import { broadcastEvent } from './server'

export const tray = null

export const buildContextMenu = async () => null

export async function createTray(): Promise<void> {
  /* noop */
}

export async function copyEnv(): Promise<void> {
  /* noop */
}

export async function showTrayIcon(): Promise<void> {
  /* noop */
}

export async function closeTrayIcon(): Promise<void> {
  /* noop */
}

export async function showDockIcon(): Promise<void> {
  /* noop */
}

export async function hideDockIcon(): Promise<void> {
  /* noop */
}

export function updateTrayIconImmediate(_sysProxyEnabled: boolean, _tunEnabled: boolean): void {
  broadcastEvent('trayIconUpdated', { _sysProxyEnabled, _tunEnabled })
}

export async function updateTrayIcon(): Promise<void> {
  /* noop */
}
