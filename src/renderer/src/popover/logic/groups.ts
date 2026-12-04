/**
 * 节点列表纯逻辑：订阅信息伪节点过滤、按地区分组、主组选取、测速顺序。
 *
 * 节点来自 `mihomoGroupsCompact`（每组一个 `all: PopoverNode[]`）。
 * 地区匹配复用 `delay-order.ts` 的 `DEFAULT_DELAY_REGIONS` 与 `matchDelayRegion`。
 */

import { matchDelayRegion, orderProxiesForDelayTest } from '@renderer/utils/delay-order'

/** `mihomoGroupsCompact` 里单个节点的紧凑表示。`delay === 0` 表示超时/未测。 */
export interface PopoverNode {
  name: string
  type?: string
  /** 0 表示超时或尚无结果。 */
  delay: number
  alive?: boolean
  /** 组节点才有 now（指向它当前选中的子节点）。 */
  now?: string
}

/** 紧凑组的表示。 */
export interface PopoverGroup {
  name: string
  type?: string
  now?: string
  hidden?: boolean
  testUrl?: string
  all: PopoverNode[]
}

/** 分组结果里的单个地区分组。 */
export interface RegionGroup {
  region: IProxyAutoSwitchRegion
  /** 组内已排序的可见节点（超时节点被隐藏，除非是当前选中项）。 */
  nodes: PopoverNode[]
  /** 可见（可用）节点数。 */
  visibleCount: number
  /** 该地区里被隐藏的超时节点数。 */
  deadCount: number
}

export interface GroupNodesResult {
  /** 按「当前地区优先、其余按传入顺序」排序的分组，只包含有可见节点的地区。 */
  groups: RegionGroup[]
  /** 所有地区里被隐藏的超时节点总数。 */
  totalDead: number
}

/** 无地区匹配时的兜底地区。 */
const FALLBACK_REGION: IProxyAutoSwitchRegion = {
  id: 'other',
  name: '其他',
  patterns: [],
  enabled: true
}

function regionOf(name: string, regions: IProxyAutoSwitchRegion[]): IProxyAutoSwitchRegion {
  return matchDelayRegion(name, regions) ?? FALLBACK_REGION
}

/** 订阅信息伪节点：名字带流量/到期/更新时间等字样，或只是 📊/📅/ℹ️ 标记。 */
export function isSubscriptionInfoNode(name: string): boolean {
  if (/剩余|到期|拉取于|不优化/.test(name)) return true
  if (name.includes('📊') || name.includes('📅') || name.includes('ℹ️')) return true
  return false
}

/** 过滤掉订阅信息伪节点。 */
export function filterRealNodes(nodes: PopoverNode[]): PopoverNode[] {
  return nodes.filter((n) => !isSubscriptionInfoNode(n.name))
}

/** 组节点（URLTest/Selector/Fallback/LoadBalance）本身不是可切换的代理节点。 */
export function isGroupNode(node: PopoverNode): boolean {
  return node.now !== undefined
}

/** 展示用列表：去掉订阅信息伪节点与子组节点，只留可切换的代理节点。 */
export function filterProxyNodes(nodes: PopoverNode[]): PopoverNode[] {
  return nodes.filter((n) => !isSubscriptionInfoNode(n.name) && !isGroupNode(n))
}

/**
 * 按地区把节点分组并对组内排序：
 * - 选中节点所在地区排最前，其余按地区配置顺序，「其他」最后；
 * - 组内按延迟升序（超时排最后），选中节点置顶；
 * - 超时节点被隐藏并计数（选中节点例外，始终显示）。
 */
export function groupNodesByRegion(
  nodes: PopoverNode[],
  regions: IProxyAutoSwitchRegion[],
  selected: string
): GroupNodesResult {
  const buckets = new Map<string, RegionGroup>()

  const regionFor = (name: string): IProxyAutoSwitchRegion => regionOf(name, regions)

  // 先确定选中节点的地区，用于把该地区排到最前。
  const selectedRegion = nodes.some((n) => n.name === selected) ? regionFor(selected).id : undefined

  const orderedRegionIds: string[] = []
  const byRegion = new Map<string, PopoverNode[]>()
  for (const node of nodes) {
    const region = regionFor(node.name)
    const arr = byRegion.get(region.id)
    if (arr) {
      arr.push(node)
    } else {
      byRegion.set(region.id, [node])
      // 选中地区置顶；其余按首次出现顺序（保持地区列表顺序时再稳定排序）。
      if (region.id === selectedRegion) {
        orderedRegionIds.unshift(region.id)
      } else {
        orderedRegionIds.push(region.id)
      }
    }
    buckets.set(
      region.id,
      buckets.get(region.id) ?? {
        region: region.id === FALLBACK_REGION.id ? FALLBACK_REGION : region,
        nodes: [],
        visibleCount: 0,
        deadCount: 0
      }
    )
  }

  let totalDead = 0
  const groups: RegionGroup[] = []

  // 地区顺序：当前节点的地区 → 按地区配置顺序 → 「其他」永远最后
  const configOrder = new Map(regions.map((r, i) => [r.id, i]))
  const rank = (id: string): number => {
    if (id === selectedRegion) return -1
    if (id === FALLBACK_REGION.id) return Number.MAX_SAFE_INTEGER
    return configOrder.get(id) ?? Number.MAX_SAFE_INTEGER - 1
  }
  orderedRegionIds.sort((a, b) => rank(a) - rank(b))

  for (const regionId of orderedRegionIds) {
    const bucket = buckets.get(regionId)
    const all = byRegion.get(regionId)
    if (!bucket || !all) continue

    // 可见 = 有延迟结果，或是当前选中项（即使超时也保留以显示勾选态）。
    const visible = all.filter((n) => n.delay > 0 || n.name === selected)
    // 组内按延迟升序，超时（0）排最后。
    visible.sort((a, b) => {
      const da = a.delay > 0 ? a.delay : Number.MAX_SAFE_INTEGER
      const db = b.delay > 0 ? b.delay : Number.MAX_SAFE_INTEGER
      return da - db
    })

    // 选中节点置顶。
    const selectedIdx = visible.findIndex((n) => n.name === selected)
    if (selectedIdx > 0) {
      visible.unshift(visible.splice(selectedIdx, 1)[0])
    }

    const dead = all.length - visible.length
    totalDead += dead
    if (visible.length === 0) continue

    groups.push({
      region: bucket.region,
      nodes: visible,
      visibleCount: visible.length,
      deadCount: dead
    })
  }

  return { groups, totalDead }
}

/**
 * 主组：优先取名为「节点选择」的 Selector 组，其次第一个 Selector 组，兜底 GLOBAL。
 */
export function primaryGroup(groups: PopoverGroup[]): PopoverGroup | undefined {
  const selectors = groups.filter((g) => g.type === 'Selector')
  if (selectors.length === 0) {
    return groups.find((g) => g.name === 'GLOBAL') ?? groups[0]
  }
  return selectors.find((g) => g.name === '节点选择') ?? selectors[0]
}

/**
 * 测速顺序：当前节点、同地区、其余（复用 delay-order 的顺序逻辑）。
 * 这里只需按名字排序，紧凑节点只有 `name`。
 */
export function orderNodesForDelayTest(
  nodes: PopoverNode[],
  groupNowName: string | undefined,
  groupNow: Map<string, string | undefined>
): string[] {
  const ordered = orderProxiesForDelayTest(nodes, groupNowName, groupNow)
  return ordered.map((n) => n.name)
}
