import { describe, expect, it } from 'vitest'
import { buildTrendChart } from './traffic'

describe('buildTrendChart', () => {
  it('空数据返回空路径', () => {
    expect(buildTrendChart([], 336, 120)).toEqual({
      upPath: '',
      downPath: '',
      upAreaPath: '',
      downAreaPath: '',
      max: 0
    })
  })

  it('单点生成单点路径且最大值为上下行中的较大者', () => {
    const chart = buildTrendChart([{ timestamp: 0, upload: 100, download: 200 }], 336, 120)
    expect(chart.max).toBe(200)
    expect(chart.upPath.startsWith('M')).toBe(true)
    expect(chart.downPath.startsWith('M')).toBe(true)
    expect(chart.upAreaPath.endsWith('Z')).toBe(true)
  })

  it('多点生成 L 连接的折线并按数据范围缩放', () => {
    const chart = buildTrendChart(
      [
        { timestamp: 0, upload: 0, download: 0 },
        { timestamp: 1, upload: 100, download: 50 }
      ],
      100,
      100
    )
    expect(chart.max).toBe(100)
    expect(chart.upPath).toContain('L')
    expect(chart.downPath).toContain('L')
  })
})
