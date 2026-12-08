/**
 * 覆写页纯逻辑：名称 / 类型标签 / 更新时间文案，以及导入 URL 时的名称推断。
 * 与旧主窗口 pages/override.tsx 的 URL 导入规则保持一致。
 */

/** 覆写类型标签：旧界面显示 YAML / JavaScript。 */
export function overrideTypeLabel(ext: IOverrideItem['ext']): string {
  return ext === 'yaml' ? 'YAML' : 'JavaScript'
}

/** 远端覆写的更新时间文案（无更新时间为空串）。 */
export function overrideUpdatedText(updated: number, now: number): string {
  if (!updated) return ''
  const diff = Math.max(0, now - updated)
  const MINUTE = 60 * 1000
  const HOUR = 60 * MINUTE
  const DAY = 24 * HOUR
  if (diff < MINUTE) return '刚刚'
  if (diff < HOUR) return `${Math.floor(diff / MINUTE)} 分钟前`
  if (diff < DAY) return `${Math.floor(diff / HOUR)} 小时前`
  return `${Math.floor(diff / DAY)} 天前`
}

/**
 * 从导入 URL 推断名称与扩展名：取 pathname 最后一段并解码，.js 结尾判为脚本。
 * 解析失败返回 null（调用方负责提示错误）。
 */
export function overrideImportFromUrl(url: string): {
  name?: string
  ext: 'js' | 'yaml'
} | null {
  try {
    const urlObj = new URL(url)
    const name = urlObj.pathname.split('/').pop()
    return {
      name: name ? decodeURIComponent(name) : undefined,
      ext: urlObj.pathname.endsWith('.js') ? 'js' : 'yaml'
    }
  } catch {
    return null
  }
}
