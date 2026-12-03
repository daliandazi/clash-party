import {
  Avatar,
  Button,
  Dropdown,
  DropdownItem,
  DropdownMenu,
  DropdownSection,
  DropdownTrigger
} from '@heroui/react'
import BasePage from '@renderer/components/base/base-page'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import {
  getAutoProxySwitchState,
  getImageDataURL,
  mihomoChangeProxy,
  mihomoCloseAllConnections,
  mihomoProxyDelay,
  runAutoProxySwitchCheck
} from '@renderer/utils/ipc'
import { FaLocationCrosshairs } from 'react-icons/fa6'
import { CgDetailsLess, CgDetailsMore } from 'react-icons/cg'
import { TbCircleLetterD } from 'react-icons/tb'
import { RxLetterCaseCapitalize } from 'react-icons/rx'
import {
  MdCheck,
  MdDoubleArrow,
  MdFilterAlt,
  MdOutlineSpeed,
  MdVisibilityOff
} from 'react-icons/md'
import { useEffect, useMemo, useRef, useState, useCallback } from 'react'
import { GroupedVirtuoso, GroupedVirtuosoHandle } from 'react-virtuoso'
import ProxyItem from '@renderer/components/proxies/proxy-item'
import AutoSwitchModal from '@renderer/components/proxies/auto-switch-modal'
import AutoSwitchStatus from '@renderer/components/proxies/auto-switch-status'
import { IoIosArrowBack } from 'react-icons/io'
import { useGroups } from '@renderer/hooks/use-groups'
import CollapseInput from '@renderer/components/base/collapse-input'
import { includesIgnoreCase } from '@renderer/utils/includes'
import { DEFAULT_DELAY_REGIONS, orderProxiesForDelayTest } from '@renderer/utils/delay-order'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'
import { useTranslation } from 'react-i18next'
import { HiOutlineAdjustmentsHorizontal } from 'react-icons/hi2'
import { on as ipcOn, removeListener as ipcRemoveListener } from '../utils/bridge'

const GROUP_EXPAND_STATE_KEY = 'proxy_group_expand_state'
const EMPTY_GROUPS: IMihomoMixedGroup[] = []

interface GroupExpandState {
  byName: Record<string, boolean>
  legacy?: boolean[]
}

const loadGroupExpandState = (): GroupExpandState => {
  try {
    const savedState = localStorage.getItem(GROUP_EXPAND_STATE_KEY)
    if (!savedState) return { byName: {} }

    const parsed: unknown = JSON.parse(savedState)
    if (Array.isArray(parsed)) {
      return { byName: {}, legacy: parsed.map((isOpen) => isOpen === true) }
    }
    if (typeof parsed === 'object' && parsed !== null) {
      const byName: Record<string, boolean> = {}
      Object.entries(parsed).forEach(([name, isOpen]) => {
        if (typeof isOpen === 'boolean') {
          byName[name] = isOpen
        }
      })
      return { byName }
    }
  } catch (error) {
    console.error('Failed to load group expand state:', error)
  }
  return { byName: {} }
}

function getProviderName(proxy: IMihomoProxy | IMihomoGroup): string | undefined {
  return 'provider-name' in proxy ? proxy['provider-name'] : undefined
}

// 自定义 hook 用于管理展开状态
const useProxyState = (
  groups: IMihomoMixedGroup[] | undefined
): {
  virtuosoRef: React.RefObject<GroupedVirtuosoHandle | null>
  isOpen: boolean[]
  setIsOpen: React.Dispatch<React.SetStateAction<boolean[]>>
} => {
  const virtuosoRef = useRef<GroupedVirtuosoHandle | null>(null)
  const [expandState, setExpandState] = useState<GroupExpandState>(loadGroupExpandState)

  const isOpen = useMemo(
    () =>
      groups?.map(
        (group, index) => expandState.byName[group.name] ?? expandState.legacy?.[index] ?? false
      ) ?? [],
    [groups, expandState]
  )

  // 旧数组格式按当前加载的分组顺序迁移一次。
  useEffect(() => {
    if (!groups || expandState.legacy === undefined) return
    setExpandState((prev) => {
      if (prev.legacy === undefined) return prev
      const byName = { ...prev.byName }
      groups.forEach((group, index) => {
        byName[group.name] = prev.legacy?.[index] ?? false
      })
      return { byName }
    })
  }, [groups, expandState.legacy])

  useEffect(() => {
    if (expandState.legacy !== undefined) return
    try {
      localStorage.setItem(GROUP_EXPAND_STATE_KEY, JSON.stringify(expandState.byName))
    } catch (error) {
      console.error('Failed to save group expand state:', error)
    }
  }, [expandState])

  const setIsOpen = useCallback<React.Dispatch<React.SetStateAction<boolean[]>>>(
    (value) => {
      if (!groups) return
      setExpandState((prev) => {
        const current = groups.map(
          (group, index) => prev.byName[group.name] ?? prev.legacy?.[index] ?? false
        )
        const next = typeof value === 'function' ? value(current) : value
        const byName = { ...prev.byName }
        groups.forEach((group, index) => {
          byName[group.name] = next[index] ?? false
        })
        return { byName }
      })
    },
    [groups]
  )

  return {
    virtuosoRef,
    isOpen,
    setIsOpen
  }
}

