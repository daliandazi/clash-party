import { it, expect } from 'vitest'
import { applyRouting } from './routing'
it('应用代理失败后恢复旧名单，撤销本次新增并重新加载', async () => {
  const writes: unknown[] = []
  let reloads = 0
  let attempts = 0
  await expect(
    applyRouting(
      { 'a.com': 'direct' },
      { 'a.com': 'proxy', 'b.com': 'direct' },
      async (d) => {
        writes.push(d)
      },
      async () => {
        reloads++
      },
      async () => {
        if (++attempts === 1) throw Error('代理失败')
      }
    )
  ).rejects.toThrow('代理失败')
  expect(writes).toEqual([
    { 'a.com': 'proxy', 'b.com': 'direct' },
    { 'a.com': 'direct', 'b.com': 'off' }
  ])
  expect(reloads).toBe(2)
  expect(attempts).toBe(2)
})
