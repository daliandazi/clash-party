/**
 * 策略组子页面：列出所有策略组（排除 GLOBAL 以外的隐藏组；主组也列出）。
 * 每组一张可折叠卡片：标题为组名（去 emoji）、右侧小字为当前 now 与类型；
 * 展开后列出成员（节点或子组），Selector 组可点击切换，其他类型只读。
 */
import React, { memo, useCallback, useEffect, useMemo, useState } from 'react'
import {
  mihomoChangeProxy,
  mihomoCloseAllConnections,
  mihomoGroupDelayBatch,
  mihomoGroupsCompact
} from '@renderer/utils/ipc'
import {
  on as ipcOn,
  removeListener as ipcRemoveListener,
  send as ipcSend
} from '@renderer/utils/bridge'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { SubPage } from '../nav'
import { Cell, Empty } from '../components/ui'
import { CheckIcon } from '../components/icons'
import { nodeDisplay, stripLeadingEmoji } from '../logic/flags'
import { isGroupNode, isSubscriptionInfoNode } from '../logic/groups'
import type { PopoverGroup, PopoverNode } from '../logic/groups'

/** 延迟档位：<0 未测、0 超时、<150 绿、<300 橙、其余红。 */
function delayLevel(d: number): 'wait' | 'good' | 'mid' | 'bad' {
  if (d < 0) return 'wait'
  if (d === 0) return 'bad'
  if (d < 150) return 'good'
  if (d < 300) return 'mid'
  return 'bad'
}

function delayLabel(d: number): string {
  if (d < 0) return '—'
  if (d === 0) return '超时'
  return `${d} ms`
}

const MemberRow = memo(function MemberRow({
  member,
  selected,
  selectable,
  delay,
  onClick
}: {
  member: PopoverNode
  selected: boolean
  selectable: boolean
  delay: number
  onClick: () => void
}) {
  const display = nodeDisplay(member.name)
  const level = delayLevel(delay)
  const sub = isGroupNode(member)
  return (
    <div
      className={`row ${selected ? 'sel' : ''}`}
      onClick={selectable ? onClick : undefined}
      style={selectable ? undefined : { cursor: 'default' }}
      role={selectable ? 'button' : undefined}
    >
      <span className="f">{display.flag}</span>
      <span className="n">
        {display.label}
        {sub ? (
          <span style={{ marginLeft: 6, fontSize: 10, color: 'var(--text3)' }}>组</span>
        ) : null}
      </span>
      {sub ? null : (
        <>
          <span className={`dot ${level}`} />
          <span className={`ms ${level}`}>{delayLabel(delay)}</span>
        </>
      )}
      <span className="check">{selected ? <CheckIcon size={13} /> : null}</span>
    </div>
  )
})

const GroupCard = memo(function GroupCard({
  group,
  expanded,
  delayMap,
  onToggle,
  onSelect,
  onTest
}: {
  group: PopoverGroup
  expanded: boolean
  delayMap: Record<string, number>
  onToggle: () => void
  onSelect: (memberName: string) => void
  onTest: () => void
}) {
  const selectable = group.type === 'Selector'
  return (
    <div className="card" style={{ marginBottom: 8 }}>
      <Cell
        title={stripLeadingEmoji(group.name)}
        sub={`${group.type ?? ''}${group.now ? ` · ${group.now}` : ''}`}
        onClick={onToggle}
      />
      {expanded ? (
        <div>
          <div style={{ display: 'flex', justifyContent: 'flex-end', padding: '0 11px 4px' }}>
            <button className="link-btn" onClick={onTest}>
              测速
            </button>
          </div>
          <div className="list" style={{ borderRadius: 0, boxShadow: 'none' }}>
            {group.all
              .filter((m) => !isSubscriptionInfoNode(m.name))
              .map((member) => {
                const d = delayMap[member.name] ?? member.delay
                return (
                  <MemberRow
                    key={member.name}
                    member={member}
                    selected={member.name === group.now}
                    selectable={selectable}
                    delay={d}
                    onClick={() => onSelect(member.name)}
                  />
                )
              })}
          </div>
        </div>
      ) : null}
    </div>
  )
})

const ProxiesPage: React.FC = () => {
  const { appConfig } = useAppConfig()
  const autoCloseConnection = appConfig?.autoCloseConnection ?? true
  const [groups, setGroups] = useState<PopoverGroup[]>([])
  // ?expand=组名：无头截图时默认展开某组
  const [expanded, setExpanded] = useState<Record<string, boolean>>(() => {
    const g = new URLSearchParams(window.location.search).get('expand')
    return g ? { [g]: true } : {}
  })
  const [delayMap, setDelayMap] = useState<Record<string, number>>({})

  const loadGroups = useCallback(async () => {
    try {
      const data = await mihomoGroupsCompact(false)
      const list = Array.isArray(data) ? (data as PopoverGroup[]) : []
      // 排除 GLOBAL 以外的隐藏组；主组也照常列出。
      setGroups(list.filter((g) => !g.hidden || g.name === 'GLOBAL'))
    } catch (e) {
      console.error('[popover] load groups failed', e)
    }
  }, [])

  useEffect(() => {
    void loadGroups()
    const reload = (): void => {
      void loadGroups()
    }
    ipcOn('groupsUpdated', reload)
    return () => ipcRemoveListener('groupsUpdated', reload)
  }, [loadGroups])

  // 合并分批测速进度（payload { group, results, done }）。
  useEffect(() => {
    const handler = (_e: unknown, payload: unknown): void => {
      if (!payload || typeof payload !== 'object') return
      const results = (payload as { results?: unknown }).results
      if (!results || typeof results !== 'object') return
      setDelayMap((prev) => ({ ...prev, ...(results as Record<string, number>) }))
    }
    ipcOn('delayBatchProgress', handler)
    return () => ipcRemoveListener('delayBatchProgress', handler)
  }, [])

  const toggle = useCallback((name: string) => {
    setExpanded((prev) => ({ ...prev, [name]: !prev[name] }))
  }, [])

  const handleSelect = useCallback(
    async (group: PopoverGroup, memberName: string) => {
      if (group.type !== 'Selector') return
      try {
        await mihomoChangeProxy(group.name, memberName)
        // 与节点页一致：切换后按设置关闭旧连接，并同步托盘菜单
        if (autoCloseConnection) await mihomoCloseAllConnections()
        await loadGroups()
        ipcSend('updateTrayMenu')
      } catch (e) {
        console.error('[popover] change proxy failed', e)
      }
    },
    [loadGroups, autoCloseConnection]
  )

  const handleTest = useCallback((group: PopoverGroup) => {
    const names = group.all.filter((m) => !isSubscriptionInfoNode(m.name)).map((m) => m.name)
    if (names.length === 0) return
    mihomoGroupDelayBatch(group.name, names).catch((e) =>
      console.error('[popover] group delay batch failed', e)
    )
  }, [])

  const isExpanded = useMemo(() => expanded, [expanded])

  return (
    <SubPage title="策略组">
      {groups.length === 0 ? (
        <Empty>暂无策略组</Empty>
      ) : (
        groups.map((group) => (
          <GroupCard
            key={group.name}
            group={group}
            expanded={isExpanded[group.name] ?? false}
            delayMap={delayMap}
            onToggle={() => toggle(group.name)}
            onSelect={(memberName) => void handleSelect(group, memberName)}
            onTest={() => handleTest(group)}
          />
        ))
      )}
    </SubPage>
  )
}

export default ProxiesPage
