import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { useProfileConfig } from '@renderer/hooks/use-profile-config'
import {
  checkAutoRun,
  checkUpdate,
  closeTrayIcon,
  disableAutoRun,
  enableAutoRun,
  getVersion,
  patchAppConfig as patchAppConfigIpc,
  quitWithoutCore,
  resetAppConfig,
  showTrayIcon,
  startMonitor,
  updateTrayIcon
} from '@renderer/utils/ipc'
import { platform } from '@renderer/utils/init'
import useSWR from 'swr'
import { SubPage } from '../nav'
import { Cell, Group, ListField, NumberField, Segmented, Switch, TextField } from '../components/ui'
import { usePopoverToast } from '../components/toast'
import './general.css'

// 延迟测试地址默认值（与旧设置页占位一致）
const DEFAULT_DELAY_TEST_URL = 'https://www.gstatic.com/generate_204'

const THEME_OPTIONS: { value: AppTheme; label: string }[] = [
  { value: 'system', label: '跟随系统' },
  { value: 'light', label: '浅色' },
  { value: 'dark', label: '深色' }
]

const AUTO_QUIT_MODES: { value: 'core' | 'tray'; label: string }[] = [
  { value: 'core', label: '仅保留内核' },
  { value: 'tray', label: '仅关闭渲染进程' }
]

const TRAY_PROXY_STYLES: { value: 'default' | 'submenu'; label: string }[] = [
  { value: 'default', label: '默认' },
  { value: 'submenu', label: '子菜单' }
]

const GITHUB_PROXY_BUILTINS = [
  'https://gh-proxy.org',
  'https://ghfast.top',
  'https://down.clashparty.org',
  'https://download.mihomo.party'
]

const GITHUB_PROXY_OPTIONS: { value: string; label: string }[] = [
  { value: 'auto', label: '自动（优先代理）' },
  { value: 'direct', label: '直连' },
  { value: 'custom', label: '自定义' },
  { value: 'https://gh-proxy.org', label: 'gh-proxy.org' },
  { value: 'https://ghfast.top', label: 'ghfast.top' },
  { value: 'https://down.clashparty.org', label: 'down.clashparty.org' },
  { value: 'https://download.mihomo.party', label: 'download.mihomo.party' }
]

/** 非内置的代理地址视为自定义地址，下拉选中「自定义」并显示输入框。 */
function isCustomGithubProxy(value: string): boolean {
  return value !== 'auto' && value !== 'direct' && !GITHUB_PROXY_BUILTINS.includes(value)
}

interface SsidProfileRow {
  ssid: string
  profileId: string
}

function ssidRowsFromMap(value: Record<string, string>): SsidProfileRow[] {
  return Object.entries(value).map(([ssid, profileId]) => ({ ssid, profileId }))
}

function ssidMapFromRows(rows: SsidProfileRow[]): Record<string, string> {
  const map: Record<string, string> = {}
  for (const row of rows) {
    const ssid = row.ssid.trim()
    if (ssid) map[ssid] = row.profileId
  }
  return map
}

/**
 * SSID → 订阅 映射编辑：每行一个 SSID + 订阅下拉，点「添加映射」追加一行。
 * 用本地草稿避免输入 SSID 时清空导致整行消失；SSID 失焦、选择订阅或删除时写入配置。
 */
