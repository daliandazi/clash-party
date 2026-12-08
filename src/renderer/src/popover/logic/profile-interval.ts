import { isValidCron } from 'cron-validator'

/**
 * 订阅「更新间隔」字段解析：纯数字按分钟，合法的 5 段 Cron 按字符串保留。
 * 与旧 edit-info-modal.tsx 的校验规则一致（秒级 6 段 Cron 不接受）。
 */

export interface IntervalParseResult {
  /** 解析成功时返回数字（分钟）或 Cron 字符串；空输入表示清空。 */
  value?: number | string
  ok: boolean
}

export function parseProfileInterval(raw: string): IntervalParseResult {
  const trimmed = raw.trim()
  if (trimmed === '') return { value: undefined, ok: true }
  if (/^\d+$/.test(trimmed)) {
    return { value: parseInt(trimmed, 10) || 0, ok: true }
  }
  if (isValidCron(trimmed, { seconds: false })) {
    return { value: trimmed, ok: true }
  }
  return { ok: false }
}

export interface IntervalHint {
  text: string
  invalid: boolean
}

/** 输入框下方的动态提示，和旧编辑信息弹窗保持一致。 */
export function describeProfileInterval(raw: string): IntervalHint {
  const trimmed = raw.trim()
  if (trimmed === '') {
    return { text: '以分钟为单位的定时间隔，或 Cron 表达式', invalid: false }
  }
  if (/^\d+$/.test(trimmed)) {
    return { text: '以分钟为单位的定时间隔', invalid: false }
  }
  if (isValidCron(trimmed, { seconds: false })) {
    return { text: '有效的 Cron 表达式', invalid: false }
  }
  return { text: '请输入数字或合法的 Cron 表达式', invalid: true }
}
