import { useTheme } from 'next-themes'
import { Suspense, lazy, useCallback, useEffect, useRef, useState } from 'react'
import { NavigateFunction, useLocation, useNavigate, useRoutes } from 'react-router-dom'
import OutboundModeSwitcher from '@renderer/components/sider/outbound-mode-switcher'
import { Button } from '@heroui/react'
import { IoSettings } from 'react-icons/io5'
import routes, { useDeferredRoutePreload } from '@renderer/routes'
import UpdaterButton from '@renderer/components/updater/updater-button'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { applyTheme, setNativeTheme, setTitleBarOverlay } from '@renderer/utils/ipc'
import { on as ipcOn, removeListener as ipcRemoveListener } from '@renderer/utils/bridge'
import { platform } from '@renderer/utils/init'
import { hasMacOverlayTitleBar } from '@renderer/utils/desktop-behavior'
import type { TitleBarOverlayOptions } from './types/runtime'
import { useTrafficLogger } from '@renderer/hooks/use-traffic-logger'
import { createTourDriver, getDriver, startTourIfNeeded } from '@renderer/utils/tour'
import { hasPendingPluginFile, subscribePluginFile } from '@renderer/utils/plugin-file-open'
import 'driver.js/dist/driver.css'
import { useTranslation } from 'react-i18next'
import { DEFAULT_ENABLE_TRAFFIC_LOGGER } from '../../shared/appConfig'
import { getSiderCardByPath } from './utils/sider'
import { markInitialContentPartReady } from './utils/startup'
import { syncWindowTheme } from './utils/liquid-glass'

export { getDriver }

const siderCardsPromise = import('@renderer/components/sider/sider-cards')
const SiderCards = lazy(() => siderCardsPromise)

const FirstContentReady: React.FC = () => {
  const { appConfig } = useAppConfig()
  const location = useLocation()
  const sent = useRef(false)

  useEffect(() => {
    const ready = Boolean(appConfig) && location.pathname !== '/'
    if (!ready || sent.current) return
    sent.current = true
    markInitialContentPartReady('route')
  }, [appConfig, location.pathname])

  return null
}