const SsidProfileMapEditor: React.FC<{
  value: Record<string, string>
  profileItems: IProfileItem[]
  onCommit: (next: Record<string, string>) => void
}> = ({ value, profileItems, onCommit }) => {
  const [rows, setRows] = useState<SsidProfileRow[]>(() => ssidRowsFromMap(value))
  const dirty = useRef(false)

  // 首次加载时同步外部值；用户开始编辑后不再回写，避免覆盖输入中的草稿
  useEffect(() => {
    if (!dirty.current) setRows(ssidRowsFromMap(value))
  }, [value])

  const commit = (next: SsidProfileRow[]): void => {
    onCommit(ssidMapFromRows(next))
  }

  const changeSsid = (index: number, ssid: string): void => {
    dirty.current = true
    setRows(rows.map((r, i) => (i === index ? { ...r, ssid } : r)))
  }

  const changeProfile = (index: number, profileId: string): void => {
    const next = rows.map((r, i) => (i === index ? { ...r, profileId } : r))
    dirty.current = true
    setRows(next)
    commit(next)
  }

  const removeRow = (index: number): void => {
    const next = rows.filter((_, i) => i !== index)
    dirty.current = true
    setRows(next)
    commit(next)
  }

  const addRow = (): void => {
    dirty.current = true
    setRows([...rows, { ssid: '', profileId: '' }])
  }

  return (
    <div className="general-ssid-list">
      {rows.map((row, index) => (
        <div className="general-ssid-row" key={index}>
          <input
            className="txt"
            value={row.ssid}
            placeholder="SSID"
            spellCheck={false}
            onChange={(e) => changeSsid(index, e.target.value)}
            onBlur={() => commit(rows)}
          />
          <select
            className="general-select"
            value={row.profileId}
            onChange={(e) => changeProfile(index, e.target.value)}
          >
            <option value="">选择订阅</option>
            {profileItems.map((item) => (
              <option key={item.id} value={item.id}>
                {item.name}
              </option>
            ))}
          </select>
          <button className="mini-btn danger" onClick={() => removeRow(index)}>
            删除
          </button>
        </div>
      ))}
      <button className="mini-btn" onClick={addRow}>
        添加映射
      </button>
    </div>
  )
}

