/**
 * 日志子页面：实时列出内核日志，支持级别分段过滤、文本搜索、暂停/继续与清空。
 *
 * 日志流高频推送，handler 只更新 ref，用 500ms 定时器合并 setState。
 */
import React, { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Virtuoso } from 'react-virtuoso'
import { useStreamSubscription } from '@renderer/hooks/use-stream-subscription'
import { on as ipcOn, removeListener as ipcRemoveListener } from '@renderer/utils/bridge'
import { SubPage } from '../nav'
import { Empty, SearchBox, Segmented } from '../components/ui'
import { appendLogs, filterLogs, levelKind } from '../logic/logs'
import type { LogFilterLevel, LogLevelKind } from '../logic/logs'

const THROTTLE_MS = 500

const LEVEL_OPTIONS: { value: LogFilterLevel; label: string }[] = [
  { value: 'all', label: '全部' },
  { value: 'info', label: 'info' },
  { value: 'warning', label: 'warning' },
  { value: 'error', label: 'error' }
]

const LEVEL_COLOR: Record<LogLevelKind, string> = {
  error: 'var(--red)',
  warning: 'var(--orange)',
  info: 'var(--text2)',
  other: 'var(--text2)'
}

const LogRowView = memo(function LogRowView({ log }: { log: IMihomoLogInfo }) {
  return (
    <div
      className="mono"
      style={{
        color: LEVEL_COLOR[levelKind(log.type)],
        padding: '2px 4px',
        whiteSpace: 'pre-wrap',
        wordBreak: 'break-all'
      }}
    >
      {log.payload}
    </div>
  )
})

const LogsPage: React.FC = () => {
  useStreamSubscription('logs')
  const [logs, setLogs] = useState<IMihomoLogInfo[]>([])
  const [level, setLevel] = useState<LogFilterLevel>('all')
  const [query, setQuery] = useState('')
  const [paused, setPaused] = useState(false)
  const logsRef = useRef<IMihomoLogInfo[]>([])
  const pausedRef = useRef(false)
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  const scheduleFlush = useCallback(() => {
    if (timerRef.current) return
    timerRef.current = setTimeout(() => {
      timerRef.current = null
      setLogs([...logsRef.current])
    }, THROTTLE_MS)
  }, [])

  useEffect(() => {
    const handler = (_e: unknown, ...args: unknown[]): void => {
      if (pausedRef.current) return
      const log = args[0]
      if (!log || typeof log !== 'object') return
      logsRef.current = appendLogs(logsRef.current, [log as IMihomoLogInfo])
      scheduleFlush()
    }
    ipcOn('mihomoLogs', handler)
    return () => {
      ipcRemoveListener('mihomoLogs', handler)
      if (timerRef.current) {
        clearTimeout(timerRef.current)
        timerRef.current = null
      }
    }
  }, [scheduleFlush])

  const togglePause = useCallback(() => {
    setPaused((prev) => {
      const next = !prev
      pausedRef.current = next
      return next
    })
  }, [])

  const clear = useCallback(() => {
    logsRef.current = []
    setLogs([])
  }, [])

  const filtered = useMemo(() => filterLogs(logs, level, query), [logs, level, query])

  return (
    <SubPage
      title="日志"
      action={
        <>
          <button onClick={togglePause}>{paused ? '继续' : '暂停'}</button>
          <button onClick={clear}>清空</button>
        </>
      }
      noScroll
    >
      <div style={{ display: 'flex', marginBottom: 8 }}>
        <Segmented value={level} options={LEVEL_OPTIONS} onChange={setLevel} />
      </div>
      <SearchBox value={query} onChange={setQuery} placeholder="搜索日志" />
      {filtered.length === 0 ? (
        <Empty>暂无日志</Empty>
      ) : (
        <Virtuoso
          style={{ flex: 1 }}
          data={filtered}
          computeItemKey={(_i, l) => `${l.time ?? ''}-${_i}`}
          followOutput={paused ? false : 'smooth'}
          itemContent={(_i, l) => <LogRowView log={l} />}
          components={{ Footer: () => <div style={{ height: 86 }} /> }}
        />
      )}
    </SubPage>
  )
}

export default LogsPage
