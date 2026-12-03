/**
 * 订阅页纯逻辑：流量余量圆环色调、订阅概要、剩余天数、相对更新时间。
 */

export type SubscriptionTone = 'good' | 'mid' | 'bad'

/** 快到期或流量快用完时变橙/红，其余用强调色（good）。 */
export function subscriptionTone(remainRatio: number, daysLeft: number): SubscriptionTone {
  if (daysLeft <= 3 || remainRatio < 0.1) return 'bad'
  if (daysLeft <= 14 || remainRatio < 0.2) return 'mid'
  return 'good'
}

export interface SubscriptionSummary {
  /** 剩余流量（GB）。 */
  remainGB: number
  totalGB: number
  /** 剩余天数；无到期时间（expire 缺失或为 0）时为 null。 */
  daysLeft: number | null
  /** 相对更新时间文本，如「2 小时前」。 */
  updatedText: string
  /** 剩余 / 总量比例（0~1），总量未知时为 0。 */
  remainRatio: number
}

const GB = 1024 * 1024 * 1024
const MINUTE = 60 * 1000
const HOUR = 60 * MINUTE
const DAY = 24 * HOUR

/** 距上一次更新的相对时间文案（确定性纯函数，便于单测）。 */
function relativeText(updatedMs: number, now: number): string {
  const diff = now - updatedMs
  if (diff < MINUTE) return '刚刚'
  if (diff < HOUR) return `${Math.floor(diff / MINUTE)} 分钟前`
  if (diff < DAY) return `${Math.floor(diff / HOUR)} 小时前`
  return `${Math.floor(diff / DAY)} 天前`
}

/**
 * 从订阅项（含 extra 流量信息与 updated 时间戳）汇总展示数据。
 * 剩余按「总量 − 已上传 − 已下载」计算；到期时间取 extra.expire（unix 秒）。
 */
export function subscriptionSummary(profileItem: IProfileItem, now: number): SubscriptionSummary {
  const extra = profileItem.extra
  const total = extra?.total ?? 0
  const used = (extra?.upload ?? 0) + (extra?.download ?? 0)
  const remain = Math.max(0, total - used)

  const expire = extra?.expire ?? 0
  const daysLeft = expire > 0 ? Math.max(0, Math.ceil((expire * 1000 - now) / DAY)) : null

  const updatedText = profileItem.updated ? relativeText(profileItem.updated, now) : ''

  return {
    remainGB: remain / GB,
    totalGB: total / GB,
    daysLeft,
    updatedText,
    remainRatio: total > 0 ? remain / total : 0
  }
}
