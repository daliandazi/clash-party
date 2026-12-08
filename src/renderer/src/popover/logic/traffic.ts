/**
 * 流量趋势图纯逻辑：把按时间桶聚合好的数据点转成 SVG 折线路径。
 * 上传/下载各一条线（上传绿、下载蓝），只在这里算坐标，方便 vitest 覆盖。
 */

export interface TrafficTrendPoint {
  timestamp: number
  upload: number
  download: number
}

export interface TrendChart {
  upPath: string
  downPath: string
  upAreaPath: string
  downAreaPath: string
  max: number
}

function linePath(points: { x: number; y: number }[]): string {
  return points.map((p, i) => `${i === 0 ? 'M' : 'L'}${p.x.toFixed(1)} ${p.y.toFixed(1)}`).join(' ')
}

/**
 * 生成上下行折线。高度方向上下各留 pad 像素，宽度按数据点均分。
 * 数据点为空或只有一个点时也能安全返回（平线/单点线）。
 */
export function buildTrendChart(
  data: TrafficTrendPoint[],
  width: number,
  height: number,
  pad = 4
): TrendChart {
  if (data.length === 0) {
    return { upPath: '', downPath: '', upAreaPath: '', downAreaPath: '', max: 0 }
  }
  const usable = Math.max(1, height - pad * 2)
  const max = Math.max(1, ...data.flatMap((d) => [d.upload, d.download]))
  const xs = data.map((_, i) => (data.length === 1 ? 0 : (i / (data.length - 1)) * width))
  const y = (v: number): number => pad + usable - (v / max) * usable

  const up = data.map((d, i) => ({ x: xs[i], y: y(d.upload) }))
  const down = data.map((d, i) => ({ x: xs[i], y: y(d.download) }))

  const upPath = linePath(up)
  const downPath = linePath(down)
  const close = (d: string): string =>
    `${d} L${width.toFixed(1)} ${height.toFixed(1)} L0 ${height.toFixed(1)}Z`
  return {
    upPath,
    downPath,
    upAreaPath: upPath ? close(upPath) : '',
    downAreaPath: downPath ? close(downPath) : '',
    max
  }
}
