import { describe, expect, it } from 'vitest'
import {
  DEFAULT_LATENCY_TARGETS,
  latencyTargetName,
  mergeLatencyTargets,
  normalizeLatencyTargets,
  normalizeLatencyUrl,
  toCustomLatencyTargets
} from './latency'

describe('normalizeLatencyUrl', () => {
  it('缺协议自动补 https', () => {
    expect(normalizeLatencyUrl('example.com')).toBe('https://example.com/')
  })
  it('保留已有协议', () => {
    expect(normalizeLatencyUrl('http://example.com/a')).toBe('http://example.com/a')
  })
  it('拒绝非 http/https 与非法输入', () => {
    expect(normalizeLatencyUrl('ftp://example.com')).toBeNull()
    expect(normalizeLatencyUrl('   ')).toBeNull()
    expect(normalizeLatencyUrl('not a url')).toBeNull()
  })
})

describe('normalizeLatencyTargets', () => {
  it('同时支持旧字符串数组和新对象数组，并按 url 去重', () => {
    const result = normalizeLatencyTargets([
      'example.com',
      { name: 'Custom', url: 'https://example.com/' },
      { name: '', url: 'https://foo.bar' }
    ])
    expect(result).toEqual([
      { name: 'example.com', url: 'https://example.com/' },
      { name: 'foo.bar', url: 'https://foo.bar/' }
    ])
  })
})

describe('latencyTargetName', () => {
  it('取 hostname，异常回退原文', () => {
    expect(latencyTargetName('https://example.com/path')).toBe('example.com')
    expect(latencyTargetName('not a url')).toBe('not a url')
  })
})

describe('mergeLatencyTargets', () => {
  it('默认目标在前，自定义在后且去掉与默认重复项', () => {
    const result = mergeLatencyTargets([
      { name: 'Google', url: 'https://www.google.com/generate_204' },
      { name: 'My', url: 'https://my.example.com' }
    ])
    expect(result.map((t) => t.url)).toEqual([
      ...DEFAULT_LATENCY_TARGETS.map((t) => t.url),
      'https://my.example.com/'
    ])
    expect(result[0].custom).toBe(false)
    expect(result.at(-1)?.custom).toBe(true)
  })
})

describe('toCustomLatencyTargets', () => {
  it('只保留自定义目标，支持按 url 删除', () => {
    const targets = mergeLatencyTargets([
      { name: 'A', url: 'https://a.example.com' },
      { name: 'B', url: 'https://b.example.com' }
    ])
    const result = toCustomLatencyTargets(targets, 'https://a.example.com/')
    expect(result).toEqual([{ name: 'B', url: 'https://b.example.com/' }])
  })
})
