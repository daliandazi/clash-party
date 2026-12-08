import { describe, expect, it } from 'vitest'
import { overrideImportFromUrl, overrideTypeLabel, overrideUpdatedText } from './override'

const MINUTE = 60 * 1000
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR
const now = 1768003200000

describe('overrideTypeLabel', () => {
  it('yaml → YAML，js → JavaScript', () => {
    expect(overrideTypeLabel('yaml')).toBe('YAML')
    expect(overrideTypeLabel('js')).toBe('JavaScript')
  })
})

describe('overrideUpdatedText', () => {
  it('按时间差输出中文相对时间', () => {
    expect(overrideUpdatedText(now, now)).toBe('刚刚')
    expect(overrideUpdatedText(now - 2 * MINUTE, now)).toBe('2 分钟前')
    expect(overrideUpdatedText(now - 3 * HOUR, now)).toBe('3 小时前')
    expect(overrideUpdatedText(now - 4 * DAY, now)).toBe('4 天前')
  })
  it('无更新时间返回空串', () => {
    expect(overrideUpdatedText(0, now)).toBe('')
  })
})

describe('overrideImportFromUrl', () => {
  it('从 pathname 末尾取文件名并解码', () => {
    expect(overrideImportFromUrl('https://example.com/rules/mine.js')).toEqual({
      name: 'mine.js',
      ext: 'js'
    })
    expect(overrideImportFromUrl('https://example.com/rules/mine.yaml')).toEqual({
      name: 'mine.yaml',
      ext: 'yaml'
    })
    expect(overrideImportFromUrl('https://example.com/a%20b.yaml')).toEqual({
      name: 'a b.yaml',
      ext: 'yaml'
    })
  })
  it('pathname 为空时 name 为 undefined', () => {
    expect(overrideImportFromUrl('https://example.com')).toEqual({ name: undefined, ext: 'yaml' })
  })
  it('非法 URL 返回 null', () => {
    expect(overrideImportFromUrl('not a url')).toBeNull()
  })
})
