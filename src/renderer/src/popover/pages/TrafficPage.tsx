/**
 * 流量统计子页面：时间范围 / 维度切换、总览、SVG 趋势图、排行与逐级明细、清空。
 * 数据从 IndexedDB（db.ts + dataUsage.ts）读取；写入由主代理挂载的 useTrafficLogger 负责。
 * 总览用 SWR refreshInterval 轮询：页面卸载自动停止，文档隐藏时也不会发请求。
 */
import './traffic.css'
import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import useSWR from 'swr'
import { calcTraffic } from '@renderer/utils/calc'
import {
  getDevicesByHost,
  getProxyStatsByHost,
  getSubStatsByHost,
  getTrafficOverview,
  type AggregatedData,
  type DataUsageType
} from '@renderer/utils/dataUsage'
import { db } from '@renderer/utils/db'
import { SubPage } from '../nav'
import { Cell, Empty, Group, Segmented } from '../components/ui'
import { usePopoverToast } from '../components/toast'
import { buildTrendChart } from '../logic/traffic'

type TimeRange = '1h' | '24h' | '7d' | '30d'

const TIME_RANGES: { value: TimeRange; label: string }[] = [
  { value: '1h', label: '1 小时' },
  { value: '24h', label: '24 小时' },
  { value: '7d', label: '7 天' },
  { value: '30d', label: '30 天' }
]

const VIEW_OPTIONS: { value: DataUsageType; label: string }[] = [
  { value: 'sourceIP', label: '设备' },
  { value: 'host', label: '域名' },
  { value: 'outbound', label: '代理' },
  { value: 'process', label: '进程' }
]

function getTimeRange(range: TimeRange): { start: number; end: number; bucketSizeMs: number } {
  const end = Date.now()
  const ms: Record<TimeRange, number> = {
    '1h': 60 * 60 * 1000,
    '24h': 24 * 60 * 60 * 1000,
    '7d': 7 * 24 * 60 * 60 * 1000,
    '30d': 30 * 24 * 60 * 60 * 1000
  }
  const bucket: Record<TimeRange, number> = {
    '1h': 5 * 60 * 1000,
    '24h': 60 * 60 * 1000,
    '7d': 6 * 60 * 60 * 1000,
    '30d': 24 * 60 * 60 * 1000
  }
  return { start: end - ms[range], end, bucketSizeMs: bucket[range] }
}

const TrendChart: React.FC<{ data: { timestamp: number; upload: number; download: number }[] }> = ({
  data
}) => {
  const { upPath, downPath, upAreaPath, downAreaPath } = useMemo(
    () => buildTrendChart(data, 336, 96),
    [data]
  )
  if (data.length === 0) {
    return (
      <div className="traffic-chart">
        <Empty>暂无流量数据</Empty>
      </div>
    )
  }
  return (
    <div className="traffic-chart">
      <div className="traffic-legend">
        <span>
          <i className="traffic-dot-up" />
          上传
        </span>
        <span>
          <i className="traffic-dot-down" />
          下载
        </span>
      </div>
      <svg className="traffic-svg" viewBox="0 0 336 96" preserveAspectRatio="none">
        <path d={upAreaPath} fill="rgba(40,199,111,0.14)" />
        <path d={downAreaPath} fill="rgba(41,151,255,0.14)" />
        <path
          d={upPath}
          fill="none"
          stroke="#28c76f"
          strokeWidth="1.6"
          vectorEffect="non-scaling-stroke"
          strokeLinejoin="round"
        />
        <path
          d={downPath}
          fill="none"
          stroke="#2997ff"
          strokeWidth="1.6"
          vectorEffect="non-scaling-stroke"
          strokeLinejoin="round"
        />
      </svg>
    </div>
  )
}

const RankRow: React.FC<{
  row: AggregatedData
  selected: boolean
  onClick: () => void
}> = ({ row, selected, onClick }) => (
  <div className={`traffic-rank ${selected ? 'sel' : ''}`} onClick={onClick} role="button">
    <div className="traffic-rank-head">
      <span className="traffic-rank-label" title={row.label}>
        {row.label}
      </span>
      <span className="traffic-rank-total">{calcTraffic(row.total)}</span>
    </div>
    <div className="traffic-rank-sub">
      ↑ {calcTraffic(row.upload)} · ↓ {calcTraffic(row.download)} · {row.count} 次
    </div>
  </div>
)

