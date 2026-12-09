/**
 * 节点列表纯逻辑：订阅信息伪节点过滤、按地区分组、主组选取、测速顺序。
 *
 * 节点来自 `mihomoGroupsCompact`（每组一个 `all: PopoverNode[]`）。
 * 地区匹配复用 `delay-order.ts` 的 `DEFAULT_DELAY_REGIONS` 与 `matchDelayRegion`。
 */

import {
  DEFAULT_DELAY_REGIONS,
  matchDelayRegion,
  orderProxiesForDelayTest
} from '@renderer/utils/delay-order'

/** `mihomoGroupsCompact` 里单个节点的紧凑表示。 */
export interface PopoverNode {
  name: string
  type?: string
  /** > 0 毫秒；0 超时；< 0 未测速（内核里还没有测速记录）。 */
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
  /** 组内已排序的可见节点。 */
  nodes: PopoverNode[]
  /** 可用节点数（尚未测速时为节点总数）。 */
  visibleCount: number
  /** 该地区里被隐藏的超时节点数。 */
  deadCount: number
}

export interface GroupNodesResult {
  /** 按地区配置顺序排列的分组，只包含有可见节点的地区。 */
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
 * 按地区把节点分组并对组内排序。原则是「列表稳定、不吞节点」：
 * - 地区按地区配置顺序，「其他」最后；不因当前选中节点改变顺序；
 * - 组内：有延迟的按延迟升序 → 未测速的保持订阅顺序 → 超时的最后；选中节点不置顶
 *   （只打勾，否则一点就跳到最前，看着像没切换成功）；
 * - 只有「确实测过且超时」(delay === 0) 才隐藏，且全部节点都没有成功结果时一个都不隐藏
 *   （那是网络 / 内核的问题，不是节点的问题）；选中节点永远显示。
 *
 * 延迟约定：> 0 为毫秒，0 为超时，< 0 为未测速。
 */
export function groupNodesByRegion(
  nodes: PopoverNode[],
  regions: IProxyAutoSwitchRegion[],
  selected: string,
  showDead = false
): GroupNodesResult {
  const anyAlive = nodes.some((n) => n.delay > 0)
  const isHidden = (n: PopoverNode): boolean =>
    !showDead && anyAlive && n.delay === 0 && n.name !== selected

  const byRegion = new Map<string, { region: IProxyAutoSwitchRegion; all: PopoverNode[] }>()
  for (const node of nodes) {
    const region = regionOf(node.name, regions)
    const entry = byRegion.get(region.id)
    if (entry) entry.all.push(node)
    else byRegion.set(region.id, { region, all: [node] })
  }

  const configOrder = new Map(regions.map((r, i) => [r.id, i]))
  const rank = (id: string): number => {
    if (id === FALLBACK_REGION.id) return Number.MAX_SAFE_INTEGER
    return configOrder.get(id) ?? Number.MAX_SAFE_INTEGER - 1
  }
  const regionIds = [...byRegion.keys()].sort((a, b) => rank(a) - rank(b))

  // 排序键：有延迟 → 延迟值；未测速 → 排在有延迟之后；超时 → 最后。同键保持原顺序。
  const sortKey = (n: PopoverNode): number => (n.delay > 0 ? n.delay : n.delay < 0 ? 1e9 : 2e9)

  let totalDead = 0
  const groups: RegionGroup[] = []
  for (const id of regionIds) {
    const entry = byRegion.get(id)
    if (!entry) continue
    const visible = entry.all
      .map((n, idx) => ({ n, idx }))
      .filter(({ n }) => !isHidden(n))
      .sort((a, b) => sortKey(a.n) - sortKey(b.n) || a.idx - b.idx)
      .map(({ n }) => n)
    const dead = entry.all.length - visible.length
    totalDead += dead
    if (visible.length === 0) continue
    groups.push({
      region: entry.region.id === FALLBACK_REGION.id ? FALLBACK_REGION : entry.region,
      nodes: visible,
      // 可用数：有成功延迟的；还没测过时显示总数，避免全是 0
      visibleCount: anyAlive ? visible.filter((n) => n.delay > 0).length : visible.length,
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

/** 打开弹窗时自动测速的结果过期时间。 */
export const AUTO_TEST_STALE_MS = 5 * 60 * 1000

/** 内核启动后多久才自动测速：刚启动时 DNS / 出站还没热起来，马上测会误判一批超时。 */
export const AUTO_TEST_WARMUP_SECS = 8

/** 距内核预热完成还要等多少毫秒（0 = 已就绪）。 */
export function autoTestWarmupWait(uptimeSecs: number): number {
  return Math.max(0, AUTO_TEST_WARMUP_SECS - uptimeSecs) * 1000
}

/**
 * 打开弹窗时是否自动测速：还没有任何成功结果（刚启动、内核重启、上次全超时）就测；
 * 否则距上次测速超过 AUTO_TEST_STALE_MS 再测，避免每次打开都跑一遍。
 */
export function shouldAutoTest(hasAlive: boolean, lastTestAt: number, now: number): boolean {
  if (!hasAlive) return true
  return now - lastTestAt >= AUTO_TEST_STALE_MS
}

/**
 * 测速顺序再按地区提前：`regionId` 给出时（用户正在看某个国家），该地区的节点整体排到最前，
 * 两段内部保持原顺序（当前节点优先等规则不变）。
 */
export function prioritizeRegion(
  names: string[],
  regionId: string | undefined,
  regions: IProxyAutoSwitchRegion[] = DEFAULT_DELAY_REGIONS
): string[] {
  if (!regionId || regionId === 'all') return names
  const inRegion = (n: string): boolean => regionOf(n, regions).id === regionId
  return [...names.filter(inRegion), ...names.filter((n) => !inRegion(n))]
}

/** 测速进度：本轮共 `total` 个，`pending` 为还没出结果的。 */
export interface TestProgress {
  pending: Set<string>
  total: number
}

/** 开始一轮测速。 */
export function startProgress(names: string[]): TestProgress {
  return { pending: new Set(names), total: names.length }
}

/** 收到一批结果：从待测里移除；返回新对象（便于 React 更新）。 */
export function applyProgress(p: TestProgress | null, results: string[]): TestProgress | null {
  if (!p || results.length === 0) return p
  const pending = new Set(p.pending)
  for (const n of results) pending.delete(n)
  return { pending, total: p.total }
}

/** 已完成个数。 */
export function progressDone(p: TestProgress): number {
  return p.total - p.pending.size
}
