/**
 * 网络页 IP 信息纯逻辑：数据来源与各服务商返回结构的解析。
 *
 * 与旧主窗口 pages/network.tsx 的 IP_ENDPOINTS / parseProvider 保持一致，
 * 只是把三种 provider（ip.sb / ipwho.is / ipapi.is）的字段映射抽成纯函数便于测试。
 */

export type IPProvider = 'ip.sb' | 'ipwho.is' | 'ipapi.is'

export interface IPInfo {
  ip: string
  country?: string
  countryCode?: string
  city?: string
  region?: string
  asn?: number
  org?: string
  isp?: string
  isProxy?: boolean
  isVPN?: boolean
  timezone?: string
  latitude?: number
  longitude?: number
}

export const IP_ENDPOINTS: Record<IPProvider, string> = {
  'ip.sb': 'https://api.ip.sb/geoip',
  'ipwho.is': 'https://ipwho.is/',
  'ipapi.is': 'https://api.ipapi.is/'
}

export const IP_PROVIDERS: { value: IPProvider; label: string }[] = [
  { value: 'ip.sb', label: 'IP.SB' },
  { value: 'ipwho.is', label: 'ipwho.is' },
  { value: 'ipapi.is', label: 'ipapi.is' }
]

function asString(value: unknown): string | undefined {
  return typeof value === 'string' ? value : undefined
}

function asNumber(value: unknown): number | undefined {
  return typeof value === 'number' ? value : undefined
}

function asBoolean(value: unknown): boolean | undefined {
  return typeof value === 'boolean' ? value : undefined
}

function asRecord(value: unknown): Record<string, unknown> | undefined {
  return value !== null && typeof value === 'object'
    ? (value as Record<string, unknown>)
    : undefined
}

/** 把各 provider 的原始响应归一成统一的 IPInfo 结构。 */
export function parseProvider(provider: IPProvider, data: Record<string, unknown>): IPInfo {
  if (provider === 'ip.sb') {
    return {
      ip: asString(data.ip) ?? '',
      country: asString(data.country),
      countryCode: asString(data.country_code),
      city: asString(data.city),
      asn: asNumber(data.asn),
      org: asString(data.asn_organization),
      latitude: asNumber(data.latitude),
      longitude: asNumber(data.longitude)
    }
  }

  if (provider === 'ipwho.is') {
    const conn = asRecord(data.connection)
    const tz = asRecord(data.timezone)
    return {
      ip: asString(data.ip) ?? '',
      country: asString(data.country),
      countryCode: asString(data.country_code),
      city: asString(data.city),
      region: asString(data.region),
      asn: conn ? asNumber(conn.asn) : undefined,
      org: conn ? asString(conn.org) : undefined,
      isp: conn ? asString(conn.isp) : undefined,
      timezone: tz ? asString(tz.id) : undefined,
      latitude: asNumber(data.latitude),
      longitude: asNumber(data.longitude)
    }
  }

  // ipapi.is
  const loc = asRecord(data.location)
  const asn = asRecord(data.asn)
  return {
    ip: asString(data.ip) ?? '',
    country: loc ? asString(loc.country) : undefined,
    countryCode: loc ? asString(loc.country_code) : undefined,
    city: loc ? asString(loc.city) : undefined,
    region: loc ? asString(loc.state) : undefined,
    asn: asn ? asNumber(asn.asn) : undefined,
    org: asn ? asString(asn.org) : undefined,
    isProxy: asBoolean(data.is_proxy),
    isVPN: asBoolean(data.is_vpn),
    timezone: loc ? asString(loc.timezone) : undefined,
    latitude: loc ? asNumber(loc.latitude) : undefined,
    longitude: loc ? asNumber(loc.longitude) : undefined
  }
}
