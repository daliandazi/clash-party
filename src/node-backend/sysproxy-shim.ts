/**
 * `src/main/sys/sysproxy` 的 shim：Node 内部调用系统代理时重定向到 Rust 实现
 * （阶段 4a）。签名与 `src/main/sys/sysproxy.ts` 导出的符号一致。
 */

import { rustInvoke, rustInvokeFireAndForget } from './rust-bridge'

export async function triggerSysProxy(
  enable: boolean,
  options: { helperTimeout?: number; force?: boolean } = {}
): Promise<void> {
  await rustInvoke('trigger_sys_proxy', [
    enable,
    options.force ?? false,
    options.helperTimeout ?? null
  ])
}

export function disableSysProxySync(): void {
  // 与 Electron 语义一致：同步 best-effort；darwin 上由 helper 处理，这里仍发 force 停用。
  rustInvokeFireAndForget('trigger_sys_proxy', [false, true, 750])
}
