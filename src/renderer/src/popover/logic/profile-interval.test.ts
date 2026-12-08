import { describe, expect, it } from 'vitest'
import { describeProfileInterval, parseProfileInterval } from './profile-interval'

describe('parseProfileInterval', () => {
  it('把纯数字解析为分钟数', () => {
    expect(parseProfileInterval('30')).toEqual({ value: 30, ok: true })
    expect(parseProfileInterval(' 60 ')).toEqual({ value: 60, ok: true })
    expect(parseProfileInterval('0')).toEqual({ value: 0, ok: true })
  })

  it('把合法的 5 段 Cron 原样保留', () => {
    expect(parseProfileInterval('0 * * * *')).toEqual({ value: '0 * * * *', ok: true })
  })

  it('空输入表示清空', () => {
    expect(parseProfileInterval('')).toEqual({ value: undefined, ok: true })
    expect(parseProfileInterval('   ')).toEqual({ value: undefined, ok: true })
  })

  it('拒绝非法输入和 6 段 Cron', () => {
    expect(parseProfileInterval('abc').ok).toBe(false)
    expect(parseProfileInterval('0 * * * * *').ok).toBe(false)
  })
})

describe('describeProfileInterval', () => {
  it('给出数字 / Cron / 空值 / 非法的提示', () => {
    expect(describeProfileInterval('30')).toEqual({
      text: '以分钟为单位的定时间隔',
      invalid: false
    })
    expect(describeProfileInterval('0 * * * *')).toEqual({
      text: '有效的 Cron 表达式',
      invalid: false
    })
    expect(describeProfileInterval('')).toEqual({
      text: '以分钟为单位的定时间隔，或 Cron 表达式',
      invalid: false
    })
    expect(describeProfileInterval('bad')).toEqual({
      text: '请输入数字或合法的 Cron 表达式',
      invalid: true
    })
  })
})
