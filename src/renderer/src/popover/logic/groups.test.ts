import { describe, expect, it } from 'vitest'
import { DEFAULT_DELAY_REGIONS } from '@renderer/utils/delay-order'
import {
  AUTO_TEST_STALE_MS,
  applyProgress,
  progressDone,
  startProgress,
  prioritizeRegion,
  shouldAutoTest,
  autoTestWarmupWait,
  filterRealNodes,
  filterProxyNodes,
  groupNodesByRegion,
  isGroupNode,
  isSubscriptionInfoNode,
  primaryGroup
} from './groups'
import type { PopoverGroup, PopoverNode } from './groups'

const node = (name: string, delay: number): PopoverNode => ({ name, delay })

describe('isSubscriptionInfoNode', () => {
  it('识别流量/到期/更新/优化信息伪节点', () => {
    expect(isSubscriptionInfoNode('剩余流量 296.6G')).toBe(true)
    expect(isSubscriptionInfoNode('订阅到期时间')).toBe(true)
    expect(isSubscriptionInfoNode('拉取于 12:00')).toBe(true)
    expect(isSubscriptionInfoNode('E组为不优化')).toBe(true)
  })
  it('识别旗标信息', () => {
    expect(isSubscriptionInfoNode('📊 流量信息')).toBe(true)
    expect(isSubscriptionInfoNode('📅 到期')).toBe(true)
    expect(isSubscriptionInfoNode('ℹ️ 信息')).toBe(true)
  })
  it('放行真实节点', () => {
    expect(isSubscriptionInfoNode('E-日本1')).toBe(false)
    expect(isSubscriptionInfoNode('DIRECT')).toBe(false)
  })
})

describe('filterRealNodes', () => {
  it('过滤伪节点保留真实节点', () => {
    const nodes = [
      node('E-日本1', 80),
      node('剩余流量', 0),
      node('📊 信息', 0),
      node('E-香港1', 120)
    ]
    expect(filterRealNodes(nodes).map((n) => n.name)).toEqual(['E-日本1', 'E-香港1'])
  })
})

describe('isGroupNode / filterProxyNodes', () => {
  it('识别子组节点并过滤', () => {
    const sub: PopoverNode = { name: '自动选择', type: 'URLTest', now: 'E-日本1', delay: 0 }
    expect(isGroupNode(sub)).toBe(true)
    expect(isGroupNode(node('E-日本1', 80))).toBe(false)

    const nodes = [node('E-日本1', 80), sub, node('剩余流量', 0)]
    expect(filterProxyNodes(nodes).map((n) => n.name)).toEqual(['E-日本1'])
  })
})

describe('groupNodesByRegion', () => {
  const regions = DEFAULT_DELAY_REGIONS

  it('组内按延迟升序、超时隐藏并计数，选中节点不置顶', () => {
    const nodes = [
      node('E-香港1', 141),
      node('E-香港2', 172),
      node('E-香港3', 0),
      node('E-日本1', 86),
      node('E-日本2', 111),
      node('S-日本5', 240),
      node('S-日本6', 0),
      node('E-英国1', 214) // 未匹配地区 → 其他
    ]
    const { groups, totalDead } = groupNodesByRegion(nodes, regions, 'E-日本2')

    const jp = groups.find((g) => g.region.id === 'jp')
    if (!jp) throw new Error('jp group missing')
    // 选中的 E-日本2 留在按延迟排序的位置，不跳到最前
    expect(jp.nodes.map((n) => n.name)).toEqual(['E-日本1', 'E-日本2', 'S-日本5'])
    expect(jp.visibleCount).toBe(3)
    expect(jp.deadCount).toBe(1)

    const hk = groups.find((g) => g.region.id === 'hk')
    if (!hk) throw new Error('hk group missing')
    expect(hk.nodes.map((n) => n.name)).toEqual(['E-香港1', 'E-香港2'])

    expect(groups[groups.length - 1].region.id).toBe('other')
    expect(totalDead).toBe(2)
  })

  it('切换选中节点不改变列表顺序', () => {
    const nodes = [node('E-日本1', 86), node('E-日本2', 111), node('E-美国1', 200)]
    const a = groupNodesByRegion(nodes, regions, 'E-日本1')
    const b = groupNodesByRegion(nodes, regions, 'E-美国1')
    const names = (r: typeof a): string[] => r.groups.flatMap((g) => g.nodes.map((n) => n.name))
    expect(names(b)).toEqual(names(a))
    expect(b.groups.map((g) => g.region.id)).toEqual(a.groups.map((g) => g.region.id))
  })

  it('选中的超时节点仍显示', () => {
    const nodes = [node('E-日本1', 0), node('E-日本2', 100)]
    const { groups } = groupNodesByRegion(nodes, regions, 'E-日本1')
    expect(groups[0].nodes.map((n) => n.name)).toEqual(['E-日本2', 'E-日本1'])
  })

  it('全部超时（网络/内核问题）时一个都不隐藏', () => {
    const nodes = [node('E-日本1', 0), node('E-日本2', 0), node('E-美国1', 0)]
    const { groups, totalDead } = groupNodesByRegion(nodes, regions, '')
    expect(totalDead).toBe(0)
    expect(groups.flatMap((g) => g.nodes).length).toBe(3)
  })

  it('未测速的节点显示且排在有延迟的之后、超时之前，保持订阅顺序', () => {
    const nodes = [
      node('E-日本3', -1),
      node('E-日本1', 0),
      node('E-日本4', -1),
      node('E-日本2', 120)
    ]
    const { groups } = groupNodesByRegion(nodes, regions, 'E-日本1')
    expect(groups[0].nodes.map((n) => n.name)).toEqual(['E-日本2', 'E-日本3', 'E-日本4', 'E-日本1'])
  })

  it('展开超时节点时全部显示', () => {
    const nodes = [node('E-日本1', 0), node('E-日本2', 100)]
    const { groups, totalDead } = groupNodesByRegion(nodes, regions, '', true)
    expect(totalDead).toBe(0)
    expect(groups[0].nodes.map((n) => n.name)).toEqual(['E-日本2', 'E-日本1'])
  })

  it('还没有任何测速结果时，可用数显示节点总数', () => {
    const nodes = [node('E-日本1', -1), node('E-日本2', -1)]
    const { groups } = groupNodesByRegion(nodes, regions, '')
    expect(groups[0].visibleCount).toBe(2)
  })
})

