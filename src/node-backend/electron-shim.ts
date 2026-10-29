import { EventEmitter } from 'events'
import path from 'path'
import os from 'os'
import http from 'http'
import https from 'https'
import { URL } from 'url'
import { execFile } from 'child_process'

const dataDir =
  process.env.NODE_BACKEND_DATA_DIR ||
  path.join(os.homedir(), 'Library', 'Application Support', 'mihomo-party')

// Tauri sidecar 通过环境变量传入资源目录；Rust 侧区分 dev/bundle 分别传
// extra/（dev）或 .app/Contents/Resources/（打包）
const resourcesDir = process.env.NODE_BACKEND_RESOURCES_DIR || path.join(__dirname, '../../extra')

// dirs.ts 里的 resourcesDir() 在 is.dev=false 时走 getAppPath().endsWith('asar')
// 这两个分支都从不同入口引用。为了让它能正确找到 sidecar：
// - 让 getAppPath() 返回一个以 '.asar' 结尾的虚假路径，这样 resourcesDir()
//   会走 process.resourcesPath 那条分支
// - 同时把 process.resourcesPath 设为正确的资源目录
;(process as NodeJS.Process & { resourcesPath?: string }).resourcesPath = resourcesDir

const pathMap: Record<string, string> = {
  home: os.homedir(),
  userData: dataDir,
  appData: path.join(os.homedir(), 'Library', 'Application Support'),
  temp: os.tmpdir(),
  exe: process.execPath,
  module: __dirname,
  desktop: path.join(os.homedir(), 'Desktop'),
  documents: path.join(os.homedir(), 'Documents'),
  downloads: path.join(os.homedir(), 'Downloads'),
  music: path.join(os.homedir(), 'Music'),
  pictures: path.join(os.homedir(), 'Pictures'),
  videos: path.join(os.homedir(), 'Movies'),
  logs: path.join(os.homedir(), 'Library', 'Logs', 'mihomo-party')
}

export const app = {
  getPath(name: string): string {
    const p = pathMap[name]
    if (!p) throw new Error(`Unknown path name: ${name}`)
    return p
  },
  getVersion: () => process.env.APP_VERSION || '2.0.2',
  getName: () => 'Clash Party',
  setName(_n: string) {
    /* noop */
  },
  setPath(name: string, value: string) {
    pathMap[name] = value
  },
  // 返回以 .asar 结尾的虚假路径，使 dirs.ts 的 resourcesDir() 走
  // process.resourcesPath 那条分支，而非 path.join(getAppPath(), 'resources')
  getAppPath: () => path.join(__dirname, 'app.asar'),
  getLocale: () => process.env.LANG?.split('.')[0]?.replace('_', '-') || 'zh-CN',
  isPackaged: process.env.NODE_ENV === 'production',
  // node-backend 启动后视为已就绪
  isReady: () => true,
  setAsDefaultProtocolClient: () => true,
  relaunch() {
    /* noop */
  },
  quit() {
    process.exit(0)
  },
  exit(code = 0) {
    process.exit(code)
  }
}

export const ipcMain = Object.assign(new EventEmitter(), {
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  handle(_channel: string, _handler: (...args: any[]) => any) {
    /* noop */
  }
})

