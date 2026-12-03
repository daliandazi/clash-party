/**
 * 组测速的顺序：先测实际在用的节点，再测同地区的节点，最后测其余节点。
 *
 * 组的 `now` 可能指向另一个组（例如「节点选择」选中的是「自动选择」），
 * 要顺着 `now` 找到最终的节点；地区按节点名匹配自动切换里配置的地区规则。
 */

export const DEFAULT_DELAY_REGIONS: IProxyAutoSwitchRegion[] = [
  { id: 'us', name: '美国', patterns: ['US', '美国', 'United States'], enabled: true },
  { id: 'jp', name: '日本', patterns: ['JP', '日本', 'Japan'], enabled: true },
  { id: 'sg', name: '新加坡', patterns: ['SG', '新加坡', 'Singapore'], enabled: true },
  { id: 'hk', name: '香港', patterns: ['HK', '香港', 'Hong Kong'], enabled: true }
]

const MAX_NOW_DEPTH = 10

/** 与自动切换的 compilePattern 一致：`/re/flags` 按正则，否则按不区分大小写的字面量。 */
function compilePattern(pattern: string): RegExp | undefined {
  if (pattern.startsWith('/') && pattern.lastIndexOf('/') > 0) {
    const lastSlash = pattern.lastIndexOf('/')
    try {
      return new RegExp(pattern.slice(1, lastSlash), pattern.slice(lastSlash + 1) || 'i')
    } catch {
      return undefined
    }
  }
  return new RegExp(pattern.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'i')
}

export function matchDelayRegion(
  name: string,
  regions: IProxyAutoSwitchRegion[]
): IProxyAutoSwitchRegion | undefined {
  for (const region of regions) {
    if (!region.enabled) continue
    if (region.patterns.some((pattern) => compilePattern(pattern)?.test(name))) return region
  }
  return undefined
}

/** 顺着 `now` 找到最终节点名；遇到环或找不到组时停在当前名字。 */
export function resolveActiveProxyName(
  now: string | undefined,
  groupNow: Map<string, string | undefined>
): string | undefined {
  let current = now
  const seen = new Set<string>()
  for (let i = 0; i < MAX_NOW_DEPTH && current; i++) {
    if (seen.has(current) || !groupNow.has(current)) break
    seen.add(current)
    const next = groupNow.get(current)
    if (!next) break
    current = next
  }
  return current
}

export function orderProxiesForDelayTest<T extends { name: string }>(
  proxies: T[],
  groupNowName: string | undefined,
  groupNow: Map<string, string | undefined>,
  regions: IProxyAutoSwitchRegion[] = DEFAULT_DELAY_REGIONS
): T[] {
  const activeName = resolveActiveProxyName(groupNowName, groupNow)
  const region = activeName ? matchDelayRegion(activeName, regions) : undefined

  const first: T[] = []
  const sameRegion: T[] = []
  const rest: T[] = []
  for (const proxy of proxies) {
    if (proxy.name === activeName) {
      first.unshift(proxy)
    } else if (proxy.name === groupNowName) {
      // 组直接选中的那一项（可能是子组）紧跟在实际节点后面
      first.push(proxy)
    } else if (region && matchDelayRegion(proxy.name, regions)?.id === region.id) {
      sameRegion.push(proxy)
    } else {
      rest.push(proxy)
    }
  }
  return [...first, ...sameRegion, ...rest]
}
