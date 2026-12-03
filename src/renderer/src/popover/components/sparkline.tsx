import React, { memo, useMemo } from 'react'

/** 延迟历史曲线（填充 + 描边 + 超时红点），配色跟随 --tone。 */
const Sparkline: React.FC<{ history: number[] }> = ({ history }) => {
  const { d, points } = useMemo(() => {
    const H = 22
    const W = 200
    if (history.length === 0) {
      return { d: '', points: [] as { x: number; y: number; timeout: boolean }[] }
    }
    const max = Math.max(...history, 120) * 1.15
    const pts = history.map((v, i) => ({
      x: (i / (history.length - 1)) * W,
      y: v === 0 ? H - 2 : H - 2 - (v / max) * (H - 5),
      timeout: v === 0
    }))
    const d = pts.map((p, i) => (i ? 'L' : 'M') + p.x.toFixed(1) + ' ' + p.y.toFixed(1)).join(' ')
    return { d, points: pts }
  }, [history])

  if (!d) return <svg className="spark" viewBox="0 0 200 22" preserveAspectRatio="none" />

  return (
    <svg className="spark" viewBox="0 0 200 22" preserveAspectRatio="none">
      <defs>
        <linearGradient id="spark-g" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="var(--tone)" stopOpacity="0.25" />
          <stop offset="1" stopColor="var(--tone)" stopOpacity="0" />
        </linearGradient>
      </defs>
      <path d={`${d} L200 22 L0 22Z`} fill="url(#spark-g)" />
      <path
        d={d}
        fill="none"
        stroke="var(--tone)"
        strokeWidth="1.6"
        vectorEffect="non-scaling-stroke"
        strokeLinejoin="round"
      />
      {points
        .filter((p) => p.timeout)
        .map((p, i) => (
          <circle key={i} cx={p.x} cy={p.y} r="1.8" fill="var(--red)" />
        ))}
    </svg>
  )
}

export default memo(Sparkline)
