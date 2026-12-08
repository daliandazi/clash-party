import { describe, expect, it } from 'vitest'
import {
  entriesFromMap,
  hostsFromEntries,
  nameserverPolicyFromEntries,
  updateKeyValueEntry
} from './dns'

describe('entriesFromMap', () => {
  it('把对象转成行列表，空对象给空数组', () => {
    expect(entriesFromMap({ 'a.com': '1.1.1.1', 'b.com': ['2.2.2.2', '3.3.3.3'] })).toEqual([
      { domain: 'a.com', value: '1.1.1.1' },
      { domain: 'b.com', value: ['2.2.2.2', '3.3.3.3'] }
    ])
    expect(entriesFromMap(undefined)).toEqual([])
  })
})

describe('updateKeyValueEntry', () => {
  it('nameserver-policy 单值存字符串，多值用逗号拆成数组', () => {
    const base = [{ domain: 'a.com', value: '1.1.1.1' }]
    expect(updateKeyValueEntry(base, 'nameserver-policy', 0, 'a.com', '2.2.2.2, 3.3.3.3')).toEqual([
      { domain: 'a.com', value: ['2.2.2.2', '3.3.3.3'] }
    ])
    expect(updateKeyValueEntry(base, 'nameserver-policy', 0, 'a.com', '4.4.4.4')).toEqual([
      { domain: 'a.com', value: '4.4.4.4' }
    ])
  })

  it('hosts 永远存数组', () => {
    const base = [{ domain: 'a.com', value: ['1.1.1.1'] }]
    expect(updateKeyValueEntry(base, 'hosts', 0, 'a.com', '2.2.2.2')).toEqual([
      { domain: 'a.com', value: ['2.2.2.2'] }
    ])
  })

  it('域名与值都为空时删除该行，否则追加', () => {
    const base = [{ domain: 'a.com', value: '1.1.1.1' }]
    expect(updateKeyValueEntry(base, 'nameserver-policy', 0, '', '')).toEqual([])
    expect(updateKeyValueEntry(base, 'nameserver-policy', 1, 'b.com', '2.2.2.2')).toEqual([
      { domain: 'a.com', value: '1.1.1.1' },
      { domain: 'b.com', value: '2.2.2.2' }
    ])
  })
})

describe('nameserverPolicyFromEntries', () => {
  it('trim 域名、去空服务器并丢弃空行', () => {
    expect(
      nameserverPolicyFromEntries([
        { domain: ' a.com ', value: [' 1.1.1.1 ', ' ', '2.2.2.2'] },
        { domain: '', value: '1.1.1.1' },
        { domain: 'b.com', value: '' }
      ])
    ).toEqual({ 'a.com': ['1.1.1.1', '2.2.2.2'] })
  })
})

describe('hostsFromEntries', () => {
  it('照旧直接 Object.fromEntries', () => {
    expect(
      hostsFromEntries([
        { domain: 'a.com', value: '1.1.1.1' },
        { domain: 'b.com', value: ['2.2.2.2'] }
      ])
    ).toEqual({ 'a.com': '1.1.1.1', 'b.com': ['2.2.2.2'] })
  })
})
