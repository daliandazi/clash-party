import { describe, expect, it } from 'vitest'
import { IP_ENDPOINTS, parseProvider } from './ip-info'

describe('IP_ENDPOINTS', () => {
  it('三种来源都指向 https 接口', () => {
    expect(IP_ENDPOINTS['ip.sb']).toBe('https://api.ip.sb/geoip')
    expect(IP_ENDPOINTS['ipwho.is']).toBe('https://ipwho.is/')
    expect(IP_ENDPOINTS['ipapi.is']).toBe('https://api.ipapi.is/')
  })
})

describe('parseProvider', () => {
  it('解析 ip.sb', () => {
    const info = parseProvider('ip.sb', {
      ip: '1.2.3.4',
      country: '美国',
      country_code: 'US',
      city: '纽约',
      asn: 13335,
      asn_organization: 'Cloudflare',
      latitude: 40.7,
      longitude: -74.0
    })
    expect(info.ip).toBe('1.2.3.4')
    expect(info.country).toBe('美国')
    expect(info.countryCode).toBe('US')
    expect(info.asn).toBe(13335)
    expect(info.org).toBe('Cloudflare')
  })

  it('解析 ipwho.is', () => {
    const info = parseProvider('ipwho.is', {
      ip: '5.6.7.8',
      country: '德国',
      country_code: 'DE',
      city: '柏林',
      region: 'BE',
      connection: { asn: 24940, org: 'Hetzner', isp: 'Hetzner Online' },
      timezone: { id: 'Europe/Berlin' }
    })
    expect(info.region).toBe('BE')
    expect(info.asn).toBe(24940)
    expect(info.isp).toBe('Hetzner Online')
    expect(info.timezone).toBe('Europe/Berlin')
  })

  it('解析 ipapi.is 的代理检测字段', () => {
    const info = parseProvider('ipapi.is', {
      ip: '9.8.7.6',
      location: { country: '荷兰', country_code: 'NL', city: '阿姆斯特丹', state: 'NH' },
      asn: { asn: 9009, org: 'M247' },
      is_proxy: true,
      is_vpn: false
    })
    expect(info.countryCode).toBe('NL')
    expect(info.isProxy).toBe(true)
    expect(info.isVPN).toBe(false)
    expect(info.org).toBe('M247')
  })

  it('缺字段时返回空 ip 而非抛错', () => {
    expect(parseProvider('ip.sb', {}).ip).toBe('')
  })
})
