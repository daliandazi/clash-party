import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import { registerHandlers, startServer } from '../server'

type ServerHandle = { port: number; close: () => Promise<void> }
let srv: ServerHandle

beforeEach(async () => {
  registerHandlers({ ping: async () => 'pong' }, true)
  srv = await startServer(0)
})

afterEach(async () => {
  await srv.close()
})

describe('CORS middleware', () => {
  it('preflight from localhost:5173 receives 204 and Access-Control-Allow-Origin', async () => {
    const res = await fetch(`http://127.0.0.1:${srv.port}/api/invoke/ping`, {
      method: 'OPTIONS',
      headers: {
        Origin: 'http://localhost:5173',
        'Access-Control-Request-Method': 'POST',
        'Access-Control-Request-Headers': 'Content-Type'
      }
    })
    expect(res.status).toBe(204)
    expect(res.headers.get('access-control-allow-origin')).toBe('http://localhost:5173')
    expect(res.headers.get('access-control-allow-methods')).toContain('POST')
  })

  it('preflight from tauri://localhost receives 204 and correct origin', async () => {
    const res = await fetch(`http://127.0.0.1:${srv.port}/api/invoke/ping`, {
      method: 'OPTIONS',
      headers: {
        Origin: 'tauri://localhost',
        'Access-Control-Request-Method': 'POST',
        'Access-Control-Request-Headers': 'Content-Type'
      }
    })
    expect(res.status).toBe(204)
    expect(res.headers.get('access-control-allow-origin')).toBe('tauri://localhost')
  })

  it('preflight from disallowed origin does NOT receive Access-Control-Allow-Origin', async () => {
    const res = await fetch(`http://127.0.0.1:${srv.port}/api/invoke/ping`, {
      method: 'OPTIONS',
      headers: {
        Origin: 'https://evil.example.com',
        'Access-Control-Request-Method': 'POST',
        'Access-Control-Request-Headers': 'Content-Type'
      }
    })
    expect(res.headers.get('access-control-allow-origin')).toBeNull()
  })

  it('POST from localhost:5173 receives Access-Control-Allow-Origin in response', async () => {
    const res = await fetch(`http://127.0.0.1:${srv.port}/api/invoke/ping`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Origin: 'http://localhost:5173' },
      body: JSON.stringify({ args: [] })
    })
    expect(res.status).toBe(200)
    expect(res.headers.get('access-control-allow-origin')).toBe('http://localhost:5173')
    const json = await res.json()
    expect(json.result).toBe('pong')
  })

  it('POST from disallowed origin still returns data but without CORS header', async () => {
    const res = await fetch(`http://127.0.0.1:${srv.port}/api/invoke/ping`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Origin: 'https://evil.example.com' },
      body: JSON.stringify({ args: [] })
    })
    expect(res.status).toBe(200)
    expect(res.headers.get('access-control-allow-origin')).toBeNull()
  })
})