const App: React.FC = () => {
  const { t } = useTranslation()
  const { appConfig, patchAppConfig } = useAppConfig()
  const hasAppConfig = Boolean(appConfig)
  const {
    enableTrafficLogger = DEFAULT_ENABLE_TRAFFIC_LOGGER,
    appTheme = 'system',
    customTheme,
    useWindowFrame = false,
    siderWidth = 250,
    lastSelectedSiderCard = 'proxy',
    rememberSelectedSiderCard = false,
    disableAnimations = false
  } = appConfig || {}
  useTrafficLogger(enableTrafficLogger)
  const narrowWidth = platform === 'darwin' ? 70 : 60
  const [siderWidthValue, setSiderWidthValue] = useState(siderWidth)
  const siderWidthValueRef = useRef(siderWidthValue)
  const [resizing, setResizing] = useState(false)
  const resizingRef = useRef(resizing)
  const tourInitialized = useRef(false)
  useDeferredRoutePreload()
  const { setTheme, systemTheme } = useTheme()
  const navigate: NavigateFunction = useNavigate()
  const location = useLocation()
  const page = useRoutes(routes)

  useEffect(() => {
    const openPluginImport = (): void => {
      navigate('/profiles')
    }
    const unsubscribe = subscribePluginFile(openPluginImport)
    if (hasPendingPluginFile()) openPluginImport()
    return unsubscribe
  }, [navigate])

  // 托盘弹窗的二级入口（DNS/日志/规则…）通过 popoverNavigate 事件让主窗口跳转。
  useEffect(() => {
    const handler = (_event: unknown, route: unknown): void => {
      if (typeof route === 'string' && route.startsWith('/')) {
        navigate(route)
      }
    }
    ipcOn('popoverNavigate', handler)
    return () => ipcRemoveListener('popoverNavigate', handler)
  }, [navigate])

  const setTitlebar = useCallback((): void => {
    if (!useWindowFrame && platform !== 'darwin') {
      const options = { height: 47 } as TitleBarOverlayOptions
      try {
        options.color = window.getComputedStyle(document.documentElement).backgroundColor
        options.symbolColor = window.getComputedStyle(document.documentElement).color
        setTitleBarOverlay(options)
      } catch {
        // ignore
      }
    }
  }, [useWindowFrame])

  useEffect(() => {
    setSiderWidthValue(siderWidth)
  }, [siderWidth])

  useEffect(() => {
    if (!hasAppConfig) return
    if (!rememberSelectedSiderCard) return
    const currentSiderCard = getSiderCardByPath(location.pathname)
    if (!currentSiderCard || currentSiderCard === lastSelectedSiderCard) return
    patchAppConfig({ lastSelectedSiderCard: currentSiderCard })
  }, [
    hasAppConfig,
    rememberSelectedSiderCard,
    lastSelectedSiderCard,
    location.pathname,
    patchAppConfig
  ])

  useEffect(() => {
    siderWidthValueRef.current = siderWidthValue
    resizingRef.current = resizing
  }, [siderWidthValue, resizing])

  const onResizeEnd = useCallback((): void => {
    if (resizingRef.current) {
      setResizing(false)
      patchAppConfig({ siderWidth: siderWidthValueRef.current })
    }
  }, [patchAppConfig])

  useEffect(() => {
    if (!tourInitialized.current) {
      tourInitialized.current = true
      createTourDriver(t, navigate)
      startTourIfNeeded()
    }
  }, [t, navigate])

  useEffect(() => {
    setNativeTheme(appTheme)
    syncWindowTheme(appTheme)
    setTheme(appTheme)
    setTitlebar()
  }, [appTheme, systemTheme, setTheme, setTitlebar])

  useEffect(() => {
    applyTheme(customTheme || 'default.css').then(() => {
      setTitlebar()
    })
  }, [customTheme, setTitlebar])

  useEffect(() => {
    window.addEventListener('mouseup', onResizeEnd)
    return (): void => window.removeEventListener('mouseup', onResizeEnd)
  }, [onResizeEnd])

  return (
    <div
      onMouseMove={(e) => {
        if (!resizing) return
        if (e.clientX <= 150) {
          setSiderWidthValue(narrowWidth)
        } else if (e.clientX <= 250) {
          setSiderWidthValue(250)
        } else if (e.clientX >= 400) {
          setSiderWidthValue(400)
        } else {
          setSiderWidthValue(e.clientX)
        }
      }}
      className={`w-full h-screen flex ${resizing ? 'cursor-ew-resize' : ''}`}
    >
      {siderWidthValue === narrowWidth ? (
        <div style={{ width: `${narrowWidth}px` }} className="side h-full flex flex-col">
          <div className="app-drag shrink-0 z-40 h-11.25" />
          <Suspense fallback={<div className="min-h-0 flex-1" />}>
            <SiderCards iconOnly />
          </Suspense>
          <div className="px-2 pt-2 pb-4 flex shrink-0 flex-col items-center space-y-2">
            <OutboundModeSwitcher iconOnly />
            <UpdaterButton iconOnly={true} />
            <Button
              size="sm"
              className="app-nodrag"
              isIconOnly
              color={location.pathname.includes('/settings') ? 'primary' : 'default'}
              variant={location.pathname.includes('/settings') ? 'solid' : 'light'}
              onPress={() => {
                navigate('/settings')
              }}
            >
              <IoSettings className="text-large" />
            </Button>
          </div>
        </div>
      ) : (
        <div
          style={{ width: `${siderWidthValue}px` }}
          className="side h-full flex flex-col overflow-hidden"
        >
          <div
            className={`app-drag shrink-0 z-40 ${hasMacOverlayTitleBar(platform, useWindowFrame) ? 'h-11' : platform === 'linux' ? 'h-8' : 'h-2'}`}
          />
          <div className="sider-section shrink-0">
            <OutboundModeSwitcher />
          </div>
          <div
            className="flex-1 min-h-0 overflow-y-auto no-scrollbar"
            style={{ overflowX: 'clip' }}
          >
            <Suspense fallback={null}>
              <SiderCards />
            </Suspense>
          </div>
          <div className="sider-section sider-footer shrink-0">
            <div
              role="button"
              tabIndex={0}
              className={`app-nodrag sider-item ${location.pathname.includes('/settings') ? 'sider-item--active' : ''} ${disableAnimations ? 'sider-item--no-anim' : ''}`}
              onClick={() => navigate('/settings')}
              onKeyDown={(e) => {
                if (e.key === 'Enter' || e.key === ' ') {
                  e.preventDefault()
                  navigate('/settings')
                }
              }}
            >
              <IoSettings className="sider-icon" />
              <span className="sider-label">{t('common.settings')}</span>
              <UpdaterButton />
            </div>
          </div>
        </div>
      )}

      <div
        onMouseDown={() => {
          setResizing(true)
        }}
        style={{
          position: 'fixed',
          zIndex: 50,
          left: `${siderWidthValue - 2}px`,
          width: '5px',
          height: '100vh',
          cursor: 'ew-resize'
        }}
        className={resizing ? 'bg-primary' : ''}
      />
      <div
        className="side-divider"
        style={{
          width: '1px',
          flexShrink: 0,
          backgroundColor: 'var(--hairline)'
        }}
      />
      <div
        style={{ width: `calc(100% - ${siderWidthValue + 1}px)` }}
        className="main grow h-full overflow-y-auto"
      >
        <Suspense fallback={<div className="h-full w-full bg-content1" />}>
          {page}
          <FirstContentReady />
        </Suspense>
      </div>
    </div>
  )
}

export default App
