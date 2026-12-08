/**
 * DNS 键值列表（nameserver-policy / hosts）的解析与序列化。
 * 规则逐条对照旧主窗口 `src/renderer/src/pages/dns.tsx` 的
 * `handleSubkeyChange` / `getNameserverPolicy` / hosts 保存逻辑。
 */

export interface KeyValueEntry {
  domain: string
  value: string | string[]
}

export type KeyValueKind = 'nameserver-policy' | 'hosts'

/** 把磁盘上的对象转成可编辑的行列表（与旧页面 Object.entries 一致）。 */
export function entriesFromMap(
  map: { [key: string]: string | string[] } | undefined
): KeyValueEntry[] {
  return Object.entries(map ?? {}).map(([domain, value]) => ({ domain, value }))
}

/** 编辑一行（domain 或 value 变化）；规则照旧 handleSubkeyChange。 */
export function updateKeyValueEntry(
  entries: KeyValueEntry[],
  kind: KeyValueKind,
  index: number,
  domain: string,
  value: string
): KeyValueEntry[] {
  const list = [...entries]
  const parts = value
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean)
  // hosts 永远存数组；nameserver-policy 多值存数组、单值存字符串
  const processedValue = kind === 'hosts' ? parts : parts.length > 1 ? parts : value.trim()
  if (domain.trim() || parts.length > 0) {
    list[index] = { domain: domain.trim(), value: processedValue }
  } else {
    list.splice(index, 1)
  }
  return list
}

/** 旧 getNameserverPolicy：trim 域名、去空服务器，空行丢弃。 */
export function nameserverPolicyFromEntries(
  entries: KeyValueEntry[]
): IAppConfig['nameserverPolicy'] {
  return Object.fromEntries(
    entries.flatMap(({ domain, value }) => {
      const key = domain.trim()
      const nextValue = Array.isArray(value)
        ? value.map((item) => item.trim()).filter(Boolean)
        : value.trim()
      if (!key || (Array.isArray(nextValue) ? nextValue.length === 0 : !nextValue)) return []
      return [[key, nextValue]]
    })
  )
}

/** 旧 hosts 保存：直接 Object.fromEntries，不做 trim / 过滤。 */
export function hostsFromEntries(entries: KeyValueEntry[]): { [key: string]: string | string[] } {
  return Object.fromEntries(entries.map(({ domain, value }) => [domain, value]))
}
