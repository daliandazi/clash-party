/**
 * 自动切换设置：后端定时给策略组挑当前延迟最低的节点（Rust 侧实现）。
 * 这里是它的唯一界面——原先只在旧主窗口的代理页里，弹窗没有入口。
 * 编辑修改的是草稿，点保存才写入 appConfig 并重启自动切换。
 */
import React, { useCallback, useEffect, useMemo, useState } from 'react'
import useSWR from 'swr'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import {
  getAutoProxySwitchState,
  mihomoGroupsCompact,
  restartAutoProxySwitch,
  runAutoProxySwitchCheck
} from '@renderer/utils/ipc'
import { on as ipcOn, removeListener as ipcOff } from '@renderer/utils/bridge'
import { SubPage } from '../nav'
import { Cell, Group, Switch } from '../components/ui'
import { usePopoverToast } from '../components/toast'
import { filterProxyNodes, type PopoverGroup } from '../logic/groups'
import {
  DEFAULT_DELAY_REGIONS,
  RECOVERY_LABEL,
  STATUS_LABEL,
  currentDelay,
  effectiveTargetGroups,
  invalidPatterns,
  nextRegionId,
  normalizeConfig,
  parsePatterns,
  previewRegions,
  switchStatus
} from '../logic/auto-switch'

/** 数字输入：只保留整数，失焦时按上下限纠正。 */
const NumField: React.FC<{
  label: string
  value: number
  unit?: string
  min: number
  max?: number
  onChange: (v: number) => void
}> = ({ label, value, unit, min, max, onChange }) => (
  <label className="field">
    <span className="lb">{label}</span>
    <span className="num">
      <input
        type="number"
        inputMode="numeric"
        value={String(value)}
        min={min}
        max={max}
        onChange={(e) => {
          const next = Number.parseInt(e.target.value, 10)
          if (Number.isFinite(next)) onChange(next)
        }}
        onBlur={(e) => {
          const raw = Number.parseInt(e.target.value, 10)
          const base = Number.isFinite(raw) ? raw : value
          const clamped = Math.max(base, min)
          onChange(typeof max === 'number' ? Math.min(clamped, max) : clamped)
        }}
      />
      {unit ? <i>{unit}</i> : null}
    </span>
  </label>
)

