/**
 * `src/main/core/mihomoApi` 的 shim（L1 part B）。
 *
 * 内核 HTTP API 与事件流已迁到 Rust（`src-tauri/src/mihomo_api.rs`），Node 内部的
 * 调用方（manager / process / autoProxySwitch / ssid 等）通过 rust-bridge 走 Rust。
 * 签名与 `src/main/core/mihomoApi.ts` 导出的符号一致。
 */

import { rustInvoke } from './rust-bridge'

type MIHOMO_HTTP_METHOD = 'GET' | 'PATCH' | 'PUT' | 'DELETE' | 'POST'

interface AxiosLike {
  get<T = unknown>(path: string, opts?: Record<string, unknown>): Promise<T>
  patch<T = unknown>(path: string, body?: unknown): Promise<T>
  put<T = unknown>(path: string, body?: unknown): Promise<T>
  delete<T = unknown>(path: string): Promise<T>
  post<T = unknown>(path: string, body?: unknown, opts?: Record<string, unknown>): Promise<T>
}

function axiosLike(): AxiosLike {
  const request = async (
    method: MIHOMO_HTTP_METHOD,
    pathAndQuery: string,
    body?: unknown,
    timeoutMs?: number
  ): Promise<unknown> => {
    return await rustInvoke('mihomo_http', [method, pathAndQuery, body ?? null, timeoutMs ?? null])
  }
  return {
    get: (path, opts) => {
      const params = (opts?.params as Record<string, unknown> | undefined) ?? {}
      const qs = new URLSearchParams()
      for (const [k, v] of Object.entries(params)) {
        qs.append(k, String(v))
      }
      const query = qs.toString()
      return request('GET', query ? `${path}?${query}` : path)
    },
    patch: (path, body) => request('PATCH', path, body),
    put: (path, body) => request('PUT', path, body),
    delete: (path) => request('DELETE', path),
    post: (path, body, opts) => {
      const timeoutMs = typeof opts?.timeout === 'number' ? opts.timeout : undefined
      return request('POST', path, body, timeoutMs)
    }
  }
}

/**
 * 返回一个 axios 风格的客户端。Node 侧仅 manager / process 用 `getAxios` 直接发起
 * `patch('/configs')` / `get('/')` 等内网调用，这里映射到 Rust 的 `mihomo_http`。
 */
export async function getAxios(_force: boolean = false): Promise<AxiosLike> {
  return axiosLike()
}

export async function mihomoVersion(): Promise<IMihomoVersion> {
  return (await rustInvoke('mihomo_version', [])) as IMihomoVersion
}

export async function getMihomoRuntimeConfig(): Promise<Partial<IMihomoConfig>> {
  return (await rustInvoke('get_mihomo_runtime_config', [])) as Partial<IMihomoConfig>
}

export async function patchMihomoConfig(patch: Partial<IMihomoConfig>): Promise<void> {
  await rustInvoke('patch_mihomo_config', [patch])
}

export async function mihomoCloseConnection(id: string): Promise<void> {
  await rustInvoke('mihomo_close_connection', [id])
}

export async function mihomoCloseAllConnections(): Promise<void> {
  await rustInvoke('mihomo_close_all_connections', [])
}

export async function mihomoRules(): Promise<IMihomoRulesInfo> {
  return (await rustInvoke('mihomo_rules', [])) as IMihomoRulesInfo
}

export async function mihomoRulesDisable(rules: Record<string, boolean>): Promise<void> {
  await rustInvoke('mihomo_rules_disable', [rules])
}

export async function mihomoProxies(): Promise<IMihomoProxies> {
  return (await rustInvoke('mihomo_proxies', [])) as IMihomoProxies
}

export async function mihomoGroups(includeHidden = false): Promise<IMihomoMixedGroup[]> {
  return (await rustInvoke('mihomo_groups', [includeHidden])) as IMihomoMixedGroup[]
}

export async function mihomoProxyProviders(): Promise<IMihomoProxyProviders> {
  return (await rustInvoke('mihomo_proxy_providers', [])) as IMihomoProxyProviders
}

