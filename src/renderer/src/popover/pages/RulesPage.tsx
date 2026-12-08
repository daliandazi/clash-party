/**
 * 规则子页面：列出内核分流规则，支持搜索与单条启用/停用。
 *
 * 对照旧主窗口 pages/rules.tsx + components/rules/rule-item.tsx：
 * - Virtuoso 虚拟列表，搜索 payload/type/proxy（忽略大小写）。
 * - 搜索词存到 localStorage 'popover.rulesFilter'（旧页用 'rules-filter'，弹窗独立键）。
 * - 每条显示类型 / 内容 / 策略 / 命中数与最近命中时间，右侧开关写 mihomoRulesDisable。
 * - 数据用 mihomoRules + 'rulesUpdated' 事件（对应旧 hooks/use-rules.tsx）。
 */
import React, { useCallback, useEffect, useMemo, useState } from 'react'
import { Virtuoso } from 'react-virtuoso'
import { mihomoRules, mihomoRulesDisable } from '@renderer/utils/ipc'
import { on as ipcOn, removeListener as ipcRemoveListener } from '@renderer/utils/bridge'
import useSWR from 'swr'
import { SubPage } from '../nav'
import { Empty, SearchBox } from '../components/ui'
import { usePopoverToast } from '../components/toast'
import { includesIgnoreCase } from '../logic/providers'
import './rules.css'

const FILTER_KEY = 'popover.rulesFilter'

/** 最近命中时间：0 视为未命中，否则按秒/分/时/天给出中文相对时间。 */
function formatRelativeTime(timestamp: string): string {
  const time = new Date(timestamp).getTime()
  if (time === 0) return '未命中'
  const diff = Math.floor((Date.now() - time) / 1000)
  if (diff < 60) return '刚刚'
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`
  return `${Math.floor(diff / 86400)} 天前`
}

const RuleRow = React.memo(function RuleRow({
  rule,
  onToggle
}: {
  rule: IMihomoRulesDetail
  onToggle: (rule: IMihomoRulesDetail, enabled: boolean) => void
}) {
  const enabled = !rule.extra?.disabled
  const total = rule.extra ? rule.extra.hitCount + rule.extra.missCount : 0
  const extra = rule.extra
  const rate = total > 0 && extra ? (extra.hitCount / total) * 100 : 0
  const hitAt = extra?.hitAt || extra?.missAt

  return (
    <div className={`rules-row ${enabled ? '' : 'rules-row--disabled'}`}>
      <div className="rules-main">
        <div className="rules-payload" title={rule.payload}>
          {rule.payload}
        </div>
        <div className="rules-tags">
          <span className="rules-tag">{rule.type}</span>
          <span className="rules-tag">{rule.proxy}</span>
        </div>
      </div>
      <div className="rules-meta">
        {rule.extra && hitAt ? (
          <>
            <span className="rules-hit">{formatRelativeTime(hitAt)}</span>
            <span className="rules-count">
              {rule.extra.hitCount}/{total}
            </span>
            <span className="rules-rate">{rate.toFixed(1)}%</span>
          </>
        ) : (
          <span className="rules-hit">未命中</span>
        )}
        <button
          className={`switch ${enabled ? 'on' : ''}`}
          onClick={(e) => {
            e.stopPropagation()
            onToggle(rule, !enabled)
          }}
          aria-pressed={enabled}
          aria-label="切换规则"
        />
      </div>
    </div>
  )
})

const RulesPage: React.FC = () => {
  const showToast = usePopoverToast()
  const [filter, setFilter] = useState(() => localStorage.getItem(FILTER_KEY) ?? '')

  const { data, mutate } = useSWR('mihomoRules', mihomoRules, {
    errorRetryInterval: 200,
    errorRetryCount: 10
  })

  useEffect(() => {
    localStorage.setItem(FILTER_KEY, filter)
  }, [filter])

  // 与旧 use-rules.tsx 一致：内核侧规则变化时重新拉取
  useEffect(() => {
    const handler = (): void => {
      void mutate()
    }
    ipcOn('rulesUpdated', handler)
    return () => ipcRemoveListener('rulesUpdated', handler)
  }, [mutate])

  const rules = useMemo(() => data?.rules ?? [], [data])

  const filteredRules = useMemo(() => {
    if (filter === '') return rules
    return rules.filter(
      (rule) =>
        includesIgnoreCase(rule.payload, filter) ||
        includesIgnoreCase(rule.type, filter) ||
        includesIgnoreCase(rule.proxy, filter)
    )
  }, [rules, filter])

  const handleToggle = useCallback(
    async (rule: IMihomoRulesDetail, enabled: boolean): Promise<void> => {
      const index = rule.index ?? 0
      try {
        await mihomoRulesDisable({ [String(index)]: !enabled })
        await mutate()
      } catch (error) {
        console.error('[popover] toggle rule failed', error)
        showToast('切换规则失败')
      }
    },
    [mutate, showToast]
  )

  return (
    <SubPage title="规则" noScroll>
      <SearchBox value={filter} onChange={setFilter} placeholder="搜索内容 / 类型 / 策略" />
      {filteredRules.length === 0 ? (
        <Empty>{rules.length === 0 ? '暂无规则' : '没有匹配的规则'}</Empty>
      ) : (
        <div className="card rules-card">
          <Virtuoso
            style={{ flex: 1 }}
            data={filteredRules}
            computeItemKey={(_i, rule) => `${rule.index ?? _i}-${rule.payload}`}
            itemContent={(_i, rule) => (
              <RuleRow rule={rule} onToggle={(r, enabled) => void handleToggle(r, enabled)} />
            )}
            components={{ Footer: () => <div style={{ height: 86 }} /> }}
          />
        </div>
      )}
    </SubPage>
  )
}

export default RulesPage
