import { describe, expect, it } from 'vitest'
import { orderProxiesForDelayTest, resolveActiveProxyName } from './delay-order'

const names = (list: { name: string }[]): string[] => list.map((p) => p.name)
const nodes = (...list: string[]): { name: string }[] => list.map((name) => ({ name }))

describe('resolveActiveProxyName', () => {
  it('顺着子组的 now 找到实际节点', () => {
    const groupNow = new Map([
      ['节点选择', '自动选择'],
      ['自动选择', 'E-日本1']
    ])
    expect(resolveActiveProxyName('自动选择', groupNow)).toBe('E-日本1')
  })

  it('选中的就是节点时原样返回', () => {
    expect(resolveActiveProxyName('E-日本1', new Map())).toBe('E-日本1')
  })

  it('遇到环时停下，不死循环', () => {
    const groupNow = new Map([
      ['A', 'B'],
      ['B', 'A']
    ])
    expect(['A', 'B']).toContain(resolveActiveProxyName('A', groupNow))
  })

  it('子组没有 now 时停在子组', () => {
    expect(resolveActiveProxyName('自动选择', new Map([['自动选择', undefined]]))).toBe('自动选择')
  })
})

describe('orderProxiesForDelayTest', () => {
  const list = nodes('DIRECT', 'E-香港1', 'E-日本2', '自动选择', 'E-美国1', 'E-日本1', 'S-日本3')

  it('实际节点最先，然后是组选中的子组、同地区节点，其余保持原顺序', () => {
    const groupNow = new Map([['自动选择', 'E-日本1']])
    expect(names(orderProxiesForDelayTest(list, '自动选择', groupNow))).toEqual([
      'E-日本1',
      '自动选择',
      'E-日本2',
      'S-日本3',
      'DIRECT',
      'E-香港1',
      'E-美国1'
    ])
  })

  it('直接选中节点时，该节点最先，再测同地区', () => {
    expect(names(orderProxiesForDelayTest(list, 'E-香港1', new Map()))).toEqual([
      'E-香港1',
      'DIRECT',
      'E-日本2',
      '自动选择',
      'E-美国1',
      'E-日本1',
      'S-日本3'
    ])
  })

  it('选中节点不属于任何地区时只把它提前', () => {
    expect(names(orderProxiesForDelayTest(list, 'DIRECT', new Map()))).toEqual(names(list))
  })

  it('不丢节点也不重复', () => {
    const groupNow = new Map([['自动选择', 'E-日本1']])
    const ordered = orderProxiesForDelayTest(list, '自动选择', groupNow)
    expect([...names(ordered)].sort()).toEqual([...names(list)].sort())
  })

  it('使用自定义地区规则（正则）', () => {
    const regions = [{ id: 'jp', name: 'JP', patterns: ['/^S-/'], enabled: true }]
    expect(names(orderProxiesForDelayTest(list, 'S-日本3', new Map(), regions))).toEqual([
      'S-日本3',
      'DIRECT',
      'E-香港1',
      'E-日本2',
      '自动选择',
      'E-美国1',
      'E-日本1'
    ])
  })
})
