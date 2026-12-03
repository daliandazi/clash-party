/**
 * 地区 → 旗标 emoji（与设计稿的地区划分一致）。
 * 节点列表里按名字匹配地区后展示旗标。
 */

const FLAGS: Record<string, string> = {
  hk: '🇭🇰',
  jp: '🇯🇵',
  us: '🇺🇸',
  sg: '🇸🇬',
  tw: '🇹🇼',
  other: '🌐'
}

export function regionFlag(regionId: string): string {
  return FLAGS[regionId] ?? '🌐'
}

/** 从名字里已知的国家/地区关键词推断旗标（未命中地区时兜底）。 */
const NAME_FLAGS: [RegExp, string][] = [
  [/香港|HK/i, '🇭🇰'],
  [/日本|JP/i, '🇯🇵'],
  [/美国|US/i, '🇺🇸'],
  [/新加坡|SG/i, '🇸🇬'],
  [/台湾|TW/i, '🇹🇼'],
  [/英国|UK/i, '🇬🇧'],
  [/韩国|KR/i, '🇰🇷'],
  [/土耳其|TR/i, '🇹🇷'],
  [/印度|IN/i, '🇮🇳'],
  [/菲律宾|PH/i, '🇵🇭']
]

export function nodeFlag(name: string, regionId?: string): string {
  if (regionId) return regionFlag(regionId)
  for (const [re, flag] of NAME_FLAGS) {
    if (re.test(name)) return flag
  }
  return '🌐'
}
