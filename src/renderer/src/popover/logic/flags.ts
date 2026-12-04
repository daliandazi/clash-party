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

/** 名字开头的国旗 emoji（两个区域指示符组成一个旗帜）。订阅节点名常自带，例如「🇯🇵 S-日本8」。 */
const LEADING_FLAG = /^\s*((?:[\u{1F1E6}-\u{1F1FF}]{2})|🌐|🏳️|🏴)\s*/u

/** 拆出节点名自带的旗帜：返回 { flag, label }，没有时 flag 为空。 */
export function splitLeadingFlag(name: string): { flag: string; label: string } {
  const m = name.match(LEADING_FLAG)
  if (!m) return { flag: '', label: name }
  return { flag: m[1], label: name.slice(m[0].length) }
}

/** 去掉开头的 emoji（组名如「🚀 节点选择」），用于小字标签。 */
export function stripLeadingEmoji(name: string): string {
  // 逐个字符去掉开头的 emoji / 变体选择符 / 零宽连接符 / 空格（不用字符类，避免组合字符误判）
  const chars = Array.from(name)
  let i = 0
  while (
    i < chars.length &&
    /^(?:\p{Extended_Pictographic}|\p{Regional_Indicator}|\uFE0F|\u200D|\s)$/u.test(chars[i])
  ) {
    i++
  }
  return chars.slice(i).join('') || name
}

/** 节点展示：优先用名字自带的旗帜（不再重复加一个），否则按地区推断。 */
export function nodeDisplay(name: string, regionId?: string): { flag: string; label: string } {
  const { flag, label } = splitLeadingFlag(name)
  return { flag: flag || nodeFlag(name, regionId), label }
}
