/**
 * 连接子页面：实时列出内核活动连接，支持搜索过滤、单条关闭与全部关闭。
 *
 * 连接流高频推送，handler 只更新 ref，用 500ms 定时器合并 setState，避免每条都重渲染。
 */
import React, { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Virtuoso } from 'react-virtuoso'
import { useStreamSubscription } from '@renderer/hooks/use-stream-subscription'
import { on as ipcOn, removeListener as ipcRemoveListener } from '@renderer/utils/bridge'
import { mihomoCloseAllConnections, mihomoCloseConnection } from '@renderer/utils/ipc'
import { Empty, SearchBox } from '../components/ui'
import { SubPage, usePopoverNav } from '../nav'
import { formatSpeed } from '../logic/format'
import { buildRows, filterConnections, sortByStartDesc, withSpeeds } from '../logic/connections'
import type { ConnectionRow } from '../logic/connections'

const THROTTLE_MS = 500

const ConnectionRowView = memo(function ConnectionRowView({
  row,
  onClose
}: {
  row: ConnectionRow
  onClose: (id: string) => void
}) {
  const { push } = usePopoverNav()
  return (
    <div
      style={{
        display: 'flex',
        alignItems: 'center',
        gap: 10,
        padding: '0 11px',
        minHeight: 44
      }}
      className="cell static"
    >
      <span className="t" style={{ minWidth: 0 }}>
        {row.host}
        <span className="sub">
          {row.process || '—'} · {row.chain || '—'} · ↑ {formatSpeed(row.uploadSpeed)} ↓{' '}
          {formatSpeed(row.downloadSpeed)}
        </span>
      </span>
      {row.target && (
        <button
          className="link-btn"
          onClick={() => {
            sessionStorage.setItem('routingTarget', row.target)
            push('routing')
          }}
        >
          分流
        </button>
      )}
      <button className="link-btn danger" onClick={() => onClose(row.id)} aria-label="关闭连接">
        ✕
      </button>
    </div>
  )
})

const ConnectionsPage: React.FC = () => {
  useStreamSubscription('connections')
  const [rows, setRows] = useState<ConnectionRow[]>([])
  const [query, setQuery] = useState('')
  const rowsRef = useRef<ConnectionRow[]>([])
  const totalsRef = useRef(new Map<string, { up: number; down: number }>())
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  const scheduleFlush = useCallback(() => {
    if (timerRef.current) return
    timerRef.current = setTimeout(() => {
      timerRef.current = null
      setRows([...rowsRef.current])
    }, THROTTLE_MS)
  }, [])

  useEffect(() => {
    const handler = (_e: unknown, ...args: unknown[]): void => {
      const info = args[0] as IMihomoConnectionsInfo | undefined
      const conns = info?.connections
      if (!Array.isArray(conns)) return
      const { rows: next, totals } = withSpeeds(
        sortByStartDesc(buildRows(conns)),
        conns,
        totalsRef.current
      )
      totalsRef.current = totals
      rowsRef.current = next
      scheduleFlush()
    }
    ipcOn('mihomoConnections', handler)
    return () => {
      ipcRemoveListener('mihomoConnections', handler)
      if (timerRef.current) {
        clearTimeout(timerRef.current)
        timerRef.current = null
      }
    }
  }, [scheduleFlush])

  const filtered = useMemo(() => filterConnections(rows, query), [rows, query])

  const closeOne = useCallback((id: string) => {
    mihomoCloseConnection(id).catch((e) => console.error('[popover] close connection failed', e))
  }, [])

  const closeAll = useCallback(() => {
    mihomoCloseAllConnections().catch((e) => console.error('[popover] close all failed', e))
  }, [])

  return (
    <SubPage
      title="连接"
      action={
        <button className="danger" onClick={closeAll}>
          全部关闭
        </button>
      }
      noScroll
    >
      <SearchBox value={query} onChange={setQuery} placeholder="搜索主机 / 进程 / 规则 / 链路" />
      {filtered.length === 0 ? (
        <Empty>暂无连接</Empty>
      ) : (
        <Virtuoso
          style={{ flex: 1 }}
          data={filtered}
          computeItemKey={(_i, r) => r.id}
          itemContent={(_i, r) => <ConnectionRowView row={r} onClose={closeOne} />}
          components={{ Footer: () => <div style={{ height: 86 }} /> }}
        />
      )}
    </SubPage>
  )
}

export default ConnectionsPage
