/**
 * 展示用格式化纯逻辑：速率、内核运行时长。
 */

/** 字节/秒 → 紧凑速率文案（如 "12.4K"、"1.8M"、"0 B/s"）。 */
/** 速率带单位，例如 228 B/s、12.4 KB/s、1.8 MB/s。 */
export function formatSpeed(bytesPerSec: number): string {
  if (!isFinite(bytesPerSec) || bytesPerSec < 0) return '0 B/s'
  if (bytesPerSec < 1024) return `${Math.round(bytesPerSec)} B/s`
  const kb = bytesPerSec / 1024
  if (kb < 1024) return trim(kb) + ' KB/s'
  const mb = kb / 1024
  if (mb < 1024) return trim(mb) + ' MB/s'
  const gb = mb / 1024
  return trim(gb) + ' GB/s'
}

function trim(n: number): string {
  if (n >= 100) return Math.round(n).toString()
  if (n >= 10) return n.toFixed(1)
  return n.toFixed(1)
}

/** 秒 → "H:MM:SS"（超过 1 小时）或 "M:SS"（不足 1 小时）。 */
export function formatUptime(secs: number): string {
  const s = Math.max(0, Math.floor(secs))
  const h = Math.floor(s / 3600)
  const m = Math.floor((s % 3600) / 60)
  const ss = s % 60
  const mm = m.toString().padStart(2, '0')
  const sss = ss.toString().padStart(2, '0')
  return h > 0 ? `${h}:${mm}:${sss}` : `${m}:${sss}`
}
