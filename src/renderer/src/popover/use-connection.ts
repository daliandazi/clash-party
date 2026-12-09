import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { on as ipcOn, removeListener as ipcRemoveListener } from '@renderer/utils/bridge'
import {
  coreUptimeSecs,
  getDelayHistory,
  mihomoChangeProxy,
  mihomoCloseAllConnections,
  mihomoGroupDelayBatch,
  mihomoGroupsCompact,
  patchControledMihomoConfig,
  patchMihomoConfig,
  triggerSysProxy,
  updateTrayIcon
} from '@renderer/utils/ipc'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'
import { resolveActiveProxyName } from '@renderer/utils/delay-order'
import {
  filterRealNodes,
  orderNodesForDelayTest,
  applyProgress,
  primaryGroup,
  prioritizeRegion,
  progressDone,
  shouldAutoTest,
  autoTestWarmupWait,
  AUTO_TEST_WARMUP_SECS,
  startProgress
} from './logic/groups'
import type { PopoverGroup, TestProgress } from './logic/groups'

export type OutboundMode = 'rule' | 'global' | 'direct'

const REGION_FILTER_KEY = 'popover.regionFilter'
const EMPTY_SET: Set<string> = new Set()

const MODE_LABEL: Record<OutboundMode, string> = {
  rule: '规则',
  global: '全局',
  direct: '直连'
}

export interface PopoverConnection {
  connected: boolean
  mode: OutboundMode
  modeLabel: string
  groups: PopoverGroup[]
  primary: PopoverGroup | undefined
  selectedName: string
  selectedDelay: number
  selectedTesting: boolean
  delayMap: Record<string, number>
  /** 正在测速、尚未出结果的节点。 */
  pending: Set<string>
  /** 本轮测速进度（未在测速时为 null）。 */
  progress: { done: number; total: number } | null
  /** 地区筛选（放在这里，切 tab 回来不丢）。 */
  regionFilter: string
  setRegionFilter: (id: string) => void
  history: number[]
  uptime: number
  switchPower: (on: boolean) => Promise<void>
  switchMode: (mode: OutboundMode) => Promise<void>
  selectNode: (name: string) => Promise<void>
  retestCurrent: () => Promise<void>
  /** 测全部节点；`priorityRegion` 给出时该地区的节点先测。 */
  testAll: (priorityRegion?: string) => Promise<void>
}

/**
 * 连接页数据源：紧凑组、主组与选中节点、测速与进度事件、内核运行时长。
 * 弹窗隐藏时不轮询（uptime 只在可见时 tick）。
 */
