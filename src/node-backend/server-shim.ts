/**
 * `src/main/resolve/server`（PAC 部分）的 shim：PAC 服务已迁到 Rust（阶段 4a）。
 * 签名与 `src/main/resolve/server.ts` 导出的符号一致。
 */

import net from 'net'
import { rustInvoke } from './rust-bridge'

// PAC 由 Rust 持有，Node 侧不再暴露实际端口。
export let pacPort = 0

export function findAvailablePort(startPort: number): Promise<number> {
  return new Promise((resolve, reject) => {
    const server = net.createServer()
    server.on('error', (err) => {
      if (startPort <= 65535) {
        resolve(findAvailablePort(startPort + 1))
      } else {
        reject(err)
      }
    })
    server.on('listening', () => {
      server.close(() => {
        resolve(startPort)
      })
    })
    server.listen(startPort, '127.0.0.1')
  })
}

export async function startPacServer(): Promise<void> {
  await rustInvoke('start_pac_server', [])
}

export async function stopPacServer(): Promise<void> {
  await rustInvoke('stop_pac_server', [])
}
