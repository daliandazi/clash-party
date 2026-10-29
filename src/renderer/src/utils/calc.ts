export function calcTraffic(byte: number): string {
  if (byte < 1024) return `${formatNumString(byte)} B`
  byte /= 1024
  if (byte < 1024) return `${formatNumString(byte)} KB`
  byte /= 1024
  if (byte < 1024) return `${formatNumString(byte)} MB`
  byte /= 1024
  if (byte < 1024) return `${formatNumString(byte)} GB`
  byte /= 1024
  if (byte < 1024) return `${formatNumString(byte)} TB`
  byte /= 1024
  if (byte < 1024) return `${formatNumString(byte)} PB`
  byte /= 1024
  if (byte < 1024) return `${formatNumString(byte)} EB`
  byte /= 1024
  if (byte < 1024) return `${formatNumString(byte)} ZB`
  byte /= 1024
  return `${formatNumString(byte)} YB`
}

function formatNumString(num: number): string {
  let str = num.toFixed(2)
  if (str.length <= 5) return str
  if (str.length === 6) {
    str = num.toFixed(1)
    return str
  } else {
    str = Math.round(num).toString()
    return str
  }
}

export function calcPercent(
  upload: number | undefined,
  download: number | undefined,
  total: number | undefined
): number {
  // 用量未知时返回 0。原来返回 100，把「没拿到数据」画成了「配额已用尽」的
  // 满格条——既是错的信息，也让一个次要读数变成整屏最亮的元素。
  if (!total) return 0
  return Math.min(100, Math.round((((upload ?? 0) + (download ?? 0)) / total) * 100))
}
