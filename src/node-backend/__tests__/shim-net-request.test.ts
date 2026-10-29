import { EventEmitter } from 'events'
import http from 'http'
import { afterAll, beforeAll, describe, expect, it } from 'vitest'
import { net } from '../electron-shim'

let echoServer: http.Server
let echoPort: number

beforeAll(
  () =>
    new Promise<void>((resolve) => {
      echoServer = http.createServer((req, res) => {
        let body = ''
        req.on('data', (chunk) => (body += chunk))
        req.on('end', () => {
          res.writeHead(200, { 'Content-Type': 'text/plain' })
          res.end(`echo:${req.method}:${req.url}:${body}`)
        })
      })
      echoServer.listen(0, '127.0.0.1', () => {
        echoPort = (echoServer.address() as { port: number }).port
        resolve()
      })
    })
)

afterAll(() => new Promise<void>((resolve) => echoServer.close(() => resolve())))

describe('net.request shim', () => {
  it('GET request resolves with response data', async () => {
    const result = await new Promise<string>((resolve, reject) => {
      const req = net.request({ url: `http://127.0.0.1:${echoPort}/hello`, method: 'GET' })
      const chunks: Buffer[] = []
      req.on('response', (res: EventEmitter & { statusCode: number }) => {
        expect(res.statusCode).toBe(200)
        res.on('data', (c: Buffer) => chunks.push(c))
        res.on('end', () => resolve(Buffer.concat(chunks).toString()))
        res.on('error', reject)
      })
      req.on('error', reject)
      req.end()
    })
    expect(result).toBe('echo:GET:/hello:')
  })

  it('POST request sends body and resolves', async () => {
    const result = await new Promise<string>((resolve, reject) => {
      const req = net.request({ url: `http://127.0.0.1:${echoPort}/data`, method: 'POST' })
      const chunks: Buffer[] = []
      req.on('response', (res: EventEmitter) => {
        res.on('data', (c: Buffer) => chunks.push(c))
        res.on('end', () => resolve(Buffer.concat(chunks).toString()))
        res.on('error', reject)
      })
      req.on('error', reject)
      req.write('hello-body', 'utf-8')
      req.end()
    })
    expect(result).toBe('echo:POST:/data:hello-body')
  })

  it('abort() emits error event — prevents timeout from hanging forever', async () => {
    // 一个永不回应的服务器，模拟网络超时
    const hangServer = await new Promise<http.Server>((resolve) => {
      const s = http.createServer(() => {
        // 故意不回应，模拟超时场景
      })
      s.listen(0, '127.0.0.1', () => resolve(s))
    })
    const hangPort = (hangServer.address() as { port: number }).port

    try {
      const error = await new Promise<Error>((resolve, reject) => {
        const req = net.request({ url: `http://127.0.0.1:${hangPort}/`, method: 'GET' })
        req.on('response', () => reject(new Error('should not get response')))
        req.on('error', (err: Error) => resolve(err))
        req.end()
        // 模拟 chromeRequest.ts 里的超时 abort()
        setTimeout(() => req.abort(), 50)
      })
      expect(error).toBeInstanceOf(Error)
      expect(error.message).toMatch(/abort/i)
    } finally {
      await new Promise<void>((r) => hangServer.close(() => r()))
    }
  })

  it('abort() is idempotent — calling twice emits error only once', async () => {
    const hangServer = await new Promise<http.Server>((resolve) => {
      const s = http.createServer(() => {})
      s.listen(0, '127.0.0.1', () => resolve(s))
    })
    const hangPort = (hangServer.address() as { port: number }).port

    try {
      let errorCount = 0
      await new Promise<void>((resolve) => {
        const req = net.request({ url: `http://127.0.0.1:${hangPort}/`, method: 'GET' })
        req.on('error', () => {
          errorCount++
        })
        req.end()
        setTimeout(() => {
          req.abort()
          req.abort() // 第二次调用不应再触发 error
          setTimeout(resolve, 100)
        }, 50)
      })
      expect(errorCount).toBe(1)
    } finally {
      await new Promise<void>((r) => hangServer.close(() => r()))
    }
  })
})
