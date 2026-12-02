import net from 'net'

// 内核入站端口在 mihomo.yaml 中的字段。0 表示该入站关闭，不参与检查。
export const CORE_PORT_FIELDS = [
  'mixed-port',
  'socks-port',
  'port',
  'redir-port',
  'tproxy-port'
] as const

export type CorePortField = (typeof CORE_PORT_FIELDS)[number]
export type CorePorts = Partial<Record<CorePortField, number>>

export interface PortReassignment {
  field: CorePortField
  from: number
  to: number
}

// 端口能否在 host 上绑定。只在 127.0.0.1 上探测：mihomo 绑 0.0.0.0 时，
// 只要 127.0.0.1 上有人监听就一定冲突，反之则基本可用。
export function isPortFree(port: number, host = '127.0.0.1'): Promise<boolean> {
  return new Promise((resolve) => {
    const server = net.createServer()
    server.once('error', () => resolve(false))
    server.once('listening', () => server.close(() => resolve(true)))
    server.listen(port, host)
  })
}

// 为被占用的端口挑选替代端口：从原端口 +1 起找第一个可用且未被本次分配占用的端口。
// 返回需要改动的字段；全部可用时返回空数组。
export async function planPortReassignment(
  ports: CorePorts,
  isFree: (port: number) => Promise<boolean> = isPortFree,
  maxProbe = 200
): Promise<PortReassignment[]> {
  const taken = new Set<number>()
  for (const field of CORE_PORT_FIELDS) {
    const port = ports[field]
    if (port) taken.add(port)
  }

  const changes: PortReassignment[] = []
  for (const field of CORE_PORT_FIELDS) {
    const port = ports[field]
    if (!port || (await isFree(port))) continue

    let candidate = port
    let found: number | undefined
    for (let i = 0; i < maxProbe && candidate < 65535; i++) {
      candidate++
      if (taken.has(candidate)) continue
      if (await isFree(candidate)) {
        found = candidate
        break
      }
    }
    if (found === undefined) {
      throw new Error(`No free port found near ${port} for ${field}`)
    }
    taken.add(found)
    changes.push({ field, from: port, to: found })
  }
  return changes
}
