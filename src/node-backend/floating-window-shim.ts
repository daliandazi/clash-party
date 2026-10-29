import { broadcastEvent } from './server'

export const floatingWindow = {
  webContents: {
    send(channel: string, ...args: unknown[]): void {
      broadcastEvent(channel, ...args)
    }
  },
  isDestroyed: () => false
}

export async function showFloatingWindow(): Promise<void> {
  /* noop */
}

export async function triggerFloatingWindow(): Promise<void> {
  /* noop */
}

export async function closeFloatingWindow(): Promise<void> {
  /* noop */
}

export async function showContextMenu(): Promise<void> {
  /* noop */
}