export async function mihomoUpdateProxyProviders(name: string): Promise<void> {
  await rustInvoke('mihomo_update_proxy_providers', [name])
}

export async function mihomoRuleProviders(): Promise<IMihomoRuleProviders> {
  return (await rustInvoke('mihomo_rule_providers', [])) as IMihomoRuleProviders
}

export async function mihomoUpdateRuleProviders(name: string): Promise<void> {
  await rustInvoke('mihomo_update_rule_providers', [name])
}

export async function mihomoChangeProxy(group: string, proxy: string): Promise<IMihomoProxy> {
  return (await rustInvoke('mihomo_change_proxy', [group, proxy])) as IMihomoProxy
}

export async function mihomoUnfixedProxy(group: string): Promise<IMihomoProxy> {
  return (await rustInvoke('mihomo_unfixed_proxy', [group])) as IMihomoProxy
}

export async function mihomoUpgradeGeo(): Promise<void> {
  await rustInvoke('mihomo_upgrade_geo', [])
}

export async function mihomoProxyDelay(
  proxy: string,
  url?: string,
  provider?: string
): Promise<IMihomoDelay> {
  return (await rustInvoke('mihomo_proxy_delay', [
    proxy,
    url ?? null,
    provider ?? null
  ])) as IMihomoDelay
}

export async function mihomoGroupDelay(group: string, url?: string): Promise<IMihomoGroupDelay> {
  return (await rustInvoke('mihomo_group_delay', [group, url ?? null])) as IMihomoGroupDelay
}

export async function mihomoUpgrade(): Promise<void> {
  await rustInvoke('mihomo_upgrade', [])
}

export async function mihomoUpgradeUI(): Promise<void> {
  await rustInvoke('mihomo_upgrade_ui', [])
}

export async function mihomoHotReloadConfig(): Promise<void> {
  await rustInvoke('mihomo_hot_reload_config', [])
}

export async function mihomoSmartGroupWeights(groupName: string): Promise<Record<string, number>> {
  return (await rustInvoke('mihomo_smart_group_weights', [groupName])) as Record<string, number>
}

export async function mihomoSmartFlushCache(configName?: string): Promise<void> {
  await rustInvoke('mihomo_smart_flush_cache', [configName ?? null])
}

export async function startMihomoTraffic(): Promise<void> {
  await rustInvoke('start_mihomo_traffic', [])
}

export function stopMihomoTraffic(): void {
  void rustInvoke('stop_mihomo_traffic', [])
}

export async function startMihomoMemory(): Promise<void> {
  await rustInvoke('start_mihomo_memory', [])
}

export function stopMihomoMemory(): void {
  void rustInvoke('stop_mihomo_memory', [])
}

export async function startMihomoLogs(): Promise<void> {
  await rustInvoke('start_mihomo_logs', [])
}

export function stopMihomoLogs(): void {
  void rustInvoke('stop_mihomo_logs', [])
}

export async function startMihomoConnections(): Promise<void> {
  await rustInvoke('start_mihomo_connections', [])
}

export function stopMihomoConnections(): void {
  void rustInvoke('stop_mihomo_connections', [])
}

export async function SysProxyStatus(): Promise<boolean> {
  return (await rustInvoke('sys_proxy_status', [])) as boolean
}

export async function TunStatus(): Promise<boolean> {
  return (await rustInvoke('tun_status', [])) as boolean
}

export function calculateTrayIconStatus(
  sysProxyEnabled: boolean,
  tunEnabled: boolean
): 'white' | 'blue' | 'green' | 'red' {
  if (sysProxyEnabled && tunEnabled) return 'red'
  if (sysProxyEnabled) return 'blue'
  if (tunEnabled) return 'green'
  return 'white'
}

export async function getTrayIconStatus(): Promise<'white' | 'blue' | 'green' | 'red'> {
  const status = (await rustInvoke('get_tray_icon_status', [])) as {
    status: 'white' | 'blue' | 'green' | 'red'
  }
  return status?.status ?? 'white'
}
