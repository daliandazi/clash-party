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

    try {
      const result = await handler(...args)
      res.json({ result })
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e)
      res.status(500).json({ invokeError: message })
    }
  })

  app.get('/api/handlers', (_req, res) => {
    res.json({ channels: Object.keys(handlerRegistry) })
  })

  const server = createServer(app)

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
      console.log(`[node-backend] listening on 127.0.0.1:${actualPort}`)
      resolve({
        port: actualPort,
        close: () => new Promise<void>((res) => server.close(() => res()))
      })
    })
  })
}
