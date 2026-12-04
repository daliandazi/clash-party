import React, { memo, useMemo, useState } from 'react'
import { DEFAULT_DELAY_REGIONS } from '@renderer/utils/delay-order'
import { qualityLabel } from '../logic/network'
import { filterProxyNodes, groupNodesByRegion } from '../logic/groups'
import { nodeDisplay, regionFlag, stripLeadingEmoji } from '../logic/flags'
import { formatUptime } from '../logic/format'
import TrafficText from '../components/traffic-text'
import Sparkline from '../components/sparkline'
import { BoltIcon, CheckIcon, PowerIcon } from '../components/icons'
import { usePopoverToast } from '../components/toast'
import type { OutboundMode, PopoverConnection } from '../use-connection'
import { usePopoverTun } from '../use-tun'
import type { PopoverNode } from '../logic/groups'

const MODES: OutboundMode[] = ['rule', 'global', 'direct']
const MODE_LABEL: Record<OutboundMode, string> = {
  rule: '规则',
  global: '全局',
  direct: '直连'
}

interface ConnectTabProps {
  conn: PopoverConnection
}

const NodeRow = memo(function NodeRow({
  node,
  flag,
  label,
  selected,
  testing
}: {
  node: PopoverNode
  flag: string
  label: string
  selected: boolean
  /** 本轮测速中、还没出结果（显示闪烁占位，出结果后变成数字）。 */
  testing: boolean
}) {
  const delay = node.delay
  if (testing) {
    return (
      <div className={`row ${selected ? 'sel' : ''}`}>
        <span className="f">{flag}</span>
        <span className="n">{label}</span>
        <span className="dot wait" />
        <span className="ms wait">
          <span className="shimmer" />
        </span>
        <span className="check">{selected ? <CheckIcon size={13} /> : null}</span>
      </div>
    )
  }
  // < 0 未测速：灰色「—」，不当成超时
  const level =
    delay < 0 ? 'wait' : delay === 0 ? 'bad' : delay < 150 ? 'good' : delay < 300 ? 'mid' : 'bad'
  const ms = delay < 0 ? '—' : delay === 0 ? '超时' : `${delay} ms`
  return (
    <div className={`row ${selected ? 'sel' : ''}`}>
      <span className="f">{flag}</span>
      <span className="n">{label}</span>
      <span className={`dot ${level}`} />
      <span className={`ms ${level}`}>{ms}</span>
      <span className="check">{selected ? <CheckIcon size={13} /> : null}</span>
    </div>
  )
})

