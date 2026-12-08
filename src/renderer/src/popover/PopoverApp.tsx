import React, { useCallback, useEffect, useMemo, useState } from 'react'
import { on as ipcOn, removeListener as ipcRemoveListener } from '@renderer/utils/bridge'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { usePopoverConnection } from './use-connection'
import { networkTone } from './logic/network'
import { ConnectIcon, SettingsIcon, SubIcon } from './components/icons'
import { PopoverToastProvider } from './components/toast'
import ConnectTab from './tabs/ConnectTab'
import SubscriptionTab from './tabs/SubscriptionTab'
import SettingsTab from './tabs/SettingsTab'
import { PopoverNavProvider, usePopoverNav } from './nav'
import SubPageHost from './pages/SubPageHost'
import { hasPendingPluginFile, subscribePluginFile } from '@renderer/utils/plugin-file-open'

const TONE_COLOR: Record<string, string> = {
  good: '#28c76f',
  mid: '#f5a524',
  bad: '#ff3b30',
  off: '#8e8e93'
}

const TABS = [
  { label: '连接', icon: ConnectIcon },
  { label: '订阅', icon: SubIcon },
  { label: '设置', icon: SettingsIcon }
]

function readUrlParams(): { tab: number; theme: 'light' | 'dark' | null } {
  const p = new URLSearchParams(window.location.search)
  const tabRaw = p.get('tab')
  const tab = tabRaw !== null ? Number(tabRaw) : 0
  const themeRaw = p.get('theme')
  const theme = themeRaw === 'dark' || themeRaw === 'light' ? themeRaw : null
  return { tab: Number.isFinite(tab) && tab >= 0 && tab <= 2 ? tab : 0, theme }
}

const PopoverApp: React.FC = () => {
  const { appConfig } = useAppConfig()
  const conn = usePopoverConnection()
  const [active, setActive] = useState<number>(() => readUrlParams().tab)
  const nav = usePopoverNav()

  // 应用主题：跟随 appTheme 设置（system 则解析系统深浅色），同时监听系统切换。
  // ?theme=dark/light 可覆盖（用于无头截图）。
  useEffect(() => {
    const override = readUrlParams().theme
    const theme = override ?? appConfig?.appTheme ?? 'system'
    const mq = window.matchMedia('(prefers-color-scheme: dark)')
    const apply = (): void => {
      const dark = theme === 'dark' || (theme === 'system' && mq.matches)
      document.documentElement.dataset.theme = dark ? 'dark' : 'light'
    }
    apply()
    if (theme === 'system') {
      mq.addEventListener('change', apply)
      return () => mq.removeEventListener('change', apply)
    }
    return undefined
  }, [appConfig?.appTheme])

  // 弹窗隐藏 / 文档隐藏时暂停动画。
  useEffect(() => {
    const handler = (_e: unknown, visible: unknown): void => {
      document.documentElement.classList.toggle('paused', visible === false)
    }
    ipcOn('popoverVisibility', handler)
    const onVis = (): void => {
      document.documentElement.classList.toggle('paused', document.hidden)
    }
    document.addEventListener('visibilitychange', onVis)
    return () => {
      ipcRemoveListener('popoverVisibility', handler)
      document.removeEventListener('visibilitychange', onVis)
    }
  }, [])

  const tone = networkTone(conn.selectedDelay, conn.connected)
  const toneColor = TONE_COLOR[tone] ?? TONE_COLOR.off

  const switchTab = useCallback(
    (i: number) => {
      // 切 tab 时退出子页面；再点一次「设置」也回到设置首页
      nav.pop()
      setActive(i)
      document.querySelector('.scroll')?.scrollTo({ top: 0 })
    },
    [nav]
  )

  // 双击 .cpx 拉起 App：跳到插件页，页面挂载后自己从队列里取文件进入安装流程
  useEffect(() => {
    const goPlugins = (): void => {
      setActive(2)
      nav.push('plugins')
    }
    if (hasPendingPluginFile()) goPlugins()
    return subscribePluginFile(goPlugins)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // ?sub=logs 等直接打开子页面（无头截图用）
  useEffect(() => {
    const sub = new URLSearchParams(window.location.search).get('sub')
    if (sub) {
      setActive(2)
      nav.push(sub as never)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  const page = useMemo(() => {
    if (active === 0) return <ConnectTab conn={conn} />
    if (active === 1) return <SubscriptionTab />
    return <SettingsTab />
  }, [active, conn])

  return (
    <div
      className={`popover ${conn.connected ? '' : 'off'}`}
      style={{ ['--tone' as never]: toneColor }}
    >
      <div className={`tone-layer tone-good ${tone === 'good' ? 'on' : ''}`} />
      <div className={`tone-layer tone-mid ${tone === 'mid' ? 'on' : ''}`} />
      <div className={`tone-layer tone-bad ${tone === 'bad' ? 'on' : ''}`} />
      <div className={`tone-layer tone-off ${tone === 'off' ? 'on' : ''}`} />

      {/* 子页面打开时隐藏 tab 首页（保留滚动位置），避免两层内容叠在透明背景上 */}
      <div className="scroll" style={nav.page ? { visibility: 'hidden' } : undefined}>
        {page}
      </div>
      {/* 子页面可从任意 tab 打开（如订阅页的「编辑」），返回即回到原 tab */}
      {nav.page ? <SubPageHost page={nav.page} /> : null}

      <nav className="tabbar">
        <span className="tab-ind" style={{ transform: `translateX(${active * 72}px)` }} />
        {TABS.map((t, i) => {
          const Icon = t.icon
          return (
            <button
              key={t.label}
              className={`tab ${active === i ? 'on' : ''}`}
              onClick={() => switchTab(i)}
            >
              <Icon />
              {t.label}
            </button>
          )
        })}
      </nav>
    </div>
  )
}

export default function PopoverAppWithProviders(): React.ReactElement {
  return (
    <PopoverToastProvider>
      <PopoverNavProvider>
        <PopoverApp />
      </PopoverNavProvider>
    </PopoverToastProvider>
  )
}
