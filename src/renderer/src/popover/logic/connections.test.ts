import { describe, expect, it } from 'vitest'
import { buildRows, filterConnections, sortByStartDesc, toRow, withSpeeds } from './connections'
import type { ConnectionRow } from './connections'

const meta: IMihomoConnectionDetail['metadata'] = {
  network: 'tcp',
  type: 'TCP',
  sourceIP: '1.2.3.4',
  sourceGeoIP: [],
  sourceIPASN: '',
  destinationIP: '5.6.7.8',
  destinationGeoIP: [],
  destinationIPASN: '',
  sourcePort: '12345',
  destinationPort: '443',
  inboundIP: '',
  inboundPort: '',
  inboundName: '',
  inboundUser: '',
  host: '',
  dnsMode: '',
  uid: 0,
  process: '',
  processPath: '',
  specialProxy: '',
  specialRules: '',
  remoteDestination: '',
  dscp: 0,
  sniffHost: ''
}

function conn(overrides: Partial<IMihomoConnectionDetail>): IMihomoConnectionDetail {
  return {
    id: 'id-1',
    isActive: true,
    metadata: { ...meta },
    upload: 0,
    download: 0,
    start: '2025-01-01T00:00:00.000Z',
    chains: [],
    providerChains: [],
    rule: '',
    rulePayload: '',
    ...overrides
  }
}

describe('toRow', () => {
  it('host 缺失时回退到 destinationIP:port', () => {
    const row = toRow(
      conn({ metadata: { ...meta, destinationIP: '5.6.7.8', destinationPort: '443' } })
    )
    expect(row.host).toBe('5.6.7.8:443')
  })
  it('优先使用 metadata.host', () => {
    const row = toRow(conn({ metadata: { ...meta, host: 'example.com' } }))
    expect(row.host).toBe('example.com')
  })
  it('取链路最后一个节点，速率缺失按 0', () => {
    const row = toRow(
      conn({ chains: ['DIRECT', 'PROXY', 'GOOD-NODE'], metadata: { ...meta, process: 'curl' } })
    )
    expect(row.chain).toBe('GOOD-NODE')
    expect(row.process).toBe('curl')
    expect(row.uploadSpeed).toBe(0)
    expect(row.downloadSpeed).toBe(0)
  })
  it('解析开始时间为 epoch 毫秒', () => {
    const row = toRow(conn({ start: '2025-01-01T00:00:01.000Z' }))
    expect(row.start).toBe(Date.parse('2025-01-01T00:00:01.000Z'))
  })
})

describe('sortByStartDesc', () => {
  it('新连接在前', () => {
    const rows: ConnectionRow[] = [
      { ...buildRows([conn({ id: 'a', start: '2025-01-01T00:00:00Z' })])[0], id: 'a' },
      { ...buildRows([conn({ id: 'b', start: '2025-01-01T00:00:05Z' })])[0], id: 'b' }
    ]
    const sorted = sortByStartDesc(rows)
    expect(sorted.map((r) => r.id)).toEqual(['b', 'a'])
  })
})

describe('filterConnections', () => {
  const rows: ConnectionRow[] = [
    {
      id: '1',
      start: 0,
      host: 'api.example.com',
      process: 'curl',
      chain: 'NODE-A',
      rule: 'MATCH',
      rulePayload: 'geoip:cn',
      uploadSpeed: 0,
      downloadSpeed: 0
    },
    {
      id: '2',
      start: 0,
      host: '1.2.3.4:443',
      process: 'chrome',
      chain: 'NODE-B',
      rule: 'DOMAIN',
      rulePayload: 'example.com',
      uploadSpeed: 0,
      downloadSpeed: 0
    }
  ]
  it('空查询返回全部', () => {
    expect(filterConnections(rows, '')).toEqual(rows)
  })
  it('按 host 过滤（大小写不敏感）', () => {
    expect(filterConnections(rows, 'API.example').map((r) => r.id)).toEqual(['1'])
  })
  it('按进程过滤', () => {
    expect(filterConnections(rows, 'chrome').map((r) => r.id)).toEqual(['2'])
  })
  it('按链路过滤', () => {
    expect(filterConnections(rows, 'node-b').map((r) => r.id)).toEqual(['2'])
  })
  it('按规则及规则载荷过滤', () => {
    expect(filterConnections(rows, 'geoip').map((r) => r.id)).toEqual(['1'])
  })
})

describe('withSpeeds', () => {
  const blank = (id: string): ConnectionRow => ({
    id,
    start: 0,
    host: '',
    process: '',
    chain: '',
    rule: '',
    rulePayload: '',
    uploadSpeed: 0,
    downloadSpeed: 0
  })
  it('速率 = 本次累计 − 上次累计，新连接为 0', () => {
    const conns = [
      { id: 'a', upload: 300, download: 5000 },
      { id: 'b', upload: 10, download: 10 }
    ] as unknown as IMihomoConnectionDetail[]
    const prev = new Map([['a', { up: 100, down: 1000 }]])
    const { rows: out, totals } = withSpeeds([blank('a'), blank('b')], conns, prev)
    expect(out[0].uploadSpeed).toBe(200)
    expect(out[0].downloadSpeed).toBe(4000)
    expect(out[1].uploadSpeed).toBe(0)
    expect(totals.get('b')).toEqual({ up: 10, down: 10 })
  })
})
