type List = Record<string, RoutingMode>
export async function applyRouting(
  previous: List,
  next: List,
  write: (data: List) => Promise<void>,
  reload: () => Promise<void>,
  refresh?: () => Promise<void>
): Promise<void> {
  const restore = { ...previous }
  for (const key of Object.keys(next)) if (!Object.hasOwn(previous, key)) restore[key] = 'off'
  await write(next)
  try {
    await reload()
    await refresh?.()
  } catch (error) {
    try {
      await write(restore)
      await reload()
      await refresh?.()
    } catch (rollback) {
      throw Error(`${error}；恢复失败：${rollback}`)
    }
    throw error
  }
}
