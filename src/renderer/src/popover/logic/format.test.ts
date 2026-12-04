import { describe, expect, it } from 'vitest'
import { formatSpeed, formatUptime } from './format'

describe('formatSpeed', () => {
  it('低于 1K 显示整数字节并带单位', () => {
    expect(formatSpeed(0)).toBe('0 B/s')
    expect(formatSpeed(228)).toBe('228 B/s')
  })
  it('KB/MB/GB 分档', () => {
    expect(formatSpeed(12.4 * 1024)).toBe('12.4 KB/s')
    expect(formatSpeed(1.8 * 1024 * 1024)).toBe('1.8 MB/s')
    expect(formatSpeed(3 * 1024 * 1024 * 1024)).toBe('3.0 GB/s')
  })
  it('负值/非有限值钳到 0', () => {
    expect(formatSpeed(-5)).toBe('0 B/s')
    expect(formatSpeed(Number.NaN)).toBe('0 B/s')
  })
})

describe('formatUptime', () => {
  it('不足 1 小时显示 M:SS', () => {
    expect(formatUptime(0)).toBe('0:00')
    expect(formatUptime(125)).toBe('2:05')
  })
  it('超过 1 小时显示 H:MM:SS', () => {
    expect(formatUptime(2 * 3600 + 14 * 60 + 8)).toBe('2:14:08')
  })
})