// net 和 session: 用 Node http/https 替代 Electron Chromium 网络栈
// chromeRequest.ts 依赖 net.request() 和 session.setProxy()
// ssid.ts / sysproxy.ts / dns.ts 依赖 net.isOnline()
export const net = {
  // 与 Electron 语义一致：同步判断，存在非回环网卡地址即视为在线
  isOnline: () =>
    Object.values(os.networkInterfaces()).some((addrs) => (addrs ?? []).some((a) => !a.internal)),
  request: (options: {
    url: string
    method?: string
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    session?: any
    redirect?: string
    useSessionCookies?: boolean
  }) => {
    const parsed = new URL(options.url)
    const isHttps = parsed.protocol === 'https:'
    const client = isHttps ? https : http

    const req = client.request(options.url, { method: options.method || 'GET' })
    const emitter = new EventEmitter()

    req.on('response', (res) => {
      const rawHeaders: string[] = []
      Object.entries(res.headers).forEach(([k, v]) => {
        if (Array.isArray(v)) {
          v.forEach((val) => {
            rawHeaders.push(k, val)
          })
        } else if (v !== undefined) {
          rawHeaders.push(k, v)
        }
      })

      const responseWrapper = Object.assign(new EventEmitter(), {
        statusCode: res.statusCode || 200,
        statusMessage: res.statusMessage || 'OK',
        rawHeaders
      })

      res.on('data', (chunk) => responseWrapper.emit('data', chunk))
      res.on('end', () => responseWrapper.emit('end'))
      res.on('error', (err) => responseWrapper.emit('error', err))

      emitter.emit('response', responseWrapper)
    })

    let aborted = false
    req.on('error', (err) => {
      if (!aborted) emitter.emit('error', err)
    })

    return Object.assign(emitter, {
      setHeader: (k: string, v: string) => req.setHeader(k, v),
      write: (data: string | Buffer, enc: BufferEncoding = 'utf-8') => req.write(data, enc),
      end: () => req.end(),
      abort: () => {
        if (aborted) return
        aborted = true
        req.destroy()
        // Node destroy() 不触发 'error'，手动补，让 chromeRequest 里的 timeout reject 能正常跑
        setImmediate(() => emitter.emit('error', new Error('Request aborted')))
      }
      // 不覆盖 on——直接用 emitter 继承的 on，避免无限递归
    })
  }
}

export const session = {
  defaultSession: {},
  fromPartition: () => ({
    setProxy: async () => {}
  })
}

// node-backend 无 GUI，原生对话框需由 Tauri 前端实现；此处统一按"用户取消"返回
export const dialog = {
  showOpenDialogSync: () => undefined,
  showOpenDialog: async () => ({ canceled: true, filePaths: [] as string[] }),
  showSaveDialog: async () => ({ canceled: true, filePath: undefined as string | undefined }),
  showMessageBoxSync: () => 0,
  showMessageBox: async () => ({ response: 0, checkboxChecked: false }),
  showErrorBox: (title: string, content: string) => {
    console.error(`[dialog] ${title}: ${content}`)
  }
}

export const shell = {
  openPath: async () => '',
  openExternal: async () => {}
}

export const nativeTheme = {
  themeSource: 'system' as 'system' | 'light' | 'dark'
}

export const nativeImage = {
  createFromPath: () => ({
    isEmpty: () => true,
    toDataURL: () => ''
  })
}

export const BrowserWindow = class {}
export const Menu = class {}
export const Tray = class {}
// 用 osascript 发 macOS 系统通知，替代 Electron Notification
export const Notification = class {
  static isSupported = () => process.platform === 'darwin'
  private title: string
  private body: string
  constructor(options: { title?: string; body?: string } = {}) {
    this.title = options.title ?? ''
    this.body = options.body ?? ''
  }
  show(): void {
    if (process.platform !== 'darwin') return
    const script = `display notification ${JSON.stringify(this.body)} with title ${JSON.stringify(this.title)}`
    execFile('/usr/bin/osascript', ['-e', script], () => {})
  }
}
export const clipboard = {
  writeText: () => {}
}
export const globalShortcut = {
  register: () => false,
  unregister: () => {},
  unregisterAll: () => {}
}
export const powerMonitor = new EventEmitter()
export const screen = {
  getAllDisplays: () => []
}
export const safeStorage = {
  isEncryptionAvailable: () => false,
  encryptString: (s: string) => Buffer.from(s),
  decryptString: (b: Buffer) => b.toString()
}

export default {
  app,
  ipcMain,
  net,
  session,
  dialog,
  shell,
  nativeTheme,
  nativeImage,
  BrowserWindow,
  Menu,
  Tray,
  Notification,
  clipboard,
  globalShortcut,
  powerMonitor,
  screen,
  safeStorage
}
