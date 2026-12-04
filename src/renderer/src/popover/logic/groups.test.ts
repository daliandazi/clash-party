import { describe, expect, it } from 'vitest'
import { DEFAULT_DELAY_REGIONS } from '@renderer/utils/delay-order'
import {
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

  it('按地区分组、组内按延迟升序、选中置顶、超时隐藏并计数', () => {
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

    // 选中 E-日本2 在「日本」地区，该地区置顶
    expect(groups[0].region.id).toBe('jp')

    const jp = groups[0]
    // 组内：E-日本2 置顶，其余按延迟升序，超时的 S-日本6 被隐藏
    expect(jp.nodes.map((n) => n.name)).toEqual(['E-日本2', 'E-日本1', 'S-日本5'])
    expect(jp.visibleCount).toBe(3)
    expect(jp.deadCount).toBe(1)

    const hk = groups.find((g) => g.region.id === 'hk')
    if (!hk) throw new Error('hk group missing')
    expect(hk.nodes.map((n) => n.name)).toEqual(['E-香港1', 'E-香港2'])
    expect(hk.deadCount).toBe(1)

    const other = groups.find((g) => g.region.id === 'other')
    if (!other) throw new Error('other group missing')
    expect(other.nodes.map((n) => n.name)).toEqual(['E-英国1'])

    expect(totalDead).toBe(2)
  })

  it('选中超时节点时仍显示它（置顶）', () => {
    const nodes = [node('E-日本1', 0), node('E-日本2', 100)]
    const { groups } = groupNodesByRegion(nodes, regions, 'E-日本1')
    const jp = groups[0]
    expect(jp.nodes.map((n) => n.name)).toEqual(['E-日本1', 'E-日本2'])
    expect(jp.visibleCount).toBe(2)
    expect(jp.deadCount).toBe(0)
  })

  it('空分组不返回', () => {
    const nodes = [node('E-日本1', 0)]
    const { groups } = groupNodesByRegion(nodes, regions, 'E-香港1')
    // 选中项不存在于节点里，日本地区只有一个超时节点 → 被隐藏，无可见分组
    expect(groups.length).toBe(0)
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

  it('当前地区最前，其余按配置顺序，其他最后（与节点出现顺序无关）', () => {
    const nodes = [n('E-英国1', 80), n('E-美国1', 90), n('E-香港1', 70), n('E-日本1', 60)]
    const { groups } = groupNodesByRegion(nodes, regions, 'E-日本1')
    expect(groups.map((g) => g.region.id)).toEqual(['jp', 'hk', 'us', 'other'])
  })
})
