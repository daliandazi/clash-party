import { createServer } from 'http'
import { EventEmitter } from 'events'
import express from 'express'
import { WebSocketServer, WebSocket } from 'ws'

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type AsyncFn = (...args: any[]) => Promise<any>
// eslint-disable-next-line @typescript-eslint/no-explicit-any
type SyncFn = (...args: any[]) => any

const ALLOWED_ORIGINS =
  /^(tauri:\/\/localhost|https?:\/\/tauri\.localhost|http:\/\/localhost:5173)$/

const eventBus = new EventEmitter()
eventBus.setMaxListeners(100)

interface BunSocket {
  send(data: string): void
}

interface BunRuntime {
  serve(options: {
    port: number
    hostname: string
    fetch(req: Request, server: { upgrade(req: Request): boolean }): Response | undefined
    websocket: {
      open(ws: BunSocket): void
      close(ws: BunSocket): void
      message(): void
    }
  }): { port: number; stop(): void }
}

function startBunEventServer(bun: BunRuntime): { port: number; stop(): void } {
  const listeners = new Map<BunSocket, (data: unknown) => void>()
  return bun.serve({
    port: 0,
    hostname: '127.0.0.1',
    fetch(req, srv) {
      if (new URL(req.url).pathname === '/ws/events' && srv.upgrade(req)) return undefined
      return new Response('Not Found', { status: 404 })
    },
    websocket: {
      open(ws) {
        const onBroadcast = (data: unknown): void => ws.send(JSON.stringify(data))
        listeners.set(ws, onBroadcast)
        eventBus.on('__broadcast__', onBroadcast)
      },
      close(ws) {
        const onBroadcast = listeners.get(ws)
        if (onBroadcast) eventBus.off('__broadcast__', onBroadcast)
        listeners.delete(ws)
      },
      message() {
        // 前端→后端的 send 通道目前不经事件 WS 处理
      }
    }
  })
}

export function broadcastEvent(channel: string, ...args: unknown[]): void {
  eventBus.emit('__broadcast__', { channel, args })
}

const handlerRegistry: Record<string, AsyncFn | SyncFn> = {}

export function registerHandler(channel: string, handler: AsyncFn | SyncFn): void {
  handlerRegistry[channel] = handler
}

export function registerHandlers(handlers: Record<string, AsyncFn | SyncFn>, isAsync = true): void {
  for (const [channel, handler] of Object.entries(handlers)) {
    if (isAsync) {
      handlerRegistry[channel] = async (...args: unknown[]) => {
        try {
          return await handler(...args)
        } catch (e) {
          if (e && typeof e === 'object' && 'message' in e) {
            return { invokeError: (e as Error).message }
          }
          return { invokeError: typeof e === 'string' ? e : 'Unknown Error' }
        }
      }
    } else {
      // sync handler 也包装异常，保持与 async 一致的 invokeError 格式
      handlerRegistry[channel] = (...args: unknown[]) => {
        try {
          return handler(...args)
        } catch (e) {
          if (e && typeof e === 'object' && 'message' in e) {
            return { invokeError: (e as Error).message }
          }
          return { invokeError: typeof e === 'string' ? e : 'Unknown Error' }
        }
      }
    }
  }
}

// 用户交互类操作（切换节点、改配置）不应被测速请求阻塞
// 把它们放到 setImmediate 之后、setTimeout 0 之前的微任务槽，
// 效果上相当于"当前事件循环轮次结束后优先执行"
const HIGH_PRIORITY_CHANNELS = new Set([
  'mihomoChangeProxy',
  'mihomoUnfixedProxy',
  'patchMihomoConfig',
  'patchControledMihomoConfig',
  'triggerSysProxy',
  'patchAppConfig'
])

// 测速并发限速：最多 8 个测速请求同时进 node-backend，避免把连接池打满
// 高优先级操作不受此限速影响
let _delaySlots = 8
const _delayQueue: Array<() => void> = []

function acquireDelaySlot(): Promise<void> {
  if (_delaySlots > 0) {
    _delaySlots--
    return Promise.resolve()
  }
  return new Promise<void>((resolve) => _delayQueue.push(resolve))
}

