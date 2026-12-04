import React, { useCallback, useState } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import {
  checkAutoRun,
  checkUpdate,
  disableAutoRun,
  enableAutoRun,
  getVersion,
  navigateMainWindow,
  patchAppConfig as patchAppConfigIpc,
  updateTrayIcon
} from '@renderer/utils/ipc'
import { platform } from '@renderer/utils/init'
import useSWR from 'swr'
import { SubPage } from '../nav'
import { Cell, Group, Segmented, Switch } from '../components/ui'
import { usePopoverToast } from '../components/toast'

// 延迟测试地址默认值（与旧设置页占位一致）
const DEFAULT_DELAY_TEST_URL = 'https://www.gstatic.com/generate_204'

const THEME_OPTIONS: { value: AppTheme; label: string }[] = [
  { value: 'system', label: '跟随系统' },
  { value: 'light', label: '浅色' },
  { value: 'dark', label: '深色' }
]

const GeneralPage: React.FC = () => {
  const { appConfig, mutateAppConfig } = useAppConfig()
  const showToast = usePopoverToast()
  // 开机启动状态由 Rust 侧维护，读取与切换均走 checkAutoRun / enable / disable
  const { data: autoRunEnabled = false, mutate: mutateAutoRun } = useSWR(
    'checkAutoRun',
    checkAutoRun
  )
  const [version, setVersion] = useState<string>('')

  // 页面挂载时读取应用版本（底部 group-foot 显示）
  React.useEffect(() => {
    getVersion()
      .then((v) => setVersion(v))
      .catch((e) => console.error('[popover] get version failed', e))
  }, [])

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
  const delayTestUrl = appConfig?.delayTestUrl || DEFAULT_DELAY_TEST_URL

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

  const openAllSettings = useCallback(() => {
    void navigateMainWindow('/settings')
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
          title="自动检查更新"
          right={<Switch on={autoCheckUpdate} onToggle={toggleAutoCheckUpdate} />}
        />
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

      <Group title="连接">
        <Cell
          title="切换节点自动断开连接"
          right={<Switch on={autoCloseConnection} onToggle={toggleAutoCloseConnection} />}
        />
        <Cell title="延迟测试地址" sub={delayTestUrl} />
      </Group>

      <Group title="更多">
        <Cell title="全部设置" value="窗口" onClick={openAllSettings} />
        <Cell title="检查更新" onClick={checkUpdateManually} />
      </Group>

      <div className="group-foot">{version ? `Clash Party v${version}` : ''}</div>
    </SubPage>
  )
}

export default GeneralPage