const Proxies: React.FC = () => {
  const { t } = useTranslation()
  const { controledMihomoConfig } = useControledMihomoConfig()
  const { mode = 'rule' } = controledMihomoConfig || {}
  const { groups: groupData, mutate, showHidden, setShowHidden } = useGroups()
  const groups = groupData ?? EMPTY_GROUPS
  const { appConfig, patchAppConfig } = useAppConfig()
  const {
    proxyDisplayMode = 'simple',
    proxyDisplayOrder = 'default',
    autoCloseConnection = true,
    proxyCols = 'auto',
    delayTestConcurrency = 50
  } = appConfig || {}

  const [cols, setCols] = useState(1)
  const [isAutoSwitchOpen, setIsAutoSwitchOpen] = useState(false)
  const [autoSwitchState, setAutoSwitchState] = useState<IProxyAutoSwitchState>()
  const [autoSwitchChecking, setAutoSwitchChecking] = useState(false)
  const { virtuosoRef, isOpen, setIsOpen } = useProxyState(groupData)
  const [delaying, setDelaying] = useState<Set<string>[]>(() =>
    Array.from({ length: groups.length }, () => new Set<string>())
  )
  const [searchValue, setSearchValue] = useState(Array(groups.length).fill(''))

  // searchValue 初始化
  useEffect(() => {
    if (groups.length !== searchValue.length) {
      setSearchValue(Array(groups.length).fill(''))
    }
  }, [groups.length, searchValue.length])

  useEffect(() => {
    setDelaying((prev) => {
      if (prev.length === groups.length) return prev
      return Array.from({ length: groups.length }, (_, i) => prev[i] ?? new Set<string>())
    })
  }, [groups.length])

  useEffect(() => {
    getAutoProxySwitchState().then(setAutoSwitchState).catch(console.error)
    const handler = (_event: unknown, nextState: unknown): void => {
      setAutoSwitchState(nextState as IProxyAutoSwitchState)
    }
    ipcOn('autoProxySwitchUpdated', handler)
    return () => {
      ipcRemoveListener('autoProxySwitchUpdated', handler)
    }
  }, [])

  // 代理列表排序
  const sortProxies = useCallback((proxies: (IMihomoProxy | IMihomoGroup)[], order: string) => {
    if (order === 'delay') {
      return [...proxies].sort((a, b) => {
        const aHas = a.history.length > 0
        const bHas = b.history.length > 0
        if (!aHas && !bHas) return a.name.localeCompare(b.name, undefined, { numeric: true })
        if (!aHas) return 1
        if (!bHas) return -1
        const aDelay = a.history[a.history.length - 1].delay
        const bDelay = b.history[b.history.length - 1].delay
        if (aDelay === 0 && bDelay === 0)
          return a.name.localeCompare(b.name, undefined, { numeric: true })
        if (aDelay === 0) return 1
        if (bDelay === 0) return -1
        if (aDelay !== bDelay) return aDelay - bDelay
        return a.name.localeCompare(b.name, undefined, { numeric: true })
      })
    }
    if (order === 'name') {
      return [...proxies].sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true }))
    }
    return proxies
  }, [])

  const { groupCounts, allProxies } = useMemo(() => {
    const groupCounts: number[] = []
    const allProxies: (IMihomoProxy | IMihomoGroup)[][] = []

    groups.forEach((group, index) => {
      if (isOpen[index]) {
        const filtered = group.all.filter((proxy) => {
          if (!proxy) return false
          if (!includesIgnoreCase(proxy.name, searchValue[index])) {
            return false
          }
          if (appConfig?.hideUnavailableProxies) {
            const isGroup = 'all' in proxy
            if (isGroup) {
              return true
            }
            if (!proxy.history || proxy.history.length === 0) {
              return true
            }
            const lastDelay = proxy.history[proxy.history.length - 1].delay
            if (lastDelay === 0) {
              return false
            }
          }
          return true
        })
        const sorted = sortProxies(filtered, proxyDisplayOrder)
        const count = Math.ceil(sorted.length / cols)
        groupCounts.push(count)
        allProxies.push(sorted)
      } else {
        groupCounts.push(0)
        allProxies.push([])
      }
    })
    return { groupCounts, allProxies }
  }, [
    groups,
    isOpen,
    proxyDisplayOrder,
    cols,
    searchValue,
    sortProxies,
    appConfig?.hideUnavailableProxies
  ])

  const onChangeProxy = useCallback(
    async (group: string, proxy: string): Promise<void> => {
      await mihomoChangeProxy(group, proxy)
      if (autoCloseConnection) {
        await mihomoCloseAllConnections()
      }
      mutate()
    },
    [autoCloseConnection, mutate]
  )

  const onProxyDelay = useCallback(
    async (proxy: IMihomoProxy | IMihomoGroup, url?: string): Promise<IMihomoDelay> => {
      return await mihomoProxyDelay(proxy.name, url, getProviderName(proxy))
    },
    []
  )

  // 组测速时逐节点写回会造成 O(N²) 分配与 N 次 allProxies 重算
  const pendingDelayResults = useRef<Map<string, Map<string, { time: string; delay: number }>>>(
    new Map()
  )
  const pendingDelayDone = useRef<Map<number, Set<string>>>(new Map())
  const flushDelayTimer = useRef<ReturnType<typeof setTimeout> | null>(null)

  const flushDelayResults = useCallback((): void => {
    if (flushDelayTimer.current) {
      clearTimeout(flushDelayTimer.current)
      flushDelayTimer.current = null
    }
    const results = pendingDelayResults.current
    const done = pendingDelayDone.current
    if (results.size === 0 && done.size === 0) return

    // 把 ref 换成新的空容器，updater 只读这份脱离 ref 的快照
    pendingDelayResults.current = new Map()
    pendingDelayDone.current = new Map()

    if (results.size > 0) {
      mutate(
        (current) => {
          if (!current) return current
          let changed = false
          const next = current.map((group) => {
            const groupResults = results.get(group.name)
            if (!groupResults || groupResults.size === 0) return group
            let groupChanged = false
            const all = group.all.map((p) => {
              const entry = groupResults.get(p.name)
              if (!entry) return p
              groupChanged = true
              return { ...p, history: [...p.history, entry] }
            })
            if (!groupChanged) return group
            changed = true
            return { ...group, all }
          })
          return changed ? next : current
        },
        { revalidate: false }
      )
    }

    if (done.size > 0) {
      setDelaying((prev) => {
        let changed = false
        const next = [...prev]
        done.forEach((names, idx) => {
          const set = next[idx]
          if (!set) return
          const newSet = new Set(set)
          let localChanged = false
          names.forEach((name) => {
            if (newSet.delete(name)) localChanged = true
          })
          if (localChanged) {
            next[idx] = newSet
            changed = true
          }
        })
        return changed ? next : prev
      })
    }
  }, [mutate])

  const scheduleFlushDelayResults = useCallback((): void => {
    if (flushDelayTimer.current) return
    flushDelayTimer.current = setTimeout(flushDelayResults, 200)
  }, [flushDelayResults])

  const mergeAutoSwitchDelayResults = useCallback(
    (nextState: IProxyAutoSwitchState): void => {
      if (!nextState.currentGroup) return
      const group = groups.find((item) => item.name === nextState.currentGroup)
      if (!group) return

      const proxyNames = new Set(group.all.map((proxy) => proxy.name))
      const groupResults = new Map<string, { time: string; delay: number }>()
      Object.entries(nextState.lastDelays).forEach(([name, entry]) => {
        if (!proxyNames.has(name)) return
        groupResults.set(name, { time: entry.time, delay: entry.delay })
      })
      if (groupResults.size === 0) return

      pendingDelayResults.current.set(group.name, groupResults)
      flushDelayResults()
    },
    [flushDelayResults, groups]
  )

  const onRunAutoSwitchCheck = useCallback(async (): Promise<void> => {
    setAutoSwitchChecking(true)
    try {
      const nextState = await runAutoProxySwitchCheck('manual')
      setAutoSwitchState(nextState)
      mergeAutoSwitchDelayResults(nextState)
    } finally {
      setAutoSwitchChecking(false)
    }
  }, [mergeAutoSwitchDelayResults])

  useEffect(() => {
    return (): void => {
      if (flushDelayTimer.current) {
        clearTimeout(flushDelayTimer.current)
        flushDelayTimer.current = null
      }
    }
  }, [])

  const onGroupDelay = useCallback(
    async (index: number): Promise<void> => {
      if (allProxies[index].length === 0) {
        setIsOpen((prev) => {
          const newOpen = [...prev]
          newOpen[index] = true
          return newOpen
        })
      }
      const proxyNames = allProxies[index].map((p) => p.name)
      setDelaying((prev) => {
        const next = [...prev]
        next[index] = new Set(proxyNames)
        return next
      })

      // 先测实际在用的节点（顺着子组的 now 找下去），再测同地区，最后测其余
      const groupNow = new Map<string, string | undefined>()
      for (const g of groups) {
        groupNow.set(g.name, g.now)
        for (const item of g.all) {
          if ('now' in item) groupNow.set(item.name, item.now)
        }
      }
      const regions = appConfig?.proxyAutoSwitch?.regions?.length
        ? appConfig.proxyAutoSwitch.regions
        : DEFAULT_DELAY_REGIONS
      const sorted = orderProxiesForDelayTest(
        allProxies[index],
        groups[index].now,
        groupNow,
        regions
      )

      const result: Promise<void>[] = []
      const runningList: Promise<void>[] = []
      for (const proxy of sorted) {
        const promise = Promise.resolve().then(async () => {
          let res: IMihomoDelay | undefined
          try {
            res = await mihomoProxyDelay(proxy.name, groups[index].testUrl, getProviderName(proxy))
          } catch {
            // ignore
          }
          const groupName = groups[index].name
          let groupResults = pendingDelayResults.current.get(groupName)
          if (!groupResults) {
            groupResults = new Map()
            pendingDelayResults.current.set(groupName, groupResults)
          }
          groupResults.set(proxy.name, {
            time: new Date().toISOString(),
            delay: res?.delay ?? 0
          })

          let groupDone = pendingDelayDone.current.get(index)
          if (!groupDone) {
            groupDone = new Set()
            pendingDelayDone.current.set(index, groupDone)
          }
          groupDone.add(proxy.name)

          scheduleFlushDelayResults()
        })
        result.push(promise)
        const running = promise.then(() => {
          runningList.splice(runningList.indexOf(running), 1)
        })
        runningList.push(running)
        if (runningList.length >= (delayTestConcurrency || 50)) {
          await Promise.race(runningList)
        }
      }
      await Promise.all(result)
      flushDelayResults()
    },
    [
      allProxies,
      groups,
      appConfig?.proxyAutoSwitch?.regions,
      delayTestConcurrency,
      scheduleFlushDelayResults,
      flushDelayResults,
      setIsOpen
    ]
  )

  const calcCols = useCallback((): number => {
    if (proxyCols !== 'auto') {
      return parseInt(proxyCols)
    }
    if (window.matchMedia('(min-width: 1536px)').matches) return 7
    if (window.matchMedia('(min-width: 1280px)').matches) return 6
    if (window.matchMedia('(min-width: 1024px)').matches) return 5
    if (window.matchMedia('(min-width: 768px)').matches) return 4
    return 3
  }, [proxyCols])

  useEffect(() => {
    const handleResize = (): void => {
      setCols(calcCols())
    }

    handleResize() // 初始化
    window.addEventListener('resize', handleResize)

    return (): void => {
      window.removeEventListener('resize', handleResize)
    }
  }, [calcCols])

  const renderGroupContent = useCallback(
    (index: number) => {
      if (
        groups[index]?.icon &&
        groups[index].icon.startsWith('http') &&
        !localStorage.getItem(groups[index].icon)
      ) {
        getImageDataURL(groups[index].icon)
          .then((dataURL) => {
            localStorage.setItem(groups[index].icon, dataURL)
            mutate()
          })
          .catch(() => {})
      }
      return groups[index] ? (
        <div
          className={`w-full ${index === groupCounts.length - 1 && !isOpen[index] ? 'pb-1' : ''}`}
        >
          <div
            role="button"
            tabIndex={0}
            onClick={() => {
              setIsOpen((prev) => {
                const newOpen = [...prev]
                newOpen[index] = !prev[index]
                return newOpen
              })
            }}
            onKeyDown={(e) => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault()
                setIsOpen((prev) => {
                  const newOpen = [...prev]
                  newOpen[index] = !prev[index]
                  return newOpen
                })
              }
            }}
            className="proxy-group-header"
          >
            <div className="flex min-w-0 items-center gap-1.5 flex-1 overflow-hidden">
              {groups[index].icon ? (
                <Avatar
                  className="bg-transparent shrink-0"
                  style={{ width: 16, height: 16 }}
                  radius="sm"
                  src={
                    groups[index].icon.startsWith('<svg')
                      ? `data:image/svg+xml;utf8,${groups[index].icon}`
                      : localStorage.getItem(groups[index].icon) || groups[index].icon
                  }
                />
              ) : null}
              <span title={groups[index].name} className="flag-emoji proxy-group-name truncate">
                {groups[index].name}
              </span>
              {/* 类型和当前节点合成一条弱化的元信息，不各自占一格视觉重量 */}
              <span className="flag-emoji proxy-group-meta truncate">
                {groups[index].type}
                {groups[index].now ? ` · ${groups[index].now}` : ''}
              </span>
            </div>
            {/* 搜索 / 定位 / 测速常驻在每一个组标题上。十几个组就是几十个等亮度的
                图标，比组名还抢眼。默认压暗，悬停该组标题（或键盘聚焦进来）才亮起。 */}
            <div
              className="proxy-group-actions flex items-center gap-0.5 shrink-0"
              onClick={(e) => e.stopPropagation()}
              onPointerDown={(e) => e.stopPropagation()}
              onKeyDown={(e) => e.stopPropagation()}
            >
              {proxyDisplayMode === 'full' && (
                <span className="text-tiny text-foreground-400 mr-1">
                  {groups[index].all.length}
                </span>
              )}
              <CollapseInput
                title={t('proxies.search.placeholder')}
                value={searchValue[index]}
                onValueChange={(v) => {
                  setSearchValue((prev) => {
                    const newSearchValue = [...prev]
                    newSearchValue[index] = v
                    return newSearchValue
                  })
                }}
              />
              <Button
                title={t('proxies.locate')}
                variant="light"
                size="sm"
                isIconOnly
                onPress={() => {
                  if (!isOpen[index]) {
                    setIsOpen((prev) => {
                      const newOpen = [...prev]
                      newOpen[index] = true
                      return newOpen
                    })
                  }
                  let i = 0
                  for (let j = 0; j < index; j++) {
                    i += groupCounts[j]
                  }
                  i += Math.floor(
                    allProxies[index].findIndex((proxy) => proxy.name === groups[index].now) / cols
                  )
                  virtuosoRef.current?.scrollToIndex({
                    index: Math.floor(i),
                    align: 'start'
                  })
                }}
              >
                <FaLocationCrosshairs className="text-medium text-foreground-400" />
              </Button>
              <Button
                title={t('proxies.delay.test')}
                variant="light"
                isLoading={(delaying[index]?.size ?? 0) > 0}
                size="sm"
                isIconOnly
                onPress={() => {
                  onGroupDelay(index)
                }}
              >
                <MdOutlineSpeed className="text-medium text-foreground-400" />
              </Button>
            </div>
            <IoIosArrowBack
              className={`proxy-group-chevron transition duration-200 text-small text-foreground-400 shrink-0 ${isOpen[index] ? '-rotate-90' : ''}`}
            />
          </div>
        </div>
      ) : (
        <div>Never See This</div>
      )
    },
    [
      groups,
      groupCounts,
      isOpen,
      proxyDisplayMode,
      t,
      searchValue,
      delaying,
      mutate,
      setIsOpen,
      allProxies,
      cols,
      virtuosoRef,
      onGroupDelay
    ]
  )

  const renderItemContent = useCallback(
    (index: number, groupIndex: number) => {
      let innerIndex = index
      groupCounts.slice(0, groupIndex).forEach((count) => {
        innerIndex -= count
      })
      // 一个组的节点区是一整块连续面板，由多个虚拟滚动行拼成。
      // 只有首行倒上圆角、末行倒下圆角，中间行零间距直接贴上去。
      const isFirstRow = innerIndex === 0
      const isLastRow = innerIndex === groupCounts[groupIndex] - 1
      const isLastOfAll = groupIndex === groupCounts.length - 1 && isLastRow
      return allProxies[groupIndex] ? (
        <div
          style={
            proxyCols !== 'auto'
              ? { gridTemplateColumns: `repeat(${proxyCols}, minmax(0, 1fr))` }
              : {}
          }
          className={`proxy-grid-row ${proxyCols === 'auto' ? 'grid-cols-3 md:grid-cols-4 lg:grid-cols-5 xl:grid-cols-6 2xl:grid-cols-7' : ''} ${isFirstRow ? 'proxy-grid-row--first' : ''} ${isLastRow ? 'proxy-grid-row--last' : ''} ${isLastOfAll ? 'mb-3' : ''}`}
        >
          {Array.from({ length: cols }).map((_, i) => {
            if (!allProxies[groupIndex][innerIndex * cols + i]) return null
            return (
              <ProxyItem
                key={allProxies[groupIndex][innerIndex * cols + i].name}
                mutateProxies={mutate}
                onProxyDelay={onProxyDelay}
                onSelect={onChangeProxy}
                proxy={allProxies[groupIndex][innerIndex * cols + i]}
                group={groups[groupIndex]}
                proxyDisplayMode={proxyDisplayMode}
                selected={
                  allProxies[groupIndex][innerIndex * cols + i]?.name === groups[groupIndex].now
                }
                isGroupTesting={
                  delaying[groupIndex]?.has(allProxies[groupIndex][innerIndex * cols + i].name) ??
                  false
                }
              />
            )
          })}
        </div>
      ) : (
        <div>Never See This</div>
      )
    },
    [
      groupCounts,
      allProxies,
      proxyCols,
      cols,
      groups,
      proxyDisplayMode,
      delaying,
      mutate,
      onProxyDelay,
      onChangeProxy
    ]
  )

  return (
    <BasePage
      title={t('proxies.title')}
      header={
        <Dropdown placement="bottom-end">
          <DropdownTrigger>
            <Button
              size="sm"
              isIconOnly
              variant="light"
              className="app-nodrag"
              title={t('proxies.settings')}
            >
              <HiOutlineAdjustmentsHorizontal className="text-lg" />
            </Button>
          </DropdownTrigger>
          <DropdownMenu
            aria-label={t('proxies.settings')}
            className="min-w-64 p-1"
            onAction={(key) => {
              switch (key) {
                case 'show-hidden':
                  setShowHidden((prev) => !prev)
                  break
                case 'hide-unavailable':
                  void patchAppConfig({
                    hideUnavailableProxies: !appConfig?.hideUnavailableProxies
                  })
                  break
                case 'order-default':
                  void patchAppConfig({ proxyDisplayOrder: 'default' })
                  break
                case 'order-delay':
                  void patchAppConfig({ proxyDisplayOrder: 'delay' })
                  break
                case 'order-name':
                  void patchAppConfig({ proxyDisplayOrder: 'name' })
                  break
                case 'mode-simple':
                  void patchAppConfig({ proxyDisplayMode: 'simple' })
                  break
                case 'mode-full':
                  void patchAppConfig({ proxyDisplayMode: 'full' })
                  break
                case 'auto-switch':
                  setIsAutoSwitchOpen(true)
                  break
              }
            }}
          >
            <DropdownSection title={t('proxies.settings.visibility')} showDivider>
              <DropdownItem
                key="show-hidden"
                startContent={<MdFilterAlt className="text-lg" />}
                endContent={showHidden ? <MdCheck className="text-lg text-primary" /> : null}
              >
                {t(showHidden ? 'proxies.hiddenGroups.hide' : 'proxies.hiddenGroups.show')}
              </DropdownItem>
              <DropdownItem
                key="hide-unavailable"
                startContent={<MdVisibilityOff className="text-lg" />}
                endContent={
                  appConfig?.hideUnavailableProxies ? (
                    <MdCheck className="text-lg text-primary" />
                  ) : null
                }
              >
                {t(
                  appConfig?.hideUnavailableProxies
                    ? 'proxies.hideUnavailable.enabled'
                    : 'proxies.hideUnavailable.disabled'
                )}
              </DropdownItem>
            </DropdownSection>
            <DropdownSection title={t('proxies.settings.order')} showDivider>
              <DropdownItem
                key="order-default"
                startContent={<TbCircleLetterD className="text-lg" />}
                endContent={
                  proxyDisplayOrder === 'default' ? (
                    <MdCheck className="text-lg text-primary" />
                  ) : null
                }
              >
                {t('proxies.order.default')}
              </DropdownItem>
              <DropdownItem
                key="order-delay"
                startContent={<MdOutlineSpeed className="text-lg" />}
                endContent={
                  proxyDisplayOrder === 'delay' ? (
                    <MdCheck className="text-lg text-primary" />
                  ) : null
                }
              >
                {t('proxies.order.delay')}
              </DropdownItem>
              <DropdownItem
                key="order-name"
                startContent={<RxLetterCaseCapitalize className="text-lg" />}
                endContent={
                  proxyDisplayOrder === 'name' ? <MdCheck className="text-lg text-primary" /> : null
                }
              >
                {t('proxies.order.name')}
              </DropdownItem>
            </DropdownSection>
            <DropdownSection title={t('proxies.settings.mode')}>
              <DropdownItem
                key="mode-simple"
                startContent={<CgDetailsLess className="text-lg" />}
                endContent={
                  proxyDisplayMode === 'simple' ? (
                    <MdCheck className="text-lg text-primary" />
                  ) : null
                }
              >
                {t('proxies.mode.simple')}
              </DropdownItem>
              <DropdownItem
                key="mode-full"
                startContent={<CgDetailsMore className="text-lg" />}
                endContent={
                  proxyDisplayMode === 'full' ? <MdCheck className="text-lg text-primary" /> : null
                }
              >
                {t('proxies.mode.full')}
              </DropdownItem>
            </DropdownSection>
            <DropdownSection title={t('proxies.autoSwitch.title')}>
              <DropdownItem
                key="auto-switch"
                startContent={<MdOutlineSpeed className="text-lg" />}
                endContent={
                  appConfig?.proxyAutoSwitch?.enabled ? (
                    <MdCheck className="text-lg text-primary" />
                  ) : null
                }
              >
                {t('proxies.autoSwitch.title')}
              </DropdownItem>
            </DropdownSection>
          </DropdownMenu>
        </Dropdown>
      }
    >
      <>
        {mode === 'direct' ? (
          <div className="h-full w-full flex justify-center items-center">
            <div className="flex flex-col items-center">
              <MdDoubleArrow className="text-foreground-500 text-[100px]" />
              <h2 className="text-foreground-500 text-large">{t('proxies.mode.direct')}</h2>
            </div>
          </div>
        ) : (
          <div className="page-body flex flex-col">
            <AutoSwitchStatus
              enabled={appConfig?.proxyAutoSwitch?.enabled}
              state={autoSwitchState}
              isChecking={autoSwitchChecking}
              onOpenSettings={() => setIsAutoSwitchOpen(true)}
              onRunCheck={onRunAutoSwitchCheck}
            />
            {/* Reset Virtuoso's measured sizes after toggling unavailable proxy filtering. */}
            <div className="min-h-0 flex-1">
              <GroupedVirtuoso
                key={appConfig?.hideUnavailableProxies ? 'hide-unavailable' : 'show-unavailable'}
                ref={virtuosoRef}
                style={{ height: '100%' }}
                groupCounts={groupCounts}
                // 与 --row-h-node(-full) + .proxy-grid-row 的纵向 padding 对齐
                defaultItemHeight={proxyDisplayMode === 'full' ? 56 : 42}
                increaseViewportBy={{ top: 150, bottom: 150 }}
                overscan={200}
                computeItemKey={(index, groupIndex) => {
                  // index 是全局扁平行号，减去前面各组行数得到组内行号。
                  // 用该行首个节点名做 key，防止排序后行号变化让 Virtuoso 误判新行。
                  let innerIndex = index
                  for (let g = 0; g < groupIndex; g++) innerIndex -= groupCounts[g]
                  const proxy = allProxies[groupIndex]?.[innerIndex * cols]
                  return proxy ? `${groupIndex}-${proxy.name}` : `${groupIndex}-${index}`
                }}
                groupContent={renderGroupContent}
                itemContent={renderItemContent}
              />
            </div>
          </div>
        )}
        <AutoSwitchModal
          isOpen={isAutoSwitchOpen}
          onOpenChange={setIsAutoSwitchOpen}
          groups={groups}
        />
      </>
    </BasePage>
  )
}

export default Proxies