export function usePopoverConnection(): PopoverConnection {
  const { appConfig, patchAppConfig } = useAppConfig()
  const { controledMihomoConfig } = useControledMihomoConfig()

  const connected = appConfig?.sysProxy?.enable ?? false
  const mode: OutboundMode = (controledMihomoConfig?.mode as OutboundMode) ?? 'rule'

  const [groups, setGroups] = useState<PopoverGroup[]>([])
  const [delayMap, setDelayMap] = useState<Record<string, number>>({})
  const [selectedName, setSelectedName] = useState('')
  // 只用于「单测当前节点」；全量测速时当前节点是否在测由 pending 推出
  const [retesting, setRetesting] = useState(false)
  const [history, setHistory] = useState<number[]>([])
  const [uptime, setUptime] = useState(0)
  const [popoverVisible, setPopoverVisible] = useState(false)
  const [testRun, setTestRun] = useState<TestProgress | null>(null)
  // 地区筛选：放在顶层 hook 里切 tab 不丢；同时记到 localStorage，弹窗重建后也保留
  const [regionFilter, setRegionFilterState] = useState<string>(() => {
    try {
      return localStorage.getItem(REGION_FILTER_KEY) || 'all'
    } catch {
      return 'all'
    }
  })
  const setRegionFilter = useCallback((id: string) => {
    setRegionFilterState(id)
    try {
      localStorage.setItem(REGION_FILTER_KEY, id)
    } catch {
      /* 存不了就只在内存里保留 */
    }
  }, [])
  const testingAllRef = useRef(false)
  const lastAutoTestRef = useRef(0)

  const primary = useMemo(() => primaryGroup(groups), [groups])

  // 组节点（Selector/URLTest）的 now 映射，用于解析实际节点。
  const groupNow = useMemo(() => {
    const map = new Map<string, string | undefined>()
    for (const g of groups) {
      for (const n of g.all) {
        if (n.now) map.set(n.name, n.now)
      }
    }
    return map
  }, [groups])

  // 主组的真实节点（过滤订阅信息伪节点）。
  const realNodes = useMemo(() => {
    if (!primary) return []
    return filterRealNodes(primary.all)
  }, [primary])

  // 解析出当前实际节点名。
  const resolvedName = useMemo(
    () => resolveActiveProxyName(primary?.now, groupNow),
    [primary, groupNow]
  )

  // 首次加载：从主组 now 解析选中节点。
  useEffect(() => {
    if (resolvedName && resolvedName !== selectedName && selectedName === '') {
      setSelectedName(resolvedName)
    }
  }, [resolvedName, selectedName])

  const selectedDelay = useMemo(() => {
    const resolved = delayMap[selectedName]
    if (resolved !== undefined) return resolved
    const node = realNodes.find((n) => n.name === selectedName)
    return node?.delay ?? 0
  }, [delayMap, selectedName, realNodes])

  // 加载紧凑组。
  const loadGroups = useCallback(async () => {
    try {
      const data = (await mihomoGroupsCompact(false)) as PopoverGroup[]
      setGroups(Array.isArray(data) ? data : [])
    } catch (e) {
      console.error('[popover] load groups failed', e)
    }
  }, [])

  useEffect(() => {
    void loadGroups()
    const reload = (): void => {
      void loadGroups()
    }
    // 每次弹窗打开都刷新一次：弹窗隐藏期间内核、订阅可能已经变化
    const onVisible = (_e: unknown, visible: unknown): void => {
      setPopoverVisible(visible !== false)
      if (visible !== false) reload()
    }
    ipcOn('groupsUpdated', reload)
    ipcOn('popoverVisibility', onVisible)
    return () => {
      ipcRemoveListener('groupsUpdated', reload)
      ipcRemoveListener('popoverVisibility', onVisible)
    }
  }, [loadGroups])

  // 延迟历史（当前节点）。
  useEffect(() => {
    let cancelled = false
    if (!selectedName) return
    getDelayHistory([selectedName])
      .then((res) => {
        if (cancelled) return
        setHistory((res[selectedName] ?? []).map((e) => e.delay))
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [selectedName, delayMap])

  // 内核运行时长：仅可见时 tick。
  useEffect(() => {
    let timer: ReturnType<typeof setInterval> | null = null
    const start = (): void => {
      coreUptimeSecs()
        .then((s) => setUptime(s ?? 0))
        .catch(() => {})
      timer = setInterval(() => {
        coreUptimeSecs()
          .then((s) => setUptime(s ?? 0))
          .catch(() => {})
      }, 1000)
    }
    const stop = (): void => {
      if (timer) {
        clearInterval(timer)
        timer = null
      }
    }
    const onVis = (): void => {
      if (document.hidden) stop()
      else start()
    }
    const onPopoverVis = (_e: unknown, visible: unknown): void => {
      if (visible === false) stop()
      else if (!document.hidden) start()
    }
    onVis()
    document.addEventListener('visibilitychange', onVis)
    ipcOn('popoverVisibility', onPopoverVis)
    return () => {
      stop()
      document.removeEventListener('visibilitychange', onVis)
      ipcRemoveListener('popoverVisibility', onPopoverVis)
    }
  }, [])

  const switchPower = useCallback(
    async (on: boolean) => {
      const previous = connected
      try {
        await patchAppConfig({ sysProxy: { enable: on } })
        await triggerSysProxy(on)
        // 与侧栏系统代理开关一致：同步托盘菜单和悬浮窗
      } catch (e) {
        await patchAppConfig({ sysProxy: { enable: previous } })
        console.error('[popover] sysproxy failed', e)
      }
    },
    [connected, patchAppConfig]
  )

  const autoCloseConnection = appConfig?.autoCloseConnection ?? true

  // 与侧栏模式切换一致：写配置 + 改运行中的内核 + 按设置关闭旧连接 + 刷新托盘
  const switchMode = useCallback(
    async (m: OutboundMode) => {
      try {
        await patchControledMihomoConfig({ mode: m })
        await patchMihomoConfig({ mode: m })
        if (autoCloseConnection) await mihomoCloseAllConnections()
        await loadGroups()
        await updateTrayIcon()
      } catch (e) {
        console.error('[popover] switch mode failed', e)
      }
    },
    [autoCloseConnection, loadGroups]
  )

  const applyDelay = useCallback((results: Record<string, number>, done?: boolean) => {
    setDelayMap((prev) => ({ ...prev, ...results }))
    setTestRun((p) => (done ? null : applyProgress(p, Object.keys(results))))
  }, [])

  const pending = useMemo(() => testRun?.pending ?? EMPTY_SET, [testRun])
  // 当前节点出结果就结束「测速中」，不等整轮测完
  const selectedTesting = retesting || pending.has(selectedName)
  const progress = useMemo(
    () => (testRun ? { done: progressDone(testRun), total: testRun.total } : null),
    [testRun]
  )

  const selectNode = useCallback(
    async (name: string) => {
      if (!primary) return
      setSelectedName(name)
      // 选中组节点本身时的实际切换目标由 Rust 处理；这里只切主组。
      try {
        await mihomoChangeProxy(primary.name, name)
        // 与节点页一致：切换节点后按设置关闭旧连接，让应用立刻走新节点
        if (autoCloseConnection) await mihomoCloseAllConnections()
        await loadGroups()
      } catch (e) {
        console.error('[popover] change proxy failed', e)
      }
      // 刷新延迟历史
      try {
        const res = await getDelayHistory([name])
        setHistory((res[name] ?? []).map((x) => x.delay))
      } catch {
        /* ignore */
      }
    },
    [primary, autoCloseConnection, loadGroups]
  )

  const retestCurrent = useCallback(async () => {
    if (!primary || !selectedName || pending.has(selectedName)) return
    setRetesting(true)
    try {
      const results = await mihomoGroupDelayBatch(primary.name, [selectedName])
      // 单测不影响正在进行的全量测速进度，只合并结果
      setDelayMap((prev) => ({ ...prev, ...results }))
    } catch (e) {
      console.error('[popover] retest failed', e)
    } finally {
      setRetesting(false)
    }
  }, [primary, selectedName, pending])

  const testAll = useCallback(
    async (priorityRegion?: string) => {
      if (!primary || testingAllRef.current) return
      const ordered = prioritizeRegion(
        orderNodesForDelayTest(realNodes, primary.now, groupNow),
        priorityRegion
      )
      if (ordered.length === 0) return
      testingAllRef.current = true
      lastAutoTestRef.current = Date.now()
      setTestRun(startProgress(ordered))
      // 分批进度通过 delayBatchProgress 事件增量更新（见下方事件订阅）。
      try {
        const results = await mihomoGroupDelayBatch(primary.name, ordered)
        applyDelay(results, true)
      } catch (e) {
        setTestRun(null)
        console.error('[popover] test all failed', e)
      } finally {
        testingAllRef.current = false
      }
    },
    [primary, realNodes, groupNow, applyDelay]
  )

  // 打开弹窗时自动测速：还没有任何可用结果（刚启动 / 内核刚重启 / 之前全超时），
  // 或距上次测速超过 AUTO_TEST_STALE_MS。不用手动点「测速」。
  useEffect(() => {
    if (!popoverVisible || !primary || realNodes.length === 0) return
    const hasAlive = realNodes.some((n) => (delayMap[n.name] ?? n.delay) > 0)
    if (!shouldAutoTest(hasAlive, lastAutoTestRef.current, Date.now())) return
    // 自动测速也优先测用户正在看的地区（地区不存在时 prioritizeRegion 不会改变顺序）
    const region = regionFilter === 'all' ? undefined : regionFilter
    // 内核刚启动时先等它预热，否则第一轮会误判一批超时
    let timer: ReturnType<typeof setTimeout> | null = null
    let cancelled = false
    coreUptimeSecs()
      .then((s) => {
        if (cancelled) return
        const wait = autoTestWarmupWait(s ?? AUTO_TEST_WARMUP_SECS)
        if (wait === 0) void testAll(region)
        else timer = setTimeout(() => void testAll(region), wait)
      })
      .catch(() => {
        if (!cancelled) void testAll(region)
      })
    return () => {
      cancelled = true
      if (timer) clearTimeout(timer)
    }
    // 只在弹窗打开 / 主组就绪时判断一次，测速结果更新不应再次触发
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [popoverVisible, primary?.name, realNodes.length])

  // 订阅分批测速进度事件。
  useEffect(() => {
    const handler = (
      _e: unknown,
      payload: { group: string; results: Record<string, number>; done: boolean }
    ): void => {
      if (payload && typeof payload === 'object' && payload.results) {
        applyDelay(payload.results, payload.done)
      }
    }
    ipcOn('delayBatchProgress', handler)
    return () => ipcRemoveListener('delayBatchProgress', handler)
  }, [applyDelay])

  return {
    connected,
    mode,
    modeLabel: MODE_LABEL[mode],
    groups,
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
  }
}