describe('primaryGroup', () => {
  const g = (name: string, type?: string, now?: string): PopoverGroup => ({
    name,
    type,
    now,
    all: []
  })

  it('优先「节点选择」Selector，其次第一个 Selector', () => {
    const groups = [
      g('自动选择', 'URLTest'),
      g('GLOBAL', 'Selector', 'E-香港1'),
      g('节点选择', 'Selector', 'E-日本1')
    ]
    expect(primaryGroup(groups)?.name).toBe('节点选择')
  })

  it('无「节点选择」时取第一个 Selector', () => {
    const groups = [g('自动选择', 'URLTest'), g('GLOBAL', 'Selector', 'E-香港1')]
    expect(primaryGroup(groups)?.name).toBe('GLOBAL')
  })

  it('无 Selector 时兜底 GLOBAL，再兜底第一组', () => {
    expect(primaryGroup([g('GLOBAL', 'URLTest')])?.name).toBe('GLOBAL')
    expect(primaryGroup([g('X', 'URLTest')])?.name).toBe('X')
  })
})

describe('地区排序', () => {
  const regions = [
    { id: 'hk', name: '香港', patterns: ['香港'], enabled: true },
    { id: 'jp', name: '日本', patterns: ['日本'], enabled: true },
    { id: 'us', name: '美国', patterns: ['美国'], enabled: true }
  ]
  const n = (name: string, delay: number): PopoverNode => ({
    name,
    type: 'Shadowsocks',
    delay,
    alive: delay > 0
  })

  it('地区按配置顺序，其他最后，与选中节点和出现顺序无关', () => {
    const nodes = [n('E-英国1', 80), n('E-美国1', 90), n('E-香港1', 70), n('E-日本1', 60)]
    const { groups } = groupNodesByRegion(nodes, regions, 'E-日本1')
    expect(groups.map((g) => g.region.id)).toEqual(['hk', 'jp', 'us', 'other'])
  })
})

describe('shouldAutoTest', () => {
  it('没有任何可用结果时立即测速', () => {
    expect(shouldAutoTest(false, Date.now(), Date.now())).toBe(true)
  })
  it('有结果时，过期才测', () => {
    const now = 10 * AUTO_TEST_STALE_MS
    expect(shouldAutoTest(true, now - 1000, now)).toBe(false)
    expect(shouldAutoTest(true, now - AUTO_TEST_STALE_MS, now)).toBe(true)
    // 本次运行还没测过（lastTestAt = 0）
    expect(shouldAutoTest(true, 0, now)).toBe(true)
  })
})

describe('prioritizeRegion', () => {
  it('选中地区的节点排最前，两段内保持原顺序', () => {
    const names = ['E-日本1', 'E-香港1', 'E-美国1', 'E-美国2', 'E-日本2']
    expect(prioritizeRegion(names, 'us')).toEqual([
      'E-美国1',
      'E-美国2',
      'E-日本1',
      'E-香港1',
      'E-日本2'
    ])
  })
  it('全部 / 未指定时不变', () => {
    const names = ['E-日本1', 'E-美国1']
    expect(prioritizeRegion(names, 'all')).toEqual(names)
    expect(prioritizeRegion(names, undefined)).toEqual(names)
  })
})

describe('测速进度', () => {
  it('每出一个结果完成数 +1，未出结果的仍在待测里', () => {
    let p = startProgress(['a', 'b', 'c'])
    expect(progressDone(p)).toBe(0)
    p = applyProgress(p, ['b']) ?? p
    expect(progressDone(p)).toBe(1)
    expect(p.pending.has('a')).toBe(true)
    expect(p.pending.has('b')).toBe(false)
    p = applyProgress(p, ['a', 'c', 'x']) ?? p
    expect(progressDone(p)).toBe(3)
  })
  it('没有进行中的测速时忽略结果', () => {
    expect(applyProgress(null, ['a'])).toBeNull()
  })
})

describe('autoTestWarmupWait', () => {
  it('内核刚启动时等到预热完成', () => {
    expect(autoTestWarmupWait(0)).toBe(8000)
    expect(autoTestWarmupWait(5)).toBe(3000)
  })
  it('已运行足够久就不等', () => {
    expect(autoTestWarmupWait(8)).toBe(0)
    expect(autoTestWarmupWait(3600)).toBe(0)
  })
})
