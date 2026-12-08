import { describe, expect, it } from 'vitest'
import { isReadOnly, languageOf, parseTarget, saveHint } from './targets'

describe('parseTarget', () => {
  it('解析 kind/id/title，其余参数进 extra', () => {
    const t = parseTarget(
      '#kind=provider&id=geosite&title=GeoSite&path=%2Fa%2Fb.mrs&format=MrsRule'
    )
    expect(t).toEqual({
      kind: 'provider',
      id: 'geosite',
      title: 'GeoSite',
      extra: { path: '/a/b.mrs', format: 'MrsRule' }
    })
  })

  it('未知 kind 返回 null', () => {
    expect(parseTarget('#kind=evil&id=1')).toBeNull()
    expect(parseTarget('')).toBeNull()
  })

  it('中文与空格按百分号编码还原', () => {
    expect(parseTarget('#kind=profile&id=a%20b&title=%E8%AE%A2%E9%98%85')?.title).toBe('订阅')
  })
})

describe('languageOf', () => {
  const t = (kind: string, extra: Record<string, string> = {}): ReturnType<typeof parseTarget> =>
    ({ kind, id: 'x', title: '', extra }) as never
  it('脚本类按 JS，配置类按 YAML', () => {
    expect(languageOf(t('override-js')!)).toBe('javascript')
    expect(languageOf(t('pac')!)).toBe('javascript')
    expect(languageOf(t('profile')!)).toBe('yaml')
    expect(languageOf(t('override-yaml')!)).toBe('yaml')
    expect(languageOf(t('rule')!)).toBe('yaml')
  })
  it('provider：mrs 纯文本，YAML 规则或内联按 YAML，其它纯文本', () => {
    expect(languageOf(t('provider', { format: 'MrsRule' })!)).toBe('text')
    expect(languageOf(t('provider', { format: 'YamlRule' })!)).toBe('yaml')
    expect(languageOf(t('provider', {})!)).toBe('yaml')
    expect(languageOf(t('provider', { format: 'TextRule' })!)).toBe('text')
    expect(languageOf(t('provider', { format: 'TextRule', vehicle: 'Inline' })!)).toBe('yaml')
  })
})

describe('isReadOnly / saveHint', () => {
  it('provider 与 runtime 只读，其余可写且有提示', () => {
    expect(isReadOnly('provider')).toBe(true)
    expect(isReadOnly('runtime')).toBe(true)
    expect(isReadOnly('override-log')).toBe(true)
    expect(isReadOnly('profile')).toBe(false)
    expect(saveHint('profile')).toContain('覆写')
  })
})