const GeneralPage: React.FC = () => {
  const { appConfig, mutateAppConfig } = useAppConfig()
  const { profileConfig } = useProfileConfig()
  const showToast = usePopoverToast()
  // 开机启动状态由 Rust 侧维护，读取与切换均走 checkAutoRun / enable / disable
  const { data: autoRunEnabled = false, mutate: mutateAutoRun } = useSWR(
    'checkAutoRun',
    checkAutoRun
  )
  const [version, setVersion] = useState<string>('')
  // 自定义 GitHub 代理地址草稿：仅当当前值为自定义地址时显示输入框
  const [customGithubProxy, setCustomGithubProxy] = useState(
    appConfig?.githubProxy && isCustomGithubProxy(appConfig.githubProxy)
      ? appConfig.githubProxy
      : ''
  )

  // 页面挂载时读取应用版本（底部 group-foot 显示）
  useEffect(() => {
    getVersion()
      .then((v) => setVersion(v))
      .catch((e) => console.error('[popover] get version failed', e))
  }, [])

  // 自定义代理地址与当前值保持一致（避免外部修改后输入框残留旧值）
  useEffect(() => {
    const proxy = appConfig?.githubProxy
    if (proxy && isCustomGithubProxy(proxy)) {
      setCustomGithubProxy(proxy)
    }
  }, [appConfig?.githubProxy])

  const silentStart = appConfig?.silentStart ?? false
  const autoCheckUpdate = appConfig?.autoCheckUpdate ?? true
  const appTheme = appConfig?.appTheme ?? 'system'
  const disableTrayIconColor = appConfig?.disableTrayIconColor ?? false
  // 与旧设置页一致：设置了自定义托盘图标时，彩色开关不可用
  const hasCustomTrayIcons = Boolean(
    appConfig?.customTrayIcon || Object.values(appConfig?.customTrayIcons ?? {}).some(Boolean)
  )
  const useDockIcon = appConfig?.useDockIcon ?? true
  const autoCloseConnection = appConfig?.autoCloseConnection ?? true
  const delayTestUrl = appConfig?.delayTestUrl ?? DEFAULT_DELAY_TEST_URL
  const githubProxy = appConfig?.githubProxy ?? 'auto'

  // 启动 / 无内核自动退出
  const autoUpdateProfileOnStart = appConfig?.autoUpdateProfileOnStart ?? true
  const silentUpdate = appConfig?.silentUpdate ?? true
  const autoQuitWithoutCore = appConfig?.autoQuitWithoutCore ?? false
  const autoQuitWithoutCoreMode = appConfig?.autoQuitWithoutCoreMode ?? 'core'
  const autoQuitWithoutCoreDelay = appConfig?.autoQuitWithoutCoreDelay ?? 60

  // 托盘
  const swapTrayClick = appConfig?.swapTrayClick ?? false
  const showTraffic = appConfig?.showTraffic ?? false
  const proxyInTray = appConfig?.proxyInTray ?? true
  const showCurrentProxyInTray = appConfig?.showCurrentProxyInTray ?? false
  const trayProxyGroupStyle = appConfig?.trayProxyGroupStyle ?? 'default'

  // 应用日志
  const disableAppLog = appConfig?.disableAppLog ?? false

  // 订阅 / 测速
  const userAgent = appConfig?.userAgent ?? ''
  const subscriptionTimeout = appConfig?.subscriptionTimeout ?? 30000
  const delayTestConcurrency = appConfig?.delayTestConcurrency ?? 50
  const delayTestTimeout = appConfig?.delayTestTimeout ?? 5000

  // 热重载
  const useHotReloadProfile = appConfig?.useHotReloadProfile ?? false
  const hotReloadProfileAutoCloseConnection =
    appConfig?.hotReloadProfileAutoCloseConnection ?? false

  // Wi-Fi
  const pauseSSID = appConfig?.pauseSSID ?? []
  const disableDnsOnPauseSSID = appConfig?.disableDnsOnPauseSSID ?? false
  const ssidProfileMap = appConfig?.ssidProfileMap ?? {}
  const ssidProfileRestore = appConfig?.ssidProfileRestore ?? false

  const profileItems = useMemo(() => profileConfig?.items ?? [], [profileConfig])

  // 开机启动：先切换，失败时回滚状态并提示
  const toggleAutoRun = useCallback(async () => {
    const enable = !autoRunEnabled
    try {
      if (enable) {
        await enableAutoRun()
      } else {
        await disableAutoRun()
      }
    } catch (e) {
      showToast('开机启动设置失败：' + String(e))
    } finally {
      await mutateAutoRun()
    }
  }, [autoRunEnabled, mutateAutoRun, showToast])

  // 统一的 appConfig 写操作：失败时 toast 提示；mutate 后由 SWR 自动回滚 UI
  const patchAppConfig = useCallback(
    async (value: Partial<IAppConfig>) => {
      try {
        await patchAppConfigIpc(value)
      } catch (e) {
        showToast('设置失败：' + String(e))
      } finally {
        mutateAppConfig()
      }
    },
    [mutateAppConfig, showToast]
  )

  const toggleSilentStart = useCallback(() => {
    void patchAppConfig({ silentStart: !silentStart })
  }, [silentStart, patchAppConfig])

  const toggleAutoCheckUpdate = useCallback(() => {
    void patchAppConfig({ autoCheckUpdate: !autoCheckUpdate })
  }, [autoCheckUpdate, patchAppConfig])

  const toggleAutoUpdateProfileOnStart = useCallback(() => {
    void patchAppConfig({ autoUpdateProfileOnStart: !autoUpdateProfileOnStart })
  }, [autoUpdateProfileOnStart, patchAppConfig])

  const toggleSilentUpdate = useCallback(() => {
    void patchAppConfig({ silentUpdate: !silentUpdate })
  }, [silentUpdate, patchAppConfig])

  const toggleAutoQuitWithoutCore = useCallback(() => {
    void patchAppConfig({ autoQuitWithoutCore: !autoQuitWithoutCore })
  }, [autoQuitWithoutCore, patchAppConfig])

  const changeAutoQuitMode = useCallback(
    async (mode: 'core' | 'tray') => {
      // 与旧设置页一致：切到「仅保留内核」时，延迟不足 5 秒会被一并纠正
      if (mode === 'core' && autoQuitWithoutCoreDelay < 5) {
        await patchAppConfig({ autoQuitWithoutCoreMode: mode, autoQuitWithoutCoreDelay: 5 })
      } else {
        await patchAppConfig({ autoQuitWithoutCoreMode: mode })
      }
    },
    [autoQuitWithoutCoreDelay, patchAppConfig]
  )

  const changeAutoQuitDelay = useCallback(
    (delay: number) => {
      void patchAppConfig({ autoQuitWithoutCoreDelay: delay })
    },
    [patchAppConfig]
  )

  const changeTheme = useCallback(
    (theme: AppTheme) => {
      void patchAppConfig({ appTheme: theme })
    },
    [patchAppConfig]
  )

  // 托盘图标彩色：字段 disableTrayIconColor 取反；写入后刷新托盘图标
  const toggleTrayIconColor = useCallback(async () => {
    try {
      await patchAppConfigIpc({ disableTrayIconColor: !disableTrayIconColor })
      await updateTrayIcon()
    } catch (e) {
      showToast('设置失败：' + String(e))
    } finally {
      mutateAppConfig()
    }
  }, [disableTrayIconColor, mutateAppConfig, showToast])

  const toggleUseDockIcon = useCallback(() => {
    void patchAppConfig({ useDockIcon: !useDockIcon })
  }, [useDockIcon, patchAppConfig])

  const toggleAutoCloseConnection = useCallback(() => {
    void patchAppConfig({ autoCloseConnection: !autoCloseConnection })
  }, [autoCloseConnection, patchAppConfig])

  const changeGithubProxy = useCallback(
    (next: string) => {
      // 选中「自定义」时先落到当前自定义地址（可能为空），下方输入框再补写
      void patchAppConfig({ githubProxy: next === 'custom' ? customGithubProxy : next })
    },
    [customGithubProxy, patchAppConfig]
  )

  const commitCustomGithubProxy = useCallback(
    (next: string) => {
      setCustomGithubProxy(next)
      void patchAppConfig({ githubProxy: next })
    },
    [patchAppConfig]
  )

  const toggleSwapTrayClick = useCallback(async () => {
    try {
      await patchAppConfigIpc({ swapTrayClick: !swapTrayClick })
      // 与旧设置页一致：重建托盘让左右键行为立即生效
      await closeTrayIcon()
      setTimeout(() => {
        void showTrayIcon()
      }, 100)
    } catch (e) {
      showToast('设置失败：' + String(e))
    } finally {
      mutateAppConfig()
    }
  }, [mutateAppConfig, showToast, swapTrayClick])

  const toggleShowTraffic = useCallback(async () => {
    try {
      await patchAppConfigIpc({ showTraffic: !showTraffic })
      await startMonitor()
    } catch (e) {
      showToast('设置失败：' + String(e))
    } finally {
      mutateAppConfig()
    }
  }, [mutateAppConfig, showToast, showTraffic])

  const toggleProxyInTray = useCallback(() => {
    void patchAppConfig({ proxyInTray: !proxyInTray })
  }, [patchAppConfig, proxyInTray])

  const toggleShowCurrentProxyInTray = useCallback(() => {
    void patchAppConfig({ showCurrentProxyInTray: !showCurrentProxyInTray })
  }, [patchAppConfig, showCurrentProxyInTray])

  const changeTrayProxyGroupStyle = useCallback(
    (style: 'default' | 'submenu') => {
      void patchAppConfig({ trayProxyGroupStyle: style })
    },
    [patchAppConfig]
  )

  const toggleDisableAppLog = useCallback(() => {
    void patchAppConfig({ disableAppLog: !disableAppLog })
  }, [disableAppLog, patchAppConfig])

  const commitUserAgent = useCallback(
    (next: string) => {
      void patchAppConfig({ userAgent: next })
    },
    [patchAppConfig]
  )

  const commitSubscriptionTimeout = useCallback(
    (seconds: number) => {
      void patchAppConfig({ subscriptionTimeout: seconds * 1000 })
    },
    [patchAppConfig]
  )

  const commitDelayTestUrl = useCallback(
    (next: string) => {
      void patchAppConfig({ delayTestUrl: next })
    },
    [patchAppConfig]
  )

  const commitDelayTestConcurrency = useCallback(
    (next: number) => {
      void patchAppConfig({ delayTestConcurrency: next })
    },
    [patchAppConfig]
  )

  const commitDelayTestTimeout = useCallback(
    (next: number) => {
      void patchAppConfig({ delayTestTimeout: next })
    },
    [patchAppConfig]
  )

  const toggleUseHotReloadProfile = useCallback(() => {
    void patchAppConfig({ useHotReloadProfile: !useHotReloadProfile })
  }, [patchAppConfig, useHotReloadProfile])

  const toggleHotReloadAutoClose = useCallback(() => {
    void patchAppConfig({
      hotReloadProfileAutoCloseConnection: !hotReloadProfileAutoCloseConnection
    })
  }, [hotReloadProfileAutoCloseConnection, patchAppConfig])

  const commitPauseSSID = useCallback(
    (next: string[]) => {
      void patchAppConfig({ pauseSSID: next })
    },
    [patchAppConfig]
  )

  const toggleDisableDnsOnPauseSSID = useCallback(() => {
    void patchAppConfig({ disableDnsOnPauseSSID: !disableDnsOnPauseSSID })
  }, [disableDnsOnPauseSSID, patchAppConfig])

  const commitSsidProfileMap = useCallback(
    (next: Record<string, string>) => {
      void patchAppConfig({ ssidProfileMap: next })
    },
    [patchAppConfig]
  )

  const toggleSsidProfileRestore = useCallback(() => {
    void patchAppConfig({ ssidProfileRestore: !ssidProfileRestore })
  }, [patchAppConfig, ssidProfileRestore])

  const resetApp = useCallback(() => {
    if (!window.confirm('确定要重置应用吗？')) return
    if (
      !window.confirm(
        '重置将删除所有配置，把软件恢复到初始状态。你的订阅、覆写和脚本都会丢失，确定继续吗？'
      )
    ) {
      return
    }
    void resetAppConfig()
  }, [])

  const checkUpdateManually = useCallback(async () => {
    try {
      const info = await checkUpdate()
      if (info) {
        showToast(`发现新版本 v${info.version}`)
      } else {
        showToast('已是最新版本')
      }
    } catch (e) {
      showToast('检查更新失败：' + String(e))
    }
  }, [showToast])

  return (
    <SubPage title="通用">
      <Group title="启动">
        <Cell title="开机启动" right={<Switch on={autoRunEnabled} onToggle={toggleAutoRun} />} />
        <Cell title="静默启动" right={<Switch on={silentStart} onToggle={toggleSilentStart} />} />
        <Cell
          title="启动时更新订阅"
          right={<Switch on={autoUpdateProfileOnStart} onToggle={toggleAutoUpdateProfileOnStart} />}
        />
        <Cell title="静默更新" right={<Switch on={silentUpdate} onToggle={toggleSilentUpdate} />} />
        <Cell
          title="自动检查更新"
          right={<Switch on={autoCheckUpdate} onToggle={toggleAutoCheckUpdate} />}
        />
        <Cell
          title="无内核时自动退出"
          right={<Switch on={autoQuitWithoutCore} onToggle={toggleAutoQuitWithoutCore} />}
        />
        {autoQuitWithoutCore && (
          <>
            <Cell
              title="退出行为"
              right={
                <Segmented
                  value={autoQuitWithoutCoreMode}
                  options={AUTO_QUIT_MODES}
                  onChange={changeAutoQuitMode}
                />
              }
            />
            <NumberField
              label="退出延迟"
              value={autoQuitWithoutCoreDelay}
              unit="秒"
              min={autoQuitWithoutCoreMode === 'core' ? 5 : 0}
              onCommit={changeAutoQuitDelay}
            />
          </>
        )}
      </Group>

      <Group title="外观">
        <Cell
          title="主题"
          right={<Segmented value={appTheme} options={THEME_OPTIONS} onChange={changeTheme} />}
        />
        <Cell
          title="托盘图标彩色"
          sub={hasCustomTrayIcons ? '已使用自定义托盘图标' : undefined}
          right={
            <Switch
              on={!disableTrayIconColor}
              onToggle={toggleTrayIconColor}
              disabled={hasCustomTrayIcons}
            />
          }
        />
        {platform === 'darwin' && (
          <Cell
            title="显示 Dock 图标"
            right={<Switch on={useDockIcon} onToggle={toggleUseDockIcon} />}
          />
        )}
      </Group>

      <Group title="GitHub 代理">
        <Cell
          title="下载代理"
          right={
            <select
              className="general-select"
              value={isCustomGithubProxy(githubProxy) ? 'custom' : githubProxy}
              onChange={(e) => changeGithubProxy(e.target.value)}
            >
              {GITHUB_PROXY_OPTIONS.map((o) => (
                <option key={o.value} value={o.value}>
                  {o.label}
                </option>
              ))}
            </select>
          }
        />
        {isCustomGithubProxy(githubProxy) && (
          <TextField
            label="自定义代理地址"
            value={customGithubProxy}
            placeholder="https://gh-proxy.example.com"
            onCommit={commitCustomGithubProxy}
          />
        )}
      </Group>

      <Group title="托盘">
        {/* 不提供「隐藏托盘」：托盘图标是打开弹窗的唯一入口 */}
        <Cell
          title="交换托盘左右键功能"
          right={<Switch on={swapTrayClick} onToggle={toggleSwapTrayClick} />}
        />
        {platform !== 'linux' && (
          <>
            <Cell
              title="在托盘显示代理组"
              right={<Switch on={proxyInTray} onToggle={toggleProxyInTray} />}
            />
            {proxyInTray && (
              <>
                <Cell
                  title="在托盘显示当前节点"
                  right={
                    <Switch on={showCurrentProxyInTray} onToggle={toggleShowCurrentProxyInTray} />
                  }
                />
                <Cell
                  title="代理组样式"
                  right={
                    <Segmented
                      value={trayProxyGroupStyle}
                      options={TRAY_PROXY_STYLES}
                      onChange={changeTrayProxyGroupStyle}
                    />
                  }
                />
              </>
            )}
            <Cell
              title={platform === 'darwin' ? '菜单栏显示网速' : '任务栏显示网速'}
              right={<Switch on={showTraffic} onToggle={toggleShowTraffic} />}
            />
          </>
        )}
      </Group>

      <Group title="连接">
        <Cell
          title="切换节点自动断开连接"
          right={<Switch on={autoCloseConnection} onToggle={toggleAutoCloseConnection} />}
        />
      </Group>

      <Group title="订阅">
        <TextField
          label="User-Agent"
          value={userAgent}
          placeholder="默认：mihomo.party/v (clash.meta)"
          onCommit={commitUserAgent}
        />
        <NumberField
          label="订阅超时"
          value={subscriptionTimeout / 1000}
          unit="秒"
          min={30}
          onCommit={commitSubscriptionTimeout}
        />
      </Group>

      <Group title="延迟测试">
        <TextField
          label="延迟测试地址"
          value={delayTestUrl}
          placeholder={DEFAULT_DELAY_TEST_URL}
          onCommit={commitDelayTestUrl}
        />
        <NumberField
          label="并发数"
          value={delayTestConcurrency}
          onCommit={commitDelayTestConcurrency}
        />
        <NumberField
          label="超时"
          value={delayTestTimeout}
          unit="ms"
          onCommit={commitDelayTestTimeout}
        />
      </Group>

      <Group title="热重载订阅">
        <Cell
          title="切换订阅时热重载"
          right={<Switch on={useHotReloadProfile} onToggle={toggleUseHotReloadProfile} />}
        />
        <Cell
          title="热重载时关闭连接"
          sub={!useHotReloadProfile ? '开启热重载后生效' : undefined}
          right={
            <Switch
              on={hotReloadProfileAutoCloseConnection}
              onToggle={toggleHotReloadAutoClose}
              disabled={!useHotReloadProfile}
            />
          }
        />
      </Group>

      <Group title="Wi-Fi">
        <Group title="在这些 SSID 下暂停代理">
          <ListField value={pauseSSID} placeholder="每行一个 SSID" onCommit={commitPauseSSID} />
        </Group>
        <Cell
          title="暂停时关闭 DNS"
          right={<Switch on={disableDnsOnPauseSSID} onToggle={toggleDisableDnsOnPauseSSID} />}
        />
        <Group title="SSID → 订阅映射">
          <SsidProfileMapEditor
            value={ssidProfileMap}
            profileItems={profileItems}
            onCommit={commitSsidProfileMap}
          />
        </Group>
        <Cell
          title="离开指定 Wi-Fi 后恢复订阅"
          right={<Switch on={ssidProfileRestore} onToggle={toggleSsidProfileRestore} />}
        />
      </Group>

      <Group title="应用日志">
        <Cell
          title="禁止写入应用日志"
          right={<Switch on={disableAppLog} onToggle={toggleDisableAppLog} />}
        />
      </Group>

      <Group title="更多">
        <Cell title="重置应用" onClick={resetApp} />
        <Cell title="检查更新" onClick={checkUpdateManually} />
        <Cell title="退出时不停内核" onClick={() => void quitWithoutCore()} />
      </Group>

      <div className="group-foot">{version ? `Clash Party v${version}` : ''}</div>
    </SubPage>
  )
}

export default GeneralPage
