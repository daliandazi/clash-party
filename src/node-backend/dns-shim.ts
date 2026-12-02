/**
 * `src/main/core/dns` 的 shim（L2 part B：DNS）。
 *
 * `getDefaultDevice` / `setPublicDNS` / `recoverDNS` 已迁到 Rust（`src-tauri/src/dns.rs`）。
 * Node 内部对这些符号的调用经 rust-bridge 走 Rust。
 */

import { rustInvoke } from './rust-bridge'

export async function getDefaultDevice(): Promise<string> {
  return (await rustInvoke('get_default_device', [])) as string
}

export async function setPublicDNS(): Promise<void> {
  await rustInvoke('set_public_dns', [])
}

export interface DNSOperationOptions {
  force?: boolean
  timeout?: number
}

export async function recoverDNS(options: DNSOperationOptions = {}): Promise<void> {
  await rustInvoke('recover_dns', [options.force ?? false, options.timeout ?? null])
}