const ConnectTab: React.FC<ConnectTabProps> = ({ conn }) => {
  const [showDead, setShowDead] = useState(false)
  const { tunEnabled, busy: tunBusy, toggleTun } = usePopoverTun()
  const showToast = usePopoverToast()

  const {
    connected,
    mode,
    modeLabel,
    primary,
    selectedName,
    selectedDelay,
    selectedTesting,
    delayMap,
    pending,
    progress,
    regionFilter,
    setRegionFilter,
    history,
    uptime,
    switchPower,
    switchMode,
    selectNode,
    retestCurrent,
    testAll
  } = conn

  // 主组真实节点（过滤订阅信息伪节点与子组），并叠加测速结果。
  const nodes: PopoverNode[] = useMemo(() => {
    if (!primary) return []
    return filterProxyNodes(primary.all).map((n) => {
      const merged = delayMap[n.name]
      return merged !== undefined ? { ...n, delay: merged } : n
    })
  }, [primary, delayMap])

  const grouped = useMemo(
    () => groupNodesByRegion(nodes, DEFAULT_DELAY_REGIONS, selectedName, showDead),
    [nodes, selectedName, showDead]
  )

  // 地区 chips：全部 + 有节点的地区（含可用计数）。
  const chips = useMemo(
    () =>
      grouped.groups.map((g) => ({
        id: g.region.id,
        name: g.region.name,
        flag: regionFlag(g.region.id),
        count: g.visibleCount
      })),
    [grouped]
  )

  const selectedRegion = grouped.groups.find((g) => g.nodes.some((n) => n.name === selectedName))
  const nowDisplay = nodeDisplay(selectedName, selectedRegion?.region.id)

  // 记住的地区在当前订阅里没有节点（换了订阅等）时按「全部」显示
  const activeRegion =
    regionFilter !== 'all' && grouped.groups.some((g) => g.region.id === regionFilter)
      ? regionFilter
      : 'all'
  const visibleGroups =
    activeRegion === 'all'
      ? grouped.groups
      : grouped.groups.filter((g) => g.region.id === activeRegion)

  const handleSelect = async (name: string): Promise<void> => {
    await selectNode(name)
    showToast(`已切换到 ${name}`)
  }

  return (
    <>
      <div className="head">
        <button className="power" onClick={() => switchPower(!connected)} aria-label="连接开关">
          <PowerIcon />
        </button>
        <div className="state">{connected ? '已连接' : '未连接'}</div>
        <div className="state-sub">
          {connected ? `${modeLabel}模式 · ${formatUptime(uptime)}` : '轻点以连接'}
        </div>
        <button
          className={`tun-pill ${tunEnabled ? 'on' : ''}`}
          onClick={() => void toggleTun()}
          disabled={tunBusy}
          title="虚拟网卡（TUN）：接管所有应用的流量，包括不走系统代理的终端、游戏等"
        >
          <span className="tun-dot" />
          虚拟网卡 {tunEnabled ? '已开' : '已关'}
        </button>
        <div className="seg">
          <span
            className="thumb"
            style={{ transform: `translateX(${MODES.indexOf(mode) * 100}%)` }}
          />
          {MODES.map((m) => (
            <button key={m} className={m === mode ? 'on' : ''} onClick={() => switchMode(m)}>
              {MODE_LABEL[m]}
            </button>
          ))}
        </div>
      </div>

      <div className="now" onClick={retestCurrent}>
        <div className="now-row">
          <span className="fl">{nowDisplay.flag}</span>
          <div className="now-info">
            <div className="now-label">
              {stripLeadingEmoji(primary?.name ?? '节点选择')} ·{' '}
              {selectedRegion?.region.name ?? '其他'}
            </div>
            <div className="now-name">{nowDisplay.label}</div>
          </div>
          <div>
            {!connected ? (
              <div className="big-ms">—</div>
            ) : selectedTesting ? (
              <div className="big-ms">
                <span className="shimmer" />
              </div>
            ) : selectedDelay < 0 ? (
              <div className="big-ms">—</div>
            ) : selectedDelay === 0 ? (
              <div className="big-ms">超时</div>
            ) : (
              <div className="big-ms">
                {selectedDelay}
                <small>ms</small>
              </div>
            )}
            <div className="q">
              {selectedTesting
                ? '测速中'
                : selectedDelay < 0
                  ? '未测速'
                  : qualityLabel(selectedDelay)}
            </div>
          </div>
        </div>
        <div className="now-row2">
          <Sparkline history={history} />
          <TrafficText />
        </div>
      </div>

      <div className="sec-head">
        <h2>节点</h2>
        {/* 测速按钮本身就是进度条：测速中从左往右填充，文字显示 已完成/总数 */}
        <button
          className={`pill-btn test-btn ${progress ? 'testing' : ''}`}
          disabled={!!progress}
          onClick={() => void testAll(activeRegion === 'all' ? undefined : activeRegion)}
          aria-live="polite"
          style={
            progress
              ? {
                  ['--p' as never]: `${(progress.done / Math.max(1, progress.total)) * 100}%`
                }
              : undefined
          }
        >
          <span className="fill" aria-hidden />
          <span className="label">
            <BoltIcon />
            {progress
              ? `测速 ${progress.done}/${progress.total}`
              : activeRegion === 'all'
                ? '测速'
                : '测速 · 本地区优先'}
          </span>
        </button>
      </div>
      <div className="chips">
        <button
          className={`chip ${activeRegion === 'all' ? 'on' : ''}`}
          onClick={() => setRegionFilter('all')}
        >
          全部
        </button>
        {chips.map((c) => (
          <button
            key={c.id}
            className={`chip ${activeRegion === c.id ? 'on' : ''}`}
            onClick={() => setRegionFilter(c.id)}
          >
            {c.flag} {c.name} <b>{c.count}</b>
          </button>
        ))}
      </div>
      <div>
        {visibleGroups.map((g) => {
          const best = g.nodes
            .filter((n) => n.delay > 0)
            .reduce((m, n) => Math.min(m, n.delay), Infinity)
          return (
            <div key={g.region.id}>
              <div className="rg-head">
                <span className="t">
                  {regionFlag(g.region.id)} {g.region.name}
                </span>
                <span className="m">
                  {g.visibleCount} 可用
                  {isFinite(best) ? ` · 最快 ${best} ms` : ''}
                </span>
              </div>
              <div className="list">
                {g.nodes.map((n) => {
                  const d = nodeDisplay(n.name, g.region.id)
                  return (
                    <div key={n.name} onClick={() => handleSelect(n.name)}>
                      <NodeRow
                        node={n}
                        flag={d.flag}
                        label={d.label}
                        selected={n.name === selectedName}
                        testing={pending.has(n.name)}
                      />
                    </div>
                  )
                })}
              </div>
            </div>
          )
        })}
        {(grouped.totalDead > 0 || showDead) && (
          <button className="note note-btn" onClick={() => setShowDead((v) => !v)}>
            {showDead ? '收起超时节点' : `${grouped.totalDead} 个超时节点已隐藏 · 显示`}
          </button>
        )}
      </div>
    </>
  )
}

export default memo(ConnectTab)
