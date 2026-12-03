/**
 * 连接页纯逻辑：网络状况色调与质量文案。
 *
 * 与设计稿 docs/design/tray-popover-demo.html 里的 level / QUALITY 保持一致：
 * 超时（delay === 0）归为「差」，150ms 以内「好」，300ms 以内「中」，其余「差」。
 */

export type NetworkTone = 'good' | 'mid' | 'bad' | 'off'

/** 网络状况色调：未连接永远 off；超时按 bad 处理。 */
export function networkTone(delay: number, connected: boolean): NetworkTone {
  if (!connected) return 'off'
  if (delay <= 0) return 'bad'
  if (delay < 150) return 'good'
  if (delay < 300) return 'mid'
  return 'bad'
}

/** 延迟对应的质量文案（中文）。 */
export function qualityLabel(delay: number): string {
  if (delay <= 0) return '不可用'
  if (delay < 100) return '极佳'
  if (delay < 150) return '良好'
  if (delay < 300) return '一般'
  return '较差'
}
