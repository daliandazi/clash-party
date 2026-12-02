import net from 'net'
import { afterEach, describe, expect, it } from 'vitest'
import { isPortFree, planPortReassignment } from './portFallback'

const occupied = (busy: number[]) => async (port: number) => !busy.includes(port)

describe('planPortReassignment', () => {
  it('keeps ports that are free', async () => {
    const plan = await planPortReassignment(
      { 'mixed-port': 7890, 'socks-port': 7891, port: 7892 },
      occupied([])
    )
    expect(plan).toEqual([])
  })

  it('moves occupied ports to the next free port without colliding with other configured ports', async () => {
    // 7890-7892 都被占：mixed 不能挪到 7891/7892（它们是自己的其他入站），要跳到 7893
    const plan = await planPortReassignment(
      { 'mixed-port': 7890, 'socks-port': 7891, port: 7892 },
      occupied([7890, 7891, 7892])
    )
    expect(plan).toEqual([
      { field: 'mixed-port', from: 7890, to: 7893 },
      { field: 'socks-port', from: 7891, to: 7894 },
      { field: 'port', from: 7892, to: 7895 }
    ])
  })

  it('ignores disabled inbounds (port 0)', async () => {
    const plan = await planPortReassignment(
      { 'mixed-port': 7890, 'redir-port': 0, 'tproxy-port': 0 },
      occupied([0])
    )
    expect(plan).toEqual([])
  })

  it('fails loudly instead of silently keeping a dead port', async () => {
    await expect(
      planPortReassignment({ 'mixed-port': 7890 }, async () => false, 5)
    ).rejects.toThrow('No free port')
  })
})

describe('isPortFree', () => {
  let server: net.Server | undefined
  afterEach(() => server?.close())

  it('detects a port held by another listener', async () => {
    server = net.createServer()
    const port = await new Promise<number>((resolve) =>
      server!.listen(0, '127.0.0.1', () => resolve((server!.address() as net.AddressInfo).port))
    )
    expect(await isPortFree(port)).toBe(false)
    server.close()
    server = undefined
    await new Promise((r) => setTimeout(r, 20))
    expect(await isPortFree(port)).toBe(true)
  })
})
