/**
 * Rust → node-backend 反向通道客户端（阶段 4）。
 *
 * Rust 在 127.0.0.1 上起了一个只接受本机连接、带随机 token 的 HTTP 服务（端口/token
 * 经环境变量传入）。Node 内部调用 `triggerSysProxy` 等系统状态操作时，esbuild 会把这些
 * 模块重定向到走这里的 shim（`sysproxy-shim.ts` / `server-shim.ts`），保证同一时刻只有
 * Rust 一份实现在改系统状态。
 */

interface RustBridgeResponse {
  result?: unknown
  invokeError?: string
}

function envPort(): number | null {
  const v = process.env.RUST_BRIDGE_PORT
  if (!v) return null
  const p = parseInt(v, 10)
  return Number.isFinite(p) ? p : null
}

/**
 * 调用 Rust 侧命令 `POST /invoke/{command}`，header `X-Bridge-Token` 带 token。
 * 返回命令结果；Rust 侧返回 `{invokeError}` 时抛错（与 node 的 invoke 语义一致）。
 */
export async function rustInvoke(command: string, args: unknown[] = []): Promise<unknown> {
  const port = envPort()
  const token = process.env.RUST_BRIDGE_TOKEN || ''
  if (port === null) {
    throw new Error('RUST_BRIDGE_PORT not set')
  }

  const url = `http://127.0.0.1:${port}/invoke/${encodeURIComponent(command)}`
  const response = await fetch(url, {
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      'X-Bridge-Token': token
    },
    body: JSON.stringify(args)
  })

  if (!response.ok) {
    throw new Error(`rust bridge HTTP ${response.status}: ${response.statusText}`)
  }

  const json = (await response.json()) as RustBridgeResponse

  if (json.invokeError !== undefined) {
    throw new Error(json.invokeError)
  }

  return json.result
}

/**
 * 不等待结果地调用（用于 `disableSysProxySync` 这类 best-effort 同步语义）。
 */
export function rustInvokeFireAndForget(command: string, args: unknown[] = []): void {
  rustInvoke(command, args).catch(() => {
    // best-effort，同步语义下忽略失败
  })
}
