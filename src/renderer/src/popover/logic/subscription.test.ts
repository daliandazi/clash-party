import { describe, expect, it } from 'vitest'
import { subscriptionSummary, subscriptionTone } from './subscription'

const GB = 1024 * 1024 * 1024

describe('subscriptionTone', () => {
  it('快到期或流量快用完 → bad（红）', () => {
    expect(subscriptionTone(0.9, 3)).toBe('bad')
    expect(subscriptionTone(0.05, 30)).toBe('bad')
  })
  it('接近阈值 → mid（橙）', () => {
    expect(subscriptionTone(0.9, 14)).toBe('mid')
    expect(subscriptionTone(0.15, 30)).toBe('mid')
  })
  it('充裕 → good', () => {
    expect(subscriptionTone(0.5, 30)).toBe('good')
  })
})

describe('subscriptionSummary', () => {
  // 固定「现在」为 2026-01-10 00:00:00 UTC（ms）
  const now = 1768003200000

  it('计算剩余/总量/天数/更新时间', () => {
    const item: IProfileItem = {
      id: 'x',
      type: 'remote',
      name: 'ky',
      updated: now - 2 * 3600 * 1000, // 2 小时前
      extra: {
        upload: 10 * GB,
        download: 15 * GB,
        total: 300 * GB,
        expire: now / 1000 + 85 * 24 * 3600 // 85 天后
      }
    }
    const s = subscriptionSummary(item, now)
    expect(s.remainGB).toBeCloseTo(275)
    expect(s.totalGB).toBeCloseTo(300)
    expect(s.daysLeft).toBe(85)
    expect(s.updatedText).toBe('2 小时前')
    expect(s.remainRatio).toBeCloseTo(275 / 300)
  })

  it('无 extra 时总量为 0、无到期', () => {
    const item: IProfileItem = { id: 'y', type: 'local', name: 'local' }
    const s = subscriptionSummary(item, now)
    expect(s.remainGB).toBe(0)
    expect(s.totalGB).toBe(0)
    expect(s.daysLeft).toBeNull()
    expect(s.remainRatio).toBe(0)
  })

  it('剩余为负时钳到 0', () => {
    const item: IProfileItem = {
      id: 'z',
      type: 'remote',
      name: 'full',
      extra: { upload: 200 * GB, download: 150 * GB, total: 300 * GB, expire: 0 }
    }
    const s = subscriptionSummary(item, now)
    expect(s.remainGB).toBe(0)
    expect(s.remainRatio).toBe(0)
  })
})