const SubRow: React.FC<{
  label: string
  total: number
  upload: number
  download: number
  count: number
  expanded: boolean
  onClick: () => void
}> = ({ label, total, upload, download, count, expanded, onClick }) => (
  <div className={`traffic-sub ${expanded ? 'sel' : ''}`} onClick={onClick} role="button">
    <span style={{ color: 'var(--text3)', width: 10 }}>{expanded ? '▾' : '▸'}</span>
    <span className="traffic-sub-label" title={label}>
      {label}
    </span>
    <span className="traffic-sub-meta">
      ↑ {calcTraffic(upload)} · ↓ {calcTraffic(download)} · ×{count}
    </span>
    <span className="traffic-sub-total">{calcTraffic(total)}</span>
  </div>
)

const TrafficPage: React.FC = () => {
  const showToast = usePopoverToast()
  const [timeRange, setTimeRange] = useState<TimeRange>('24h')
  const [activeView, setActiveView] = useState<DataUsageType>('host')
  const [selectedRow, setSelectedRow] = useState<string | null>(null)
  const [subStats, setSubStats] = useState<AggregatedData[]>([])
  const [proxyStatsMap, setProxyStatsMap] = useState<Record<string, AggregatedData[]>>({})
  const [selectedSubRow, setSelectedSubRow] = useState<string | null>(null)
  const [detailLoading, setDetailLoading] = useState(false)
  const [expandingKey, setExpandingKey] = useState<string | null>(null)
  const detailLoadIdRef = useRef(0)

  // 总览轮询：SWR 在页面卸载 / 文档隐藏时自动停止
  const {
    data: overview,
    isLoading,
    mutate
  } = useSWR(
    ['trafficOverview', activeView, timeRange],
    ([, view, range]) => {
      const { start, end, bucketSizeMs } = getTimeRange(range)
      return getTrafficOverview(view, start, end, bucketSizeMs)
    },
    { refreshInterval: 5000, revalidateOnFocus: false }
  )

  const rankings = useMemo(() => overview?.rankings ?? [], [overview])
  const trendData = useMemo(() => overview?.trend ?? [], [overview])
  const totalStats = useMemo(
    () =>
      rankings.reduce(
        (acc, r) => ({
          upload: acc.upload + r.upload,
          download: acc.download + r.download,
          total: acc.total + r.total,
          count: acc.count + r.count
        }),
        { upload: 0, download: 0, total: 0, count: 0 }
      ),
    [rankings]
  )

  // 切换时间范围或维度时清空展开的明细（轮询刷新不清空，和旧页面一致）
  useEffect(() => {
    setSelectedRow(null)
    setSubStats([])
    setProxyStatsMap({})
    setSelectedSubRow(null)
  }, [activeView, timeRange])

  const handleSelectRow = useCallback(
    async (label: string): Promise<void> => {
      if (selectedRow === label) {
        detailLoadIdRef.current += 1
        setDetailLoading(false)
        setSelectedRow(null)
        setSubStats([])
        setProxyStatsMap({})
        setSelectedSubRow(null)
        return
      }
      setSelectedRow(label)
      setSelectedSubRow(null)
      setProxyStatsMap({})
      const detailLoadId = ++detailLoadIdRef.current
      setDetailLoading(true)
      try {
        const { start, end } = getTimeRange(timeRange)
        const subs =
          activeView === 'host'
            ? await getDevicesByHost(label, start, end)
            : await getSubStatsByHost(activeView, label, start, end)
        if (detailLoadId === detailLoadIdRef.current) {
          setSubStats(subs)
        }
      } catch (e) {
        console.error('[popover] load sub stats failed', e)
      } finally {
        if (detailLoadId === detailLoadIdRef.current) {
          setDetailLoading(false)
        }
      }
    },
    [selectedRow, activeView, timeRange]
  )

  const handleSubRowClick = useCallback(
    async (parentLabel: string, subLabel: string): Promise<void> => {
      const compositeKey = `${parentLabel}:${subLabel}`
      if (selectedSubRow === compositeKey) {
        setSelectedSubRow(null)
        return
      }
      setSelectedSubRow(compositeKey)
      if (proxyStatsMap[compositeKey]) return
      setExpandingKey(compositeKey)
      try {
        const { start, end } = getTimeRange(timeRange)
        const proxies = await getProxyStatsByHost(activeView, parentLabel, subLabel, start, end)
        setProxyStatsMap((prev) => ({ ...prev, [compositeKey]: proxies }))
      } catch (e) {
        console.error('[popover] load proxy stats failed', e)
      } finally {
        setExpandingKey((current) => (current === compositeKey ? null : current))
      }
    },
    [selectedSubRow, proxyStatsMap, activeView, timeRange]
  )

  const handleClearAll = useCallback(async (): Promise<void> => {
    if (!window.confirm('确定要清空所有流量统计数据吗？此操作不可恢复。')) return
    try {
      await db.clearAll()
      await mutate()
      showToast('已清空')
    } catch (e) {
      showToast('清空失败：' + String(e))
    }
  }, [mutate, showToast])

  return (
    <SubPage
      title="流量统计"
      action={
        <button className="danger" onClick={() => void handleClearAll()}>
          清空
        </button>
      }
    >
      <div style={{ display: 'flex', marginBottom: 8 }}>
        <Segmented value={timeRange} options={TIME_RANGES} onChange={setTimeRange} />
      </div>

      <Group title="总览">
        <Cell title="上传" value={calcTraffic(totalStats.upload)} />
        <Cell title="下载" value={calcTraffic(totalStats.download)} />
        <Cell title="总计" value={calcTraffic(totalStats.total)} />
        <Cell title="会话" value={String(totalStats.count)} />
      </Group>

      <Group title="维度">
        <Cell
          title="统计维度"
          right={<Segmented value={activeView} options={VIEW_OPTIONS} onChange={setActiveView} />}
        />
      </Group>

      <Group title="趋势">
        <TrendChart data={trendData} />
      </Group>

      <Group title="排行">
        {isLoading ? (
          <Empty>读取中…</Empty>
        ) : rankings.length === 0 ? (
          <Empty>暂无流量数据</Empty>
        ) : (
          rankings.map((row) => (
            <RankRow
              key={row.label}
              row={row}
              selected={selectedRow === row.label}
              onClick={() => void handleSelectRow(row.label)}
            />
          ))
        )}
      </Group>

      {selectedRow && (
        <Group title={selectedRow}>
          {detailLoading ? (
            <Empty>读取中…</Empty>
          ) : subStats.length === 0 ? (
            <Empty>暂无下级明细</Empty>
          ) : (
            subStats.map((sub) => {
              const compositeKey = `${selectedRow}:${sub.label}`
              const isExpanded = selectedSubRow === compositeKey
              const proxies = proxyStatsMap[compositeKey] ?? []
              return (
                <div key={sub.label}>
                  <SubRow
                    label={sub.label}
                    total={sub.total}
                    upload={sub.upload}
                    download={sub.download}
                    count={sub.count}
                    expanded={isExpanded}
                    onClick={() => void handleSubRowClick(selectedRow, sub.label)}
                  />
                  {isExpanded && (
                    <div className="traffic-proxy">
                      {expandingKey === compositeKey ? (
                        <div className="empty" style={{ padding: '8px 0' }}>
                          读取中…
                        </div>
                      ) : proxies.length === 0 ? (
                        <div className="empty" style={{ padding: '8px 0' }}>
                          暂无下级明细
                        </div>
                      ) : (
                        proxies.map((proxy) => (
                          <div className="traffic-proxy-item" key={proxy.label}>
                            <div className="traffic-proxy-head">
                              <span className="traffic-proxy-label" title={proxy.label}>
                                {proxy.label}
                              </span>
                              <span className="traffic-proxy-total">
                                {calcTraffic(proxy.total)}
                              </span>
                            </div>
                            <div className="traffic-proxy-sub">
                              ↑ {calcTraffic(proxy.upload)} · ↓ {calcTraffic(proxy.download)} · ×
                              {proxy.count}
                            </div>
                          </div>
                        ))
                      )}
                    </div>
                  )}
                </div>
              )
            })
          )}
        </Group>
      )}
    </SubPage>
  )
}

export default TrafficPage
