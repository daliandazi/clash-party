import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { registerHandlers, startServer } from '../server'

let srv: Awaited<ReturnType<typeof startServer>>
let baseUrl: string

beforeEach(async () => {
  srv = await startServer(0)
  baseUrl = `http://127.0.0.1:${srv.port}`
})

afterEach(async () => {
  await srv.close()
})

async function post(channel: string, args: unknown[] = []) {
  const r = await fetch(`${baseUrl}/api/invoke/${channel}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ args })
  })
  return r.json()
}

describe('registerHandlers — sync handler 异常处理', () => {
  it('sync handler 抛出 Error 时返回 invokeError 而不是 500', async () => {
    registerHandlers(
      {
        throwingSync: () => {
          throw new Error('sync boom')
        }
      },
      false
    )
    const body = await post('throwingSync')
    expect(body).toEqual({ result: { invokeError: 'sync boom' } })
  })

  it('sync handler 抛出字符串时也返回 invokeError', async () => {
    registerHandlers(
      {
        throwingString: () => {
          throw 'oops'
        }
      },
      false
    )
    const body = await post('throwingString')
    expect(body.result.invokeError).toBe('oops')
  })

  it('async handler 抛出时同样返回 invokeError', async () => {
    registerHandlers(
      {
        throwingAsync: async () => {
          throw new Error('async boom')
        }
      },
      true
    )
    const body = await post('throwingAsync')
    expect(body).toEqual({ result: { invokeError: 'async boom' } })
  })

  it('sync handler 正常返回值正确透传', async () => {
    registerHandlers({ echo: (x: unknown) => x }, false)
    const body = await post('echo', [42])
    expect(body).toEqual({ result: 42 })
  })
})

describe('startServer — port=0 直接分配，不 TOCTOU', () => {
  it('传 0 时返回实际端口（非 0）', () => {
    expect(srv.port).toBeGreaterThan(0)
  })

  it('健康检查可达', async () => {
    const r = await fetch(`${baseUrl}/api/health`)
    const body = await r.json()
    expect(body.status).toBe('ok')
  })
})

describe('CORS 中间件 — 不受 handler 改动影响', () => {
  it('来自 tauri://localhost 的 OPTIONS 返回 204 并带 CORS 头', async () => {
    const r = await fetch(`${baseUrl}/api/invoke/any`, {
      method: 'OPTIONS',
      headers: { Origin: 'tauri://localhost' }
    })
    expect(r.status).toBe(204)
    expect(r.headers.get('access-control-allow-origin')).toBe('tauri://localhost')
  })
})