function releaseDelaySlot(): void {
  const next = _delayQueue.shift()
  if (next) {
    next()
  } else {
    _delaySlots++
  }
}

const DELAY_CHANNELS = new Set(['mihomoProxyDelay', 'mihomoGroupDelay'])

export async function startServer(
  port: number
): Promise<{ port: number; close: () => Promise<void> }> {
  const app = express()
  // 前端源是 http://localhost:5173（dev）或 tauri://localhost（打包），与 127.0.0.1 跨域
  app.use((req, res, next) => {
    const origin = req.headers.origin
    if (origin && ALLOWED_ORIGINS.test(origin)) {
      res.setHeader('Access-Control-Allow-Origin', origin)
      res.setHeader('Vary', 'Origin')
      res.setHeader('Access-Control-Allow-Methods', 'GET, POST, OPTIONS')
      res.setHeader('Access-Control-Allow-Headers', 'Content-Type')
    }
    if (req.method === 'OPTIONS') {
      res.sendStatus(204)
      return
    }
    next()
  })
  app.use(express.json({ limit: '50mb' }))

  app.get('/api/health', (_req, res) => {
    res.json({ status: 'ok', handlers: Object.keys(handlerRegistry).length })
  })
  app.post('/api/invoke/:channel', async (req, res) => {
    const { channel } = req.params
    const args: unknown[] = req.body?.args ?? []
    const handler = handlerRegistry[channel]

    if (!handler) {
      res.status(404).json({ invokeError: `Unknown channel: ${channel}` })
      return
    }

    // 高优先级操作（用户交互）不等待当前事件循环里积压的测速任务
    const run = async (): Promise<void> => {
      try {
        const result = await handler(...args)
        res.json({ result })
      } catch (e) {
        const message = e instanceof Error ? e.message : String(e)
        res.status(500).json({ invokeError: message })
      }
    }

    if (DELAY_CHANNELS.has(channel)) {
      // 测速请求走限速通道，最多 8 个并发
      await acquireDelaySlot()
      try {
        await run()
      } finally {
        releaseDelaySlot()
      }
    } else if (HIGH_PRIORITY_CHANNELS.has(channel)) {
      setImmediate(run)
    } else {
      await run()
    }
  })

  app.get('/api/handlers', (_req, res) => {
    res.json({ channels: Object.keys(handlerRegistry) })
  })

  const server = createServer(app)

  // bun 编译的二进制里 http.Server 的 upgrade 事件不会触发，ws 握手永远挂起。
  // 这时另起一个 Bun.serve 只负责 /ws/events，端口通过 __WS_PORT__ 告诉 Tauri。
  const bun = (globalThis as { Bun?: BunRuntime }).Bun
  if (bun) {
    const wsServer = startBunEventServer(bun)
    process.stdout.write(`__WS_PORT__=${wsServer.port}\n`)
    return new Promise((resolve) => {
      server.listen(port, '127.0.0.1', () => {
        const addr = server.address()
        const actualPort = typeof addr === 'object' && addr ? addr.port : port
        resolve({
          port: actualPort,
          close: () =>
            new Promise<void>((res) => {
              wsServer.stop()
              server.close(() => res())
            })
        })
      })
    })
  }

  const wss = new WebSocketServer({ server, path: '/ws/events' })

  wss.on('connection', (ws) => {
    const onBroadcast = (data: { channel: string; args: unknown[] }): void => {
      if (ws.readyState === WebSocket.OPEN) {
        ws.send(JSON.stringify(data))
      }
    }
    eventBus.on('__broadcast__', onBroadcast)
    ws.on('close', () => eventBus.off('__broadcast__', onBroadcast))
  })

  return new Promise((resolve) => {
    server.listen(port, '127.0.0.1', () => {
      const addr = server.address()
      const actualPort = typeof addr === 'object' && addr ? addr.port : port
      resolve({
        port: actualPort,
        close: () => new Promise<void>((res) => server.close(() => res()))
      })
    })
  })
}
