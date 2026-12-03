declare global {
  interface Window {
    __TAURI__?: {
      core: {
        invoke<T>(command: string, args?: unknown): Promise<T>
      }
      event: {
        listen<T = unknown>(
          channel: string,
          handler: (event: { event: string; id: number; payload: T }) => void
        ): Promise<() => void>
      }
      window: {
        getCurrentWindow(): {
          startDragging(): Promise<void>
          toggleMaximize(): Promise<void>
          setTheme(theme: 'light' | 'dark' | null): Promise<void>
        }
      }
    }
    electron?: {
      ipcRenderer: {
        invoke(channel: string, ...args: unknown[]): Promise<unknown>
        on(channel: string, listener: (event: unknown, ...args: unknown[]) => void): void
        removeListener(
          channel: string,
          listener: (event: unknown, ...args: unknown[]) => void
        ): void
        send(channel: string, ...args: unknown[]): void
      }
      process: {
        platform: NodeJS.Platform
      }
    }
  }
}

export interface TitleBarOverlayOptions {
  color?: string
  symbolColor?: string
  height?: number
}

export {}
