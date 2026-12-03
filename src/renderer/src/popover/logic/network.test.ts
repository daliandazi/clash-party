import { describe, expect, it } from 'vitest'
import { networkTone, qualityLabel } from './network'

describe('networkTone', () => {
  it('未连接永远 off', () => {
    expect(networkTone(86, false)).toBe('off')
    expect(networkTone(0, false)).toBe('off')
  })

  it('超时归为 bad', () => {
    expect(networkTone(0, true)).toBe('bad')
  })

  it('150ms 以内 good，300ms 以内 mid，其余 bad', () => {
    expect(networkTone(80, true)).toBe('good')
    expect(networkTone(200, true)).toBe('mid')
    expect(networkTone(400, true)).toBe('bad')
  })
})

describe('qualityLabel', () => {
  it('超时/无结果为不可用', () => {
    expect(qualityLabel(0)).toBe('不可用')
  })
  it('分档文案', () => {
    expect(qualityLabel(80)).toBe('极佳')
    expect(qualityLabel(120)).toBe('良好')
    expect(qualityLabel(200)).toBe('一般')
    expect(qualityLabel(400)).toBe('较差')
  })
})
