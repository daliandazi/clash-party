import { describe, expect, it } from 'vitest'
import { includesIgnoreCase, sortProxyProviders, sortRuleProviders } from './providers'

describe('sortProxyProviders', () => {
  it('按 File / Inline / HTTP 排序，未知类型排最后', () => {
    const result = sortProxyProviders([
      { vehicleType: 'HTTP' },
      { vehicleType: 'Unknown' },
      { vehicleType: 'File' },
      { vehicleType: 'Inline' }
    ])
    expect(result.map((p) => p.vehicleType)).toEqual(['File', 'Inline', 'HTTP', 'Unknown'])
  })
})

describe('sortRuleProviders', () => {
  it('File 排最前，其余保持相对顺序', () => {
    const result = sortRuleProviders([
      { vehicleType: 'HTTP' },
      { vehicleType: 'File' },
      { vehicleType: 'Inline' }
    ])
    expect(result.map((p) => p.vehicleType)).toEqual(['File', 'HTTP', 'Inline'])
  })
})

describe('includesIgnoreCase', () => {
  it('忽略大小写匹配', () => {
    expect(includesIgnoreCase('DOMAIN-SUFFIX', 'domain')).toBe(true)
    expect(includesIgnoreCase('DOMAIN-SUFFIX', 'xyz')).toBe(false)
  })
})
