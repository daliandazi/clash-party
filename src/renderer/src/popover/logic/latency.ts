/**
 * 网络页延迟目标纯逻辑：默认目标 + 自定义目标归一化。
 *
 * 与旧主窗口 pages/network.tsx 的逻辑一致：
 * - 用户配置里存的是 appConfig.networkLatencyTargets（INetworkLatencyTarget[]，去掉了默认项）。
 * - 展示时把三个默认目标和自定义目标合并；URL 缺协议时自动补 https://。
 */

export interface LatencyTarget {
  name: string
  url: string
  custom: boolean
}

export const DEFAULT_LATENCY_TARGETS: { name: string; url: string }[] = [
  { name: 'Google', url: 'https://www.google.com/generate_204' },
  { name: 'Cloudflare', url: 'https://www.cloudflare.com/cdn-cgi/trace' },
  { name: 'GitHub', url: 'https://github.com/' }
]

/** 仅接受 http/https URL，缺协议时按 https 补全；非法输入返回 null。 */
export function normalizeLatencyUrl(value: string): string | null {
  const trimmed = value.trim()
  if (!trimmed) return null

  const urlText = /^[a-z][a-z\d+\-.]*:\/\//i.test(trimmed) ? trimmed : `https://${trimmed}`
  try {
    const url = new URL(urlText)
    if (url.protocol !== 'http:' && url.protocol !== 'https:') return null
    return url.toString()
  } catch {
    return null
  }
}

export function latencyTargetName(url: string): string {
  try {
    return new URL(url).hostname || url
  } catch {
    return url
  }
}

/** 把用户配置（可能是旧的字符串数组或对象数组）归一成去掉默认项后的 INetworkLatencyTarget[]。 */
export function normalizeLatencyTargets(
  values: Array<string | Partial<INetworkLatencyTarget>> = []
): INetworkLatencyTarget[] {
  const result: INetworkLatencyTarget[] = []
  const seen = new Set<string>()
  for (const value of values) {
    if (typeof value === 'string') {
      const url = normalizeLatencyUrl(value)
      if (!url || seen.has(url)) continue
      seen.add(url)
      result.push({ name: latencyTargetName(url), url })
      continue
    }
    const url = normalizeLatencyUrl(value.url ?? '')
    if (!url || seen.has(url)) continue
    seen.add(url)
    result.push({ name: value.name?.trim() || latencyTargetName(url), url })
  }
  return result
}

/** 展示用列表：默认目标在前，自定义目标在后（自动去重，避免与默认项重复）。 */
export function mergeLatencyTargets(
  custom: Array<string | Partial<INetworkLatencyTarget>> = []
): LatencyTarget[] {
  const customTargets = normalizeLatencyTargets(custom)
  const defaultUrls = new Set(DEFAULT_LATENCY_TARGETS.map((target) => target.url))
  return [
    ...DEFAULT_LATENCY_TARGETS.map((target) => ({ ...target, custom: false })),
    ...customTargets
      .filter((target) => !defaultUrls.has(target.url))
      .map((target) => ({ ...target, custom: true }))
  ]
}

/** 供用户新增/删除时写回 appConfig：只保留非默认目标。 */
export function toCustomLatencyTargets(
  targets: LatencyTarget[],
  removedUrl?: string
): INetworkLatencyTarget[] {
  const defaultUrls = new Set(DEFAULT_LATENCY_TARGETS.map((target) => target.url))
  return targets
    .filter((target) => target.custom && target.url !== removedUrl)
    .filter((target) => !defaultUrls.has(target.url))
    .map(({ name, url }) => ({ name, url }))
}
