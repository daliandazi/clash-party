import { describe, expect, it } from 'vitest'
import { nodeDisplay, splitLeadingFlag } from './flags'

describe('节点旗帜', () => {
  it('拆出名字自带的国旗', () => {
    expect(splitLeadingFlag('🇯🇵 S-日本8')).toEqual({ flag: '🇯🇵', label: 'S-日本8' })
    expect(splitLeadingFlag('🇭🇰E-香港1')).toEqual({ flag: '🇭🇰', label: 'E-香港1' })
    expect(splitLeadingFlag('E-乌克兰')).toEqual({ flag: '', label: 'E-乌克兰' })
  })

  it('自带旗帜时不再重复加地区旗帜', () => {
    expect(nodeDisplay('🇯🇵 S-日本8', 'jp')).toEqual({ flag: '🇯🇵', label: 'S-日本8' })
  })

  it('没有旗帜时按地区补', () => {
    expect(nodeDisplay('E-日本1', 'jp')).toEqual({ flag: '🇯🇵', label: 'E-日本1' })
    expect(nodeDisplay('E-乌克兰')).toEqual({ flag: '🌐', label: 'E-乌克兰' })
  })
})

describe('stripLeadingEmoji', () => {
  it('去掉组名前的 emoji', async () => {
    const { stripLeadingEmoji } = await import('./flags')
    expect(stripLeadingEmoji('🚀 节点选择')).toBe('节点选择')
    expect(stripLeadingEmoji('♻️ 自动选择')).toBe('自动选择')
    expect(stripLeadingEmoji('节点选择')).toBe('节点选择')
  })
})
