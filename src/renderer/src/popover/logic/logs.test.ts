import { describe, expect, it } from 'vitest'
import { appendLogs, filterLogs, levelKind, matchesLevel, MAX_LOGS } from './logs'

const log = (type: string, payload: string): IMihomoLogInfo => ({ type: type as LogLevel, payload })

describe('levelKind', () => {
  it('归类 error / warning / info / 其他', () => {
    expect(levelKind('error')).toBe('error')
    expect(levelKind('warning')).toBe('warning')
    expect(levelKind('info')).toBe('info')
    expect(levelKind('debug')).toBe('other')
    expect(levelKind('silent')).toBe('other')
  })
})

describe('matchesLevel', () => {
  it('全部放行所有级别', () => {
    expect(matchesLevel('debug', 'all')).toBe(true)
    expect(matchesLevel('info', 'all')).toBe(true)
  })
  it('info / warning / error 各自精确匹配', () => {
    expect(matchesLevel('info', 'info')).toBe(true)
    expect(matchesLevel('debug', 'info')).toBe(false)
    expect(matchesLevel('warning', 'warning')).toBe(true)
    expect(matchesLevel('error', 'error')).toBe(true)
    expect(matchesLevel('info', 'error')).toBe(false)
  })
})

describe('filterLogs', () => {
  const logs: IMihomoLogInfo[] = [
    log('info', 'startup complete'),
    log('warning', 'slow response from NODE-A'),
    log('error', 'connection reset'),
    log('debug', 'resolved DOMAIN example.com')
  ]
  it('按级别过滤', () => {
    expect(filterLogs(logs, 'error', '').map((l) => l.type)).toEqual(['error'])
    expect(filterLogs(logs, 'all', '').length).toBe(4)
  })
  it('按文本过滤 payload 与 type', () => {
    expect(filterLogs(logs, 'all', 'NODE-A').length).toBe(1)
    expect(filterLogs(logs, 'all', 'warning').length).toBe(1)
  })
})

describe('appendLogs', () => {
  it('超过上限时从头截断，保留最新 MAX_LOGS 条', () => {
    const many: IMihomoLogInfo[] = Array.from({ length: MAX_LOGS + 10 }, (_, i) =>
      log('info', `line ${i}`)
    )
    const result = appendLogs([], many)
    expect(result.length).toBe(MAX_LOGS)
    expect(result[0].payload).toBe('line 10')
    expect(result[result.length - 1].payload).toBe(`line ${MAX_LOGS + 9}`)
  })
  it('追加到已有日志并保持顺序', () => {
    const result = appendLogs([log('info', 'a')], [log('info', 'b')])
    expect(result.map((l) => l.payload)).toEqual(['a', 'b'])
  })
})
