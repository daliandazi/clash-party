/**
 * 外部资源页纯逻辑：与旧主窗口 components/resources 一致的排序与过滤规则。
 */

const PROXY_VEHICLE_ORDER: Record<string, number> = { File: 1, Inline: 2, HTTP: 3 }

/** 代理集合排序：File < Inline < HTTP，其余排最后（旧 proxy-provider.tsx）。 */
export function sortProxyProviders<T extends { vehicleType?: string }>(items: T[]): T[] {
  return [...items].sort((a, b) => {
    const aOrder = PROXY_VEHICLE_ORDER[a.vehicleType ?? ''] ?? 4
    const bOrder = PROXY_VEHICLE_ORDER[b.vehicleType ?? ''] ?? 4
    return aOrder - bOrder
  })
}

/** 规则集合排序：File 排最前（旧 rule-provider.tsx）。 */
export function sortRuleProviders<T extends { vehicleType?: string }>(items: T[]): T[] {
  return [...items].sort((a, b) => {
    if (a.vehicleType === 'File' && b.vehicleType !== 'File') return -1
    if (a.vehicleType !== 'File' && b.vehicleType === 'File') return 1
    return 0
  })
}

/** 忽略大小写的子串匹配（与旧 utils/includes.ts 一致）。 */
export function includesIgnoreCase(mainStr: string, subStr: string): boolean {
  return mainStr.toLowerCase().includes(subStr.toLowerCase())
}
