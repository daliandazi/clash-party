import { describe, expect, it } from 'vitest'
import {
  DEFAULT_CONFIG,
  DEFAULT_DELAY_REGIONS,
  currentDelay,
  effectiveTargetGroups,
  invalidPatterns,
  normalizeConfig,
  parsePatterns,
  previewRegions,
  switchStatus
} from './auto-switch'

describe('normalizeConfig', () => {
  it('空配置给默认值', () => {
    const c = normalizeConfig(undefined)
    expect(c.enabled).toBe(false)
    expect(c.loadBalanceGroupName).toBe(DEFAULT_CONFIG.loadBalanceGroupName)
    expect(c.regions.length).toBe(DEFAULT_DELAY_REGIONS.length)
  })

  it('数字过小按下限纠正，并发不超过 20', () => {
    const c = normalizeConfig({
      activeIntervalSec: 1,
      standbyIntervalSec: 5,
      switchCooldownSec: 1,
      delayConcurrency: 99,
      maxDelayMs: 0
    })
    expect(c.activeIntervalSec).toBe(5)
    expect(c.standbyIntervalSec).toBe(30)
    expect(c.switchCooldownSec).toBe(30)
    expect(c.delayConcurrency).toBe(20)
    expect(c.maxDelayMs).toBe(1)
  })

  it('布尔缺省按「开启」处理，显式 false 才关闭', () => {
    expect(normalizeConfig({}).closeConnectionsOnSwitch).toBe(true)
    expect(normalizeConfig({ closeConnectionsOnSwitch: false }).closeConnectionsOnSwitch).toBe(
      false
    )
    expect(normalizeConfig({ retryTimeoutOnce: false }).retryTimeoutOnce).toBe(false)
  })

  it('丢弃没有 id 或 name 的地区，全空时回退默认地区', () => {
    expect(
      normalizeConfig({ regions: [{ id: '', name: 'x', patterns: [], enabled: true }] }).regions
    ).toBe(DEFAULT_DELAY_REGIONS)
    const kept = normalizeConfig({
      regions: [
        { id: 'jp', name: '日本', patterns: ['JP', ' '], enabled: false },
        { id: '', name: 'bad', patterns: [], enabled: true }
      ]
    })
    expect(kept.regions).toEqual([{ id: 'jp', name: '日本', patterns: ['JP'], enabled: false }])
  })
})

describe('parsePatterns', () => {
  it('按换行和中英文逗号切分，去空去空格', () => {
    expect(parsePatterns('JP\n 日本 ,，US,')).toEqual(['JP', '日本', 'US'])
  })
})

describe('invalidPatterns', () => {
  it('正则写坏算无效，普通关键词永远有效', () => {
    const c = normalizeConfig({ excludePatterns: ['香港', '/[a-/'] })
    expect(invalidPatterns(c)).toEqual(['排除: /[a-/'])
  })

  it('地区关键词里的错误带地区名', () => {
    const c = normalizeConfig({
      regions: [{ id: 'jp', name: '日本', patterns: ['/(/'], enabled: true }]
    })
    expect(invalidPatterns(c)).toEqual(['日本: /(/'])
  })
})

describe('effectiveTargetGroups', () => {
  it('targetGroups 优先，其次单值 targetGroup，最后第一个组', () => {
    expect(effectiveTargetGroups({ targetGroups: ['a', 'b'], targetGroup: 'c' }, ['x'])).toEqual([
      'a',
      'b'
    ])
    expect(effectiveTargetGroups({ targetGroup: 'c' }, ['x'])).toEqual(['c'])
    expect(effectiveTargetGroups({}, ['x', 'y'])).toEqual(['x'])
    expect(effectiveTargetGroups({}, [])).toEqual([])
  })
})

describe('switchStatus', () => {
  const base = { running: true, paused: false } as IProxyAutoSwitchState
  it('配置关闭即关闭，paused 优先于 running', () => {
    expect(switchStatus(base, false)).toBe('off')
    expect(switchStatus({ ...base, paused: true }, true)).toBe('paused')
    expect(switchStatus(base, true)).toBe('running')
    expect(switchStatus(undefined, true)).toBe('off')
  })
})

describe('currentDelay', () => {
  it('没有当前节点或没有记录返回 undefined，超时显示「超时」', () => {
    expect(currentDelay(undefined)).toBeUndefined()
    const state = {
      currentProxy: 'JP-1',
      lastDelays: { 'JP-1': { alive: true, delay: 88 } }
    } as unknown as IProxyAutoSwitchState
    expect(currentDelay(state)).toBe('88ms')
    const dead = {
      currentProxy: 'JP-1',
      lastDelays: { 'JP-1': { alive: false, delay: 0 } }
    } as unknown as IProxyAutoSwitchState
    expect(currentDelay(dead)).toBe('超时')
  })
})

describe('previewRegions', () => {
  const config = normalizeConfig({
    excludePatterns: ['香港'],
    regions: [
      { id: 'jp', name: '日本', patterns: ['JP'], enabled: true },
      { id: 'us', name: '美国', patterns: ['US'], enabled: false }
    ]
  })

  it('只统计启用的地区，排除关键词与未命中的都不进桶', () => {
    const out = previewRegions(['JP-1', 'JP-2', 'US-1', '香港-1', 'SG-1'], config)
    expect(out).toEqual([{ id: 'jp', name: '日本', proxies: ['JP-1', 'JP-2'] }])
  })
})
