/**
 * 日志页纯逻辑：级别归类 / 级别过滤 / 文本过滤 / 保留最近 N 条（环形截断）。
 *
 * 输入 `IMihomoLogInfo`（全局类型 `LogLevel`），页面只消费这些纯函数。
 */

/** 日志过滤级别。`debug` / `silent` 归入「全部」。 */
export type LogFilterLevel = 'all' | 'info' | 'warning' | 'error'

/** 页面渲染时用的级别归类（用于上色）。 */
export type LogLevelKind = 'error' | 'warning' | 'info' | 'other'

/** 保留的最大日志条数。 */
export const MAX_LOGS = 500

export function levelKind(type: string): LogLevelKind {
  if (type === 'error') return 'error'
  if (type === 'warning') return 'warning'
  if (type === 'info') return 'info'
  return 'other'
}

/** 过滤级别是否命中某条日志。 */
export function matchesLevel(type: string, filter: LogFilterLevel): boolean {
  if (filter === 'all') return true
  if (filter === 'info') return type === 'info'
  if (filter === 'warning') return type === 'warning'
  if (filter === 'error') return type === 'error'
  return true
}

/** 同时按级别与文本过滤。 */
export function filterLogs(
  logs: IMihomoLogInfo[],
  level: LogFilterLevel,
  query: string
): IMihomoLogInfo[] {
  const q = query.trim().toLowerCase()
  return logs.filter((log) => {
    if (!matchesLevel(log.type, level)) return false
    if (q === '') return true
    if (log.payload.toLowerCase().includes(q)) return true
    if (log.type.toLowerCase().includes(q)) return true
    return false
  })
}

/** 追加日志并保留最近 MAX_LOGS 条（超出部分从头截断）。 */
export function appendLogs(
  current: IMihomoLogInfo[],
  incoming: IMihomoLogInfo[]
): IMihomoLogInfo[] {
  const next = current.concat(incoming)
  if (next.length <= MAX_LOGS) return next
  return next.slice(next.length - MAX_LOGS)
}