const AutoSwitchPage: React.FC = () => {
  const { appConfig, patchAppConfig } = useAppConfig()
  const showToast = usePopoverToast()

  // 状态每 3 秒刷一次；后端主动推送时立即替换。弹窗隐藏时页面已卸载，不产生请求。
  const { data: state, mutate: mutateState } = useSWR(
    'getAutoProxySwitchState',
    getAutoProxySwitchState,
    { refreshInterval: 3000, revalidateOnFocus: false }
  )
  useEffect(() => {
    const onUpdate = (_e: unknown, next: unknown): void => {
      void mutateState(next as IProxyAutoSwitchState, { revalidate: false })
    }
    ipcOn('autoProxySwitchUpdated', onUpdate)
    return () => ipcOff('autoProxySwitchUpdated', onUpdate)
  }, [mutateState])

  const { data: rawGroups } = useSWR('popoverAutoSwitchGroups', () => mihomoGroupsCompact(false))
  const groups = useMemo(
    () => (Array.isArray(rawGroups) ? (rawGroups as PopoverGroup[]) : []),
    [rawGroups]
  )
  const groupNames = useMemo(() => groups.map((g) => g.name), [groups])

  const [draft, setDraft] = useState<IProxyAutoSwitchConfig>(() =>
    normalizeConfig(appConfig?.proxyAutoSwitch)
  )
  const [saving, setSaving] = useState(false)
  const [checking, setChecking] = useState(false)
  // 用户改过草稿后，不再用磁盘配置覆盖（否则外部配置刷新会把未保存的编辑冲掉）
  const [dirty, setDirty] = useState(false)

  // 配置从磁盘回来后同步草稿：用户还没改时保持一致
  useEffect(() => {
    if (dirty) return
    setDraft(normalizeConfig(appConfig?.proxyAutoSwitch))
  }, [appConfig?.proxyAutoSwitch, dirty])

  const patchDraft = useCallback((patch: Partial<IProxyAutoSwitchConfig>): void => {
    setDirty(true)
    setDraft((prev) => ({ ...prev, ...patch }))
  }, [])

  const updateRegion = useCallback(
    (index: number, patch: Partial<IProxyAutoSwitchRegion>): void => {
      setDraft((prev) => {
        const regions = [...prev.regions]
        regions[index] = { ...regions[index], ...patch }
        return { ...prev, regions }
      })
    },
    []
  )

  const moveRegion = useCallback((index: number, offset: -1 | 1): void => {
    setDraft((prev) => {
      const next = index + offset
      if (next < 0 || next >= prev.regions.length) return prev
      const regions = [...prev.regions]
      const [item] = regions.splice(index, 1)
      regions.splice(next, 0, item)
      return { ...prev, regions }
    })
  }, [])

  const targets = useMemo(() => effectiveTargetGroups(draft, groupNames), [draft, groupNames])

  const toggleTarget = useCallback(
    (name: string): void => {
      setDraft((prev) => {
        const current = effectiveTargetGroups(prev, groupNames)
        const next = current.includes(name)
          ? current.filter((item) => item !== name)
          : [...current, name]
        return { ...prev, targetGroups: next, targetGroup: next[0] ?? '' }
      })
    },
    [groupNames]
  )

  // 预览：目标组里的真实节点按地区分桶，用来确认关键词写得对不对
  const regionCounts = useMemo(() => {
    const names = new Set<string>()
    for (const group of groups) {
      if (!targets.includes(group.name)) continue
      for (const node of filterProxyNodes(group.all)) names.add(node.name)
    }
    const buckets = previewRegions([...names], draft)
    return new Map(buckets.map((b) => [b.id, b.proxies.length]))
  }, [draft, groups, targets])

  const problems = useMemo(() => invalidPatterns(draft), [draft])
  const status = switchStatus(state, appConfig?.proxyAutoSwitch?.enabled)
  const delay = currentDelay(state)

  const runNow = useCallback(async (): Promise<void> => {
    setChecking(true)
    try {
      const next = await runAutoProxySwitchCheck('manual')
      void mutateState(next, { revalidate: false })
      showToast('已检测一次')
    } catch (e) {
      showToast('检测失败：' + String(e))
    } finally {
      setChecking(false)
    }
  }, [mutateState, showToast])

  const save = useCallback(async (): Promise<void> => {
    if (problems.length > 0) return
    setSaving(true)
    try {
      const nextTargets = targets
      await patchAppConfig({
        proxyAutoSwitch: { ...draft, targetGroups: nextTargets, targetGroup: nextTargets[0] ?? '' }
      })
      const next = await restartAutoProxySwitch()
      void mutateState(next, { revalidate: false })
      setDirty(false)
      showToast('已保存')
    } catch (e) {
      showToast('保存失败：' + String(e))
    } finally {
      setSaving(false)
    }
  }, [draft, mutateState, patchAppConfig, problems.length, showToast, targets])
  const busy = checking || state?.checkingActive || state?.checkingStandby

  return (
    <SubPage
      title="自动切换"
      action={
        <>
          <button className="mini-btn" disabled={busy} onClick={() => void runNow()}>
            {busy ? '检测中' : '立即检测'}
          </button>
          <button
            className="mini-btn primary"
            disabled={saving || problems.length > 0}
            onClick={() => void save()}
          >
            {saving ? '保存中' : '保存'}
          </button>
        </>
      }
    >
      <Group title="状态">
        <Cell
          title="运行状态"
          value={STATUS_LABEL[status]}
          sub={state?.lastError ? `错误：${state.lastError}` : undefined}
        />
        <Cell title="当前节点" value={state?.currentProxy ?? '-'} />
        <Cell title="地区" value={state?.currentRegion ?? '-'} />
        <Cell title="延迟" value={delay ?? '-'} />
        <Cell
          title="连续失败"
          value={String(state?.consecutiveFailures?.[state.currentGroup ?? ''] ?? 0)}
        />
        {state?.lastRecoveryAction ? (
          <Cell title="最近恢复" value={RECOVERY_LABEL[state.lastRecoveryAction]} />
        ) : null}
      </Group>

      <Group title="开关" footer="关闭后不再自动挑选节点，当前节点保持不变。">
        <Cell
          title="自动切换"
          right={
            <Switch on={draft.enabled} onToggle={() => patchDraft({ enabled: !draft.enabled })} />
          }
        />
      </Group>

      <Group title="目标策略组" footer="按顺序依次检查，每组独立选节点。">
        <div className="chip-grid">
          {groupNames.length === 0 ? (
            <span className="chip-empty">读取中…</span>
          ) : (
            groupNames.map((name) => (
              <button
                key={name}
                className={`chip ${targets.includes(name) ? 'on' : ''}`}
                onClick={() => toggleTarget(name)}
              >
                {name}
              </button>
            ))
          )}
        </div>
      </Group>

      <Group title="参数">
        <NumField
          label="延迟上限"
          value={draft.maxDelayMs}
          unit="ms"
          min={1}
          onChange={(maxDelayMs) => patchDraft({ maxDelayMs })}
        />
        <NumField
          label="连续失败次数"
          value={draft.failureThreshold}
          min={1}
          onChange={(failureThreshold) => patchDraft({ failureThreshold })}
        />
        <NumField
          label="检测间隔"
          value={draft.activeIntervalSec}
          unit="秒"
          min={5}
          onChange={(activeIntervalSec) => patchDraft({ activeIntervalSec })}
        />
        <NumField
          label="切换冷却"
          value={draft.switchCooldownSec}
          unit="秒"
          min={30}
          onChange={(switchCooldownSec) => patchDraft({ switchCooldownSec })}
        />
        <NumField
          label="测速并发"
          value={draft.delayConcurrency}
          min={1}
          max={20}
          onChange={(delayConcurrency) => patchDraft({ delayConcurrency })}
        />
      </Group>

      <Group title="切换行为">
        <Cell
          title="切换时断开连接"
          right={
            <Switch
              on={draft.closeConnectionsOnSwitch}
              onToggle={() =>
                patchDraft({ closeConnectionsOnSwitch: !draft.closeConnectionsOnSwitch })
              }
            />
          }
        />
        <Cell
          title="超时重试一次"
          right={
            <Switch
              on={draft.retryTimeoutOnce}
              onToggle={() => patchDraft({ retryTimeoutOnce: !draft.retryTimeoutOnce })}
            />
          }
        />
        <Cell
          title="负载均衡"
          sub="把同地区节点合成一个负载均衡组"
          right={
            <Switch
              on={draft.loadBalanceMode === true}
              onToggle={() => patchDraft({ loadBalanceMode: !draft.loadBalanceMode })}
            />
          }
        />
        {draft.loadBalanceMode ? (
          <label className="field">
            <span className="lb">组名</span>
            <input
              className="txt"
              value={draft.loadBalanceGroupName ?? ''}
              onChange={(e) => patchDraft({ loadBalanceGroupName: e.target.value })}
            />
          </label>
        ) : null}
      </Group>

      <Group title="排除关键词" footer="命中任一关键词的节点不参与自动切换。">
        <div className="ta-wrap">
          <textarea
            className="ta"
            rows={2}
            placeholder="每行一个，如：香港"
            value={draft.excludePatterns.join('\n')}
            onChange={(e) => patchDraft({ excludePatterns: parsePatterns(e.target.value) })}
          />
        </div>
      </Group>

      <Group
        title="地区"
        footer={
          problems.length > 0
            ? `关键词有误：${problems.join('、')}`
            : '按顺序匹配节点名，命中即归类。'
        }
      >
        {draft.regions.map((region, index) => (
          <div className="region-item" key={region.id}>
            <div className="region-head">
              <Switch
                on={region.enabled}
                onToggle={() => updateRegion(index, { enabled: !region.enabled })}
              />
              <input
                className="txt"
                value={region.name}
                onChange={(e) => updateRegion(index, { name: e.target.value })}
              />
              <span className="region-count">
                {region.enabled ? (regionCounts.get(region.id) ?? 0) : '—'}
              </span>
              <button
                className="mini-icon"
                onClick={() => moveRegion(index, -1)}
                disabled={index === 0}
                aria-label="上移"
              >
                ↑
              </button>
              <button
                className="mini-icon"
                onClick={() => moveRegion(index, 1)}
                disabled={index === draft.regions.length - 1}
                aria-label="下移"
              >
                ↓
              </button>
              <button
                className="mini-icon danger"
                onClick={() =>
                  patchDraft({ regions: draft.regions.filter((item) => item.id !== region.id) })
                }
                aria-label="删除"
              >
                ×
              </button>
            </div>
            <textarea
              className="ta"
              rows={Math.min(Math.max(region.patterns.length, 2), 6)}
              value={region.patterns.join('\n')}
              onChange={(e) => updateRegion(index, { patterns: parsePatterns(e.target.value) })}
            />
          </div>
        ))}
        <div className="region-actions">
          <button
            className="mini-btn"
            onClick={() =>
              patchDraft({
                regions: [
                  ...draft.regions,
                  { id: nextRegionId(), name: '新地区', patterns: [], enabled: true }
                ]
              })
            }
          >
            添加地区
          </button>
          <button
            className="mini-btn"
            onClick={() =>
              patchDraft({
                regions: DEFAULT_DELAY_REGIONS.map((region) => ({
                  ...region,
                  patterns: [...region.patterns]
                }))
              })
            }
          >
            恢复默认
          </button>
        </div>
      </Group>
    </SubPage>
  )
}

export default AutoSwitchPage
