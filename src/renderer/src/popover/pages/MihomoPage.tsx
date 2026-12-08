import React, { useCallback, useEffect, useMemo, useState } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'
import {
  clearMihomoVersionCache,
  openUrl,
  fetchMihomoTags,
  installSpecificMihomoCore,
  mihomoHotReloadConfig,
  mihomoUpgrade,
  mihomoUpgradeGeo,
  mihomoUpgradeUI,
  mihomoVersion,
  patchAppConfig as patchAppConfigIpc,
  patchControledMihomoConfig as patchControledMihomoConfigIpc,
  restartCore,
  triggerSysProxy
} from '@renderer/utils/ipc'
import { platform } from '@renderer/utils/init'
import { getError, ipCIDRValidator, isValid, isValidListenAddress } from '@renderer/utils/validate'
import useSWR from 'swr'
import { SubPage } from '../nav'
import {
  Cell,
  Empty,
  Group,
  ListField,
  NumberField,
  SearchBox,
  Segmented,
  Switch,
  TextField
} from '../components/ui'
import { usePopoverToast } from '../components/toast'
import {
  DEFAULT_MIHOMO_LAN_ALLOWED_IPS,
  DEFAULT_MIHOMO_PORTS,
  DEFAULT_MIHOMO_SKIP_AUTH_PREFIXES
} from '../../../../shared/appConfig'
import './mihomo.css'

// 日志级别常用项（保留当前值再可选其余常用级别；这里固定给出最常用四项 + silent）
const LOG_LEVEL_OPTIONS: { value: LogLevel; label: string }[] = [
  { value: 'info', label: '信息' },
  { value: 'warning', label: '警告' },
  { value: 'error', label: '错误' },
  { value: 'debug', label: '调试' },
  { value: 'silent', label: '静默' }
]

const CORE_OPTIONS: { value: 'mihomo' | 'mihomo-smart'; label: string }[] = [
  { value: 'mihomo', label: '稳定版' },
  { value: 'mihomo-smart', label: '智能版' }
]

const FIND_PROCESS_OPTIONS: { value: FindProcessMode; label: string }[] = [
  { value: 'strict', label: '严格' },
  { value: 'off', label: '关闭' },
  { value: 'always', label: '始终' }
]

const SMART_STRATEGY_OPTIONS: {
  value: 'sticky-sessions' | 'round-robin'
  label: string
}[] = [
  { value: 'sticky-sessions', label: '粘性会话' },
  { value: 'round-robin', label: '轮询' }
]

const STARTUP_MODE_OPTIONS: { value: 'log' | 'post-up'; label: string }[] = [
  { value: 'log', label: '日志' },
  { value: 'post-up', label: '网络就绪' }
]

interface WebUIPanelOption {
  name: string
  url: string
}

const WEBUI_PANEL_OPTIONS: WebUIPanelOption[] = [
  {
    name: 'zashboard',
    url: 'https://github.com/Zephyruso/zashboard/releases/latest/download/dist.zip'
  },
  {
    name: 'metacubexd',
    url: 'https://github.com/MetaCubeX/metacubexd/archive/refs/heads/gh-pages.zip'
  },
  {
    name: 'yacd-meta',
    url: 'https://github.com/MetaCubeX/Yacd-meta/archive/refs/heads/gh-pages.zip'
  },
  {
    name: 'yacd',
    url: 'https://github.com/haishanh/yacd/archive/refs/heads/gh-pages.zip'
  },
  {
    name: 'razord-meta',
    url: 'https://github.com/MetaCubeX/Razord-meta/archive/refs/heads/gh-pages.zip'
  }
]

const DEFAULT_WEBUI_PANEL_URL = WEBUI_PANEL_OPTIONS[0].url

const MihomoPage: React.FC = () => {
  const { appConfig, mutateAppConfig } = useAppConfig()
  const { controledMihomoConfig, mutateControledMihomoConfig } = useControledMihomoConfig()
  const showToast = usePopoverToast()
  const { data: coreVersion, mutate: mutateCoreVersion } = useSWR('mihomoVersion', mihomoVersion)

  const core = appConfig?.core ?? 'mihomo'
  const enableSmartCore = appConfig?.enableSmartCore ?? false
  // 分段选择只提供 mihomo / mihomo-smart 两档；alpha / specific 归到 stable 一档显示
  const selectedCore: 'mihomo' | 'mihomo-smart' =
    core === 'mihomo-smart' ? 'mihomo-smart' : 'mihomo'

  const logLevel = controledMihomoConfig?.['log-level'] ?? 'info'
  const ipv6 = controledMihomoConfig?.ipv6 ?? false
  const allowLan = controledMihomoConfig?.['allow-lan'] ?? false
  const unifiedDelay = controledMihomoConfig?.['unified-delay'] ?? false
  const tcpConcurrent = controledMihomoConfig?.['tcp-concurrent'] ?? false
  const findProcessMode = controledMihomoConfig?.['find-process-mode'] ?? 'strict'
  const mixedPort = controledMihomoConfig?.['mixed-port'] ?? DEFAULT_MIHOMO_PORTS.mixed
  const socksPort = controledMihomoConfig?.['socks-port'] ?? DEFAULT_MIHOMO_PORTS.socks
  const httpPort = controledMihomoConfig?.port ?? DEFAULT_MIHOMO_PORTS.http
  const redirPort = controledMihomoConfig?.['redir-port'] ?? DEFAULT_MIHOMO_PORTS.redir
  const tproxyPort = controledMihomoConfig?.['tproxy-port'] ?? DEFAULT_MIHOMO_PORTS.tproxy

  // 端口：旧代码把用户看到的端口存在 appConfig.showXxxPort，内核实际端口存在 controled 配置。
  // 显示值优先取 showXxxPort，回退到内核端口。
  const enableMixedPort = appConfig?.enableMixedPort ?? true
  const enableSocksPort = appConfig?.enableSocksPort ?? true
  const enableHttpPort = appConfig?.enableHttpPort ?? true
  const enableRedirPort = appConfig?.enableRedirPort ?? false
  const enableTproxyPort = appConfig?.enableTproxyPort ?? false
  const mixedPortValue = appConfig?.showMixedPort ?? mixedPort
  const socksPortValue = appConfig?.showSocksPort ?? socksPort
  const httpPortValue = appConfig?.showHttpPort ?? httpPort
  const redirPortValue = appConfig?.showRedirPort ?? redirPort
  const tproxyPortValue = appConfig?.showTproxyPort ?? tproxyPort

  // 局域网
  const lanAllowedIps = controledMihomoConfig?.['lan-allowed-ips'] ?? DEFAULT_MIHOMO_LAN_ALLOWED_IPS
  const lanDisallowedIps = controledMihomoConfig?.['lan-disallowed-ips'] ?? []

  // 外部控制器 / 用户验证
  const externalController = controledMihomoConfig?.['external-controller'] ?? ''
  const secret = controledMihomoConfig?.secret ?? ''
  const authentication = controledMihomoConfig?.authentication ?? []
  const skipAuthPrefixes =
    controledMihomoConfig?.['skip-auth-prefixes'] ?? DEFAULT_MIHOMO_SKIP_AUTH_PREFIXES

  // Web 面板
  const externalUi = controledMihomoConfig?.['external-ui'] ?? ''
  const externalUiUrl = controledMihomoConfig?.['external-ui-url'] ?? DEFAULT_WEBUI_PANEL_URL
  const enableExternalUi = externalUi === 'ui'

  // profile 相关
  const storeSelected = controledMihomoConfig?.profile?.['store-selected'] ?? true
  const storeFakeIp = controledMihomoConfig?.profile?.['store-fake-ip'] ?? true

  // 内核日志（appConfig）
  const disableCoreLog = appConfig?.disableCoreLog ?? false
  const maxLogDays = appConfig?.maxLogDays ?? 7
  const maxLogFileSize = appConfig?.maxLogFileSize ?? 10

  // Smart 内核
  const enableSmartOverride = appConfig?.enableSmartOverride ?? true
  const smartCoreUseLightGBM = appConfig?.smartCoreUseLightGBM ?? false
  const smartCoreCollectData = appConfig?.smartCoreCollectData ?? false
  const smartCoreStrategy = appConfig?.smartCoreStrategy ?? 'sticky-sessions'
  const smartCollectorSize = appConfig?.smartCollectorSize ?? 100

  // 内核启动方式
  const coreStartupMode = appConfig?.coreStartupMode ?? 'log'
  const diffWorkDir = appConfig?.diffWorkDir ?? false
  const testProfileOnStart = appConfig?.testProfileOnStart ?? true

  const [panelPicker, setPanelPicker] = useState(false)
  const [upgradingExternalUi, setUpgradingExternalUi] = useState(false)

  const [specificPicker, setSpecificPicker] = useState(false)
  const [tags, setTags] = useState<{ name: string; zipball_url: string; tarball_url: string }[]>([])
  const [loadingTags, setLoadingTags] = useState(false)
  const [searchTerm, setSearchTerm] = useState('')
  const [selectedTag, setSelectedTag] = useState(appConfig?.specificVersion ?? '')
  const [installing, setInstalling] = useState(false)

  const externalControllerError = useMemo(() => {
    const result = isValidListenAddress(externalController)
    return isValid(result) ? null : (getError(result) ?? '格式错误')
  }, [externalController])

  // 切换内核：与旧设置页 handleConfigChangeWithRestart 一致
  // 切到 smart 时若未开启 enableSmartCore 会先补齐该开关，保证内核能正常下载/运行
  const changeCore = useCallback(
    async (next: 'mihomo' | 'mihomo-smart') => {
      if (next === core) return
      try {
        // 切换到智能内核时确保 enableSmartCore 打开（旧逻辑依赖该开关决定是否提供 smart 内核）
        if (next === 'mihomo-smart' && !enableSmartCore) {
          await patchAppConfigIpc({ enableSmartCore: true })
        }
        await patchAppConfigIpc({ core: next })
        await restartCore()
      } catch (e) {
        showToast('切换内核失败：' + String(e))
      } finally {
        mutateAppConfig()
        await mutateCoreVersion().catch(() => undefined)
      }
    },
    [core, enableSmartCore, showToast, mutateAppConfig, mutateCoreVersion]
  )

  const restart = useCallback(async () => {
    try {
      await restartCore()
      showToast('内核已重启')
    } catch (e) {
      showToast('重启内核失败：' + String(e))
    } finally {
      await mutateCoreVersion().catch(() => undefined)
    }
  }, [showToast, mutateCoreVersion])

  const upgradeCore = useCallback(async () => {
    if (!window.confirm('确定要升级内核吗？')) return
    try {
      await mihomoUpgrade()
      showToast('内核升级完成')
    } catch (e) {
      showToast('升级内核失败：' + String(e))
    }
  }, [showToast])

  // 与旧内核页 onChangeNeedRestart 一致：写配置后按 useHotReloadProfile 热重载或重启内核才生效
  const patchControledMihomoConfig = useCallback(
    async (value: Partial<IMihomoConfig>) => {
      try {
        await patchControledMihomoConfigIpc(value)
      } catch (e) {
        showToast('设置失败：' + String(e))
        mutateControledMihomoConfig()
        return
      }
      try {
        if (appConfig?.useHotReloadProfile) await mihomoHotReloadConfig()
        else await restartCore()
      } catch (e) {
        showToast('应用设置失败：' + String(e))
      } finally {
        mutateControledMihomoConfig()
      }
    },
    [appConfig?.useHotReloadProfile, mutateControledMihomoConfig, showToast]
  )

  // appConfig 写操作（不重启内核的部分设置共用）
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

  // Smart 内核相关：写 appConfig 后热重载，让后端按新配置重新生成 Smart Override
  const patchSmartConfig = useCallback(
    async (value: Partial<IAppConfig>) => {
      try {
        await patchAppConfigIpc(value)
      } catch (e) {
        showToast('设置失败：' + String(e))
        mutateAppConfig()
        return
      }
      try {
        await mihomoHotReloadConfig()
      } catch (e) {
        showToast('应用设置失败：' + String(e))
      } finally {
        mutateAppConfig()
      }
    },
    [mutateAppConfig, showToast]
  )

  // 内核启动方式相关：写 appConfig 后必须重启内核
  const patchAppConfigAndRestart = useCallback(
    async (value: Partial<IAppConfig>) => {
      try {
        await patchAppConfigIpc(value)
      } catch (e) {
        showToast('设置失败：' + String(e))
        mutateAppConfig()
        return
      }
      try {
        await restartCore()
      } catch (e) {
        showToast('重启内核失败：' + String(e))
      } finally {
        mutateAppConfig()
      }
    },
    [mutateAppConfig, showToast]
  )

  // 端口：先写 appConfig 的显示/启用状态，再写内核端口并热重载/重启
  const patchPort = useCallback(
    async (show: Partial<IAppConfig>, controled: Partial<IMihomoConfig>, syncSysProxy = false) => {
      try {
        await patchAppConfigIpc(show)
        mutateAppConfig()
      } catch (e) {
        showToast('设置失败：' + String(e))
        mutateAppConfig()
        return
      }
      await patchControledMihomoConfig(controled)
      if (syncSysProxy && appConfig?.sysProxy?.enable) {
        try {
          await triggerSysProxy(true)
        } catch (e) {
          showToast('系统代理刷新失败：' + String(e))
        }
      }
    },
    [appConfig?.sysProxy?.enable, mutateAppConfig, patchControledMihomoConfig, showToast]
  )

  const commitMixedPort = useCallback(
    (value: number) => {
      void patchPort({ showMixedPort: value }, { 'mixed-port': enableMixedPort ? value : 0 }, true)
    },
    [enableMixedPort, patchPort]
  )

  const toggleMixedPort = useCallback(() => {
    void patchPort(
      { enableMixedPort: !enableMixedPort },
      { 'mixed-port': !enableMixedPort ? mixedPortValue : 0 }
    )
  }, [enableMixedPort, patchPort, mixedPortValue])

  const commitSocksPort = useCallback(
    (value: number) => {
      void patchPort({ showSocksPort: value }, { 'socks-port': enableSocksPort ? value : 0 })
    },
    [enableSocksPort, patchPort]
  )

  const toggleSocksPort = useCallback(() => {
    void patchPort(
      { enableSocksPort: !enableSocksPort },
      { 'socks-port': !enableSocksPort ? socksPortValue : 0 }
    )
  }, [enableSocksPort, patchPort, socksPortValue])

  const commitHttpPort = useCallback(
    (value: number) => {
      void patchPort({ showHttpPort: value }, { port: enableHttpPort ? value : 0 })
    },
    [enableHttpPort, patchPort]
  )

  const toggleHttpPort = useCallback(() => {
    void patchPort(
      { enableHttpPort: !enableHttpPort },
      { port: !enableHttpPort ? httpPortValue : 0 }
    )
  }, [enableHttpPort, patchPort, httpPortValue])

  const commitRedirPort = useCallback(
    (value: number) => {
      void patchPort({ showRedirPort: value }, { 'redir-port': enableRedirPort ? value : 0 })
    },
    [enableRedirPort, patchPort]
  )

  const toggleRedirPort = useCallback(() => {
    void patchPort(
      { enableRedirPort: !enableRedirPort },
      { 'redir-port': !enableRedirPort ? redirPortValue : 0 }
    )
  }, [enableRedirPort, patchPort, redirPortValue])

  const commitTproxyPort = useCallback(
    (value: number) => {
      void patchPort({ showTproxyPort: value }, { 'tproxy-port': enableTproxyPort ? value : 0 })
    },
    [enableTproxyPort, patchPort]
  )

  const toggleTproxyPort = useCallback(() => {
    void patchPort(
      { enableTproxyPort: !enableTproxyPort },
      { 'tproxy-port': !enableTproxyPort ? tproxyPortValue : 0 }
    )
  }, [enableTproxyPort, patchPort, tproxyPortValue])

  const commitExternalController = useCallback(
    (value: string) => {
      const trimmed = value.trim()
      const result = isValidListenAddress(trimmed)
      if (!isValid(result)) {
        showToast(getError(result) ?? '外部控制器地址格式错误')
        return
      }
      if (trimmed === externalController.trim()) return
      void patchControledMihomoConfig({ 'external-controller': trimmed })
    },
    [externalController, patchControledMihomoConfig, showToast]
  )

  const generateSecret = useCallback(() => {
    const chars = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789'
    const randomSecret = Array.from(
      { length: 8 },
      () => chars[Math.floor(Math.random() * chars.length)]
    ).join('')
    void patchControledMihomoConfig({ secret: randomSecret })
  }, [patchControledMihomoConfig])

  const commitSecret = useCallback(
    (value: string) => {
      if (value !== secret) void patchControledMihomoConfig({ secret: value })
    },
    [patchControledMihomoConfig, secret]
  )

  const toggleExternalUi = useCallback(() => {
    void patchControledMihomoConfig({ 'external-ui': enableExternalUi ? '' : 'ui' })
  }, [enableExternalUi, patchControledMihomoConfig])

  const upgradeExternalUi = useCallback(async () => {
    setUpgradingExternalUi(true)
    try {
      await mihomoUpgradeUI()
      showToast('Web 面板更新完成')
    } catch (e) {
      showToast('更新 Web 面板失败：' + String(e))
    } finally {
      setUpgradingExternalUi(false)
    }
  }, [showToast])

  const saveExternalUiUrl = useCallback(
    async (url: string) => {
      await patchControledMihomoConfig({ 'external-ui-url': url })
      await upgradeExternalUi()
    },
    [patchControledMihomoConfig, upgradeExternalUi]
  )

  const openExternalUi = useCallback(() => {
    try {
      let controller = externalController.trim()
      if (controller.startsWith(':')) controller = `127.0.0.1${controller}`
      if (controller.startsWith('0.0.0.0:')) {
        controller = controller.replace('0.0.0.0:', '127.0.0.1:')
      }
      if (controller.startsWith('[::]:')) controller = controller.replace('[::]:', '[::1]:')

      const controllerUrl = new URL(`http://${controller}`)
      const hostname = controllerUrl.hostname.replace(/^\[|\]$/g, '')
      const params = new URLSearchParams({
        hostname,
        port: controllerUrl.port
      })
      if (secret) params.set('secret', secret)

      const panelName = externalUiUrl.toLowerCase()
      let webUiUrl = `${controllerUrl.origin}/ui/?${params.toString()}`
      if (panelName.includes('zashboard') || panelName.includes('metacubexd')) {
        webUiUrl = `${controllerUrl.origin}/ui/#/setup?${params.toString()}`
      } else if (panelName.includes('razord')) {
        params.set('host', hostname)
        params.delete('hostname')
        webUiUrl = `${controllerUrl.origin}/ui/#/proxies?${params.toString()}`
      }

      void openUrl(webUiUrl)
    } catch {
      showToast('外部控制器地址无效')
    }
  }, [externalController, externalUiUrl, secret, showToast])

  const invalidLanAllowedIps = lanAllowedIps.some((value) => !ipCIDRValidator(value))
  const invalidLanDisallowedIps = lanDisallowedIps.some((value) => !ipCIDRValidator(value))

  const commitLanAllowedIps = useCallback(
    (value: string[]) => {
      if (value.some((entry) => !ipCIDRValidator(entry))) {
        showToast('含有无效 IP/CIDR 网段，未保存')
        return
      }
      void patchControledMihomoConfig({ 'lan-allowed-ips': value })
    },
    [patchControledMihomoConfig, showToast]
  )

  const commitLanDisallowedIps = useCallback(
    (value: string[]) => {
      if (value.some((entry) => !ipCIDRValidator(entry))) {
        showToast('含有无效 IP/CIDR 网段，未保存')
        return
      }
      void patchControledMihomoConfig({ 'lan-disallowed-ips': value })
    },
    [patchControledMihomoConfig, showToast]
  )

  const commitAuthentication = useCallback(
    (value: string[]) => {
      void patchControledMihomoConfig({ authentication: value })
    },
    [patchControledMihomoConfig]
  )

  const commitSkipAuthPrefixes = useCallback(
    (value: string[]) => {
      void patchControledMihomoConfig({ 'skip-auth-prefixes': value })
    },
    [patchControledMihomoConfig]
  )

  const changeLogLevel = useCallback(
    (level: LogLevel) => {
      void patchControledMihomoConfig({ 'log-level': level })
    },
    [patchControledMihomoConfig]
  )

  const toggleIpv6 = useCallback(() => {
    void patchControledMihomoConfig({ ipv6: !ipv6 })
  }, [ipv6, patchControledMihomoConfig])

  const toggleAllowLan = useCallback(() => {
    void patchControledMihomoConfig({ 'allow-lan': !allowLan })
  }, [allowLan, patchControledMihomoConfig])

  const toggleUnifiedDelay = useCallback(() => {
    void patchControledMihomoConfig({ 'unified-delay': !unifiedDelay })
  }, [unifiedDelay, patchControledMihomoConfig])

  const toggleTcpConcurrent = useCallback(() => {
    void patchControledMihomoConfig({ 'tcp-concurrent': !tcpConcurrent })
  }, [tcpConcurrent, patchControledMihomoConfig])

  const changeFindProcessMode = useCallback(
    (mode: FindProcessMode) => {
      void patchControledMihomoConfig({ 'find-process-mode': mode })
    },
    [patchControledMihomoConfig]
  )

  const toggleStoreSelected = useCallback(() => {
    void patchControledMihomoConfig({ profile: { 'store-selected': !storeSelected } })
  }, [patchControledMihomoConfig, storeSelected])

  const toggleStoreFakeIp = useCallback(() => {
    void patchControledMihomoConfig({ profile: { 'store-fake-ip': !storeFakeIp } })
  }, [patchControledMihomoConfig, storeFakeIp])

  const upgradeGeo = useCallback(async () => {
    try {
      await mihomoUpgradeGeo()
      showToast('GEO 数据库更新完成')
    } catch (e) {
      showToast('更新失败：' + String(e))
    }
  }, [showToast])

  const loadSpecificTags = useCallback(
    async (forceRefresh: boolean) => {
      setLoadingTags(true)
      try {
        const data = await fetchMihomoTags(forceRefresh)
        setTags(Array.isArray(data) ? data : [])
      } catch (e) {
        showToast('获取版本列表失败：' + String(e))
        setTags([])
      } finally {
        setLoadingTags(false)
      }
    },
    [showToast]
  )

  const refreshSpecificTags = useCallback(async () => {
    try {
      await clearMihomoVersionCache()
      await loadSpecificTags(true)
    } catch (e) {
      showToast('刷新版本列表失败：' + String(e))
    }
  }, [loadSpecificTags, showToast])

  useEffect(() => {
    if (specificPicker) {
      void loadSpecificTags(false)
    }
  }, [specificPicker, loadSpecificTags])

  const filteredTags = tags.filter((tag) =>
    tag.name.toLowerCase().includes(searchTerm.toLowerCase())
  )

  const installSpecificCore = useCallback(async () => {
    if (!selectedTag) return
    setInstalling(true)
    try {
      await installSpecificMihomoCore(selectedTag)
      await patchAppConfigIpc({ core: 'mihomo-specific', specificVersion: selectedTag })
      await restartCore()
      setSpecificPicker(false)
      showToast('指定版本内核已安装并重启')
    } catch (e) {
      showToast('安装失败：' + String(e))
    } finally {
      setInstalling(false)
      mutateAppConfig()
      await mutateCoreVersion().catch(() => undefined)
    }
  }, [mutateAppConfig, mutateCoreVersion, selectedTag, showToast])

  // 二级视图：指定内核版本
  if (specificPicker) {
    return (
      <SubPage
        title="指定内核版本"
        action={
          <button
            className="mini-btn primary"
            disabled={!selectedTag || installing}
            onClick={() => void installSpecificCore()}
          >
            {installing ? '安装中…' : '安装'}
          </button>
        }
      >
        <SearchBox value={searchTerm} onChange={setSearchTerm} placeholder="搜索版本" />
        <Group title="版本列表" footer={loadingTags ? '读取中…' : undefined}>
          {filteredTags.length === 0 ? (
            <Empty>{loadingTags ? '读取中…' : '没有匹配的版本'}</Empty>
          ) : (
            filteredTags.map((tag) => (
              <button
                key={tag.name}
                className={`mihomo-version-item ${selectedTag === tag.name ? 'on' : ''}`}
                onClick={() => setSelectedTag(tag.name)}
              >
                <span className="mihomo-version-name">{tag.name}</span>
                {selectedTag === tag.name ? (
                  <span className="mihomo-version-check">当前</span>
                ) : null}
              </button>
            ))
          )}
        </Group>
        <Group title="操作">
          <Cell title="刷新版本列表" onClick={() => void refreshSpecificTags()} />
        </Group>
      </SubPage>
    )
  }

  // 二级视图：Web 面板选择
  if (panelPicker) {
    return (
      <SubPage title="Web 面板">
        <Group title="内置面板" footer="选择一个面板会自动下载并热重载内核配置。">
          {WEBUI_PANEL_OPTIONS.map((panel) => (
            <Cell
              key={panel.url}
              title={panel.name}
              value={externalUiUrl === panel.url ? '当前' : undefined}
              onClick={() => void saveExternalUiUrl(panel.url)}
            />
          ))}
        </Group>
        <Group title="自定义地址">
          <TextField
            label="下载地址"
            value={externalUiUrl}
            placeholder="https://…/dist.zip"
            onCommit={(url) => void saveExternalUiUrl(url.trim())}
          />
        </Group>
      </SubPage>
    )
  }

  return (
    <SubPage title="内核">
      <Group title="内核">
        <Cell
          title="当前内核"
          right={<Segmented value={selectedCore} options={CORE_OPTIONS} onChange={changeCore} />}
        />
        <Cell title="内核版本" value={coreVersion?.version ?? '-'} />
        <Cell title="重启内核" onClick={restart} />
        <Cell title="升级内核" onClick={upgradeCore} />
        <Cell title="安装指定版本" value="列表" onClick={() => setSpecificPicker(true)} />
      </Group>

      <Group title="端口">
        <Cell title="混合端口" right={<Switch on={enableMixedPort} onToggle={toggleMixedPort} />} />
        <NumberField
          label="混合端口号"
          value={mixedPortValue}
          min={0}
          max={65535}
          onCommit={commitMixedPort}
        />
        <Cell
          title="Socks 端口"
          right={<Switch on={enableSocksPort} onToggle={toggleSocksPort} />}
        />
        <NumberField
          label="Socks 端口号"
          value={socksPortValue}
          min={0}
          max={65535}
          onCommit={commitSocksPort}
        />
        <Cell title="HTTP 端口" right={<Switch on={enableHttpPort} onToggle={toggleHttpPort} />} />
        <NumberField
          label="HTTP 端口号"
          value={httpPortValue}
          min={0}
          max={65535}
          onCommit={commitHttpPort}
        />
        {platform !== 'win32' ? (
          <>
            <Cell
              title="Redir 端口"
              right={<Switch on={enableRedirPort} onToggle={toggleRedirPort} />}
            />
            <NumberField
              label="Redir 端口号"
              value={redirPortValue}
              min={0}
              max={65535}
              onCommit={commitRedirPort}
            />
          </>
        ) : null}
        {platform === 'linux' ? (
          <>
            <Cell
              title="TProxy 端口"
              right={<Switch on={enableTproxyPort} onToggle={toggleTproxyPort} />}
            />
            <NumberField
              label="TProxy 端口号"
              value={tproxyPortValue}
              min={0}
              max={65535}
              onCommit={commitTproxyPort}
            />
          </>
        ) : null}
        <Cell title="允许局域网" right={<Switch on={allowLan} onToggle={toggleAllowLan} />} />
      </Group>

      {allowLan ? (
        <Group
          title="局域网"
          footer={
            invalidLanAllowedIps || invalidLanDisallowedIps
              ? '含有无效 IP/CIDR 网段时不会被保存。'
              : undefined
          }
        >
          <ListField
            value={lanAllowedIps}
            placeholder="每行一个，如：0.0.0.0/0"
            onCommit={commitLanAllowedIps}
          />
          <ListField
            value={lanDisallowedIps}
            placeholder="每行一个，如：10.0.0.0/8"
            onCommit={commitLanDisallowedIps}
          />
        </Group>
      ) : null}

      <Group
        title="外部控制器"
        footer={externalControllerError ? `地址格式错误：${externalControllerError}` : undefined}
      >
        <TextField
          label="监听地址"
          value={externalController}
          placeholder="127.0.0.1:9090"
          onCommit={commitExternalController}
        />
        <Cell title="生成密钥" onClick={generateSecret} />
        <TextField label="密钥" value={secret} secret onCommit={commitSecret} />
      </Group>

      {externalController.trim() ? (
        <Group title="Web 面板">
          <Cell
            title="Web 面板"
            right={<Switch on={enableExternalUi} onToggle={toggleExternalUi} />}
          />
          {enableExternalUi ? (
            <>
              <Cell
                title="面板"
                value={
                  WEBUI_PANEL_OPTIONS.find((panel) => panel.url === externalUiUrl)?.name ?? '自定义'
                }
                onClick={() => setPanelPicker(true)}
              />
              <Cell
                title="更新面板"
                value={upgradingExternalUi ? '更新中…' : undefined}
                onClick={() => void upgradeExternalUi()}
              />
              <Cell title="打开面板" onClick={openExternalUi} />
            </>
          ) : null}
        </Group>
      ) : null}

      <Group title="用户验证">
        <ListField
          value={authentication}
          placeholder="每行一个，如 user:pass"
          onCommit={commitAuthentication}
        />
        <ListField
          value={skipAuthPrefixes}
          placeholder="每行一个，如 127.0.0.1/32"
          onCommit={commitSkipAuthPrefixes}
        />
      </Group>

      <Group title="内核行为">
        <Cell
          title="进程查找"
          right={
            <Segmented
              value={findProcessMode}
              options={FIND_PROCESS_OPTIONS}
              onChange={changeFindProcessMode}
            />
          }
        />
        <Cell
          title="TCP 并发"
          right={<Switch on={tcpConcurrent} onToggle={toggleTcpConcurrent} />}
        />
        <Cell
          title="记住选择的节点"
          right={<Switch on={storeSelected} onToggle={toggleStoreSelected} />}
        />
        <Cell
          title="记住 Fake IP"
          right={<Switch on={storeFakeIp} onToggle={toggleStoreFakeIp} />}
        />
      </Group>

      <Group title="内核日志">
        <Cell
          title="关闭内核日志"
          right={
            <Switch
              on={disableCoreLog}
              onToggle={() => void patchAppConfig({ disableCoreLog: !disableCoreLog })}
            />
          }
        />
        <NumberField
          label="日志保留天数"
          value={maxLogDays}
          unit="天"
          min={0}
          onCommit={(value) => void patchAppConfig({ maxLogDays: value })}
        />
        <NumberField
          label="日志文件大小上限"
          value={maxLogFileSize}
          unit="MB"
          min={1}
          onCommit={(value) => void patchAppConfig({ maxLogFileSize: value })}
        />
      </Group>

      {core === 'mihomo-smart' ? (
        <Group title="Smart 内核">
          <Cell
            title="Smart 覆写"
            right={
              <Switch
                on={enableSmartOverride}
                onToggle={() =>
                  void patchSmartConfig({ enableSmartOverride: !enableSmartOverride })
                }
              />
            }
          />
          <Cell
            title="策略"
            right={
              <Segmented
                value={smartCoreStrategy}
                options={SMART_STRATEGY_OPTIONS}
                onChange={(strategy) => void patchSmartConfig({ smartCoreStrategy: strategy })}
              />
            }
          />
          <Cell
            title="使用 LightGBM"
            right={
              <Switch
                on={smartCoreUseLightGBM}
                onToggle={() =>
                  void patchSmartConfig({ smartCoreUseLightGBM: !smartCoreUseLightGBM })
                }
              />
            }
          />
          <Cell
            title="收集数据"
            right={
              <Switch
                on={smartCoreCollectData}
                onToggle={() =>
                  void patchSmartConfig({ smartCoreCollectData: !smartCoreCollectData })
                }
              />
            }
          />
          <NumberField
            label="采集数据上限"
            value={smartCollectorSize}
            unit="MB"
            min={1}
            onCommit={(value) => void patchSmartConfig({ smartCollectorSize: value })}
          />
        </Group>
      ) : null}

      <Group title="内核启动">
        <Cell
          title="启动方式"
          right={
            <Segmented
              value={coreStartupMode}
              options={STARTUP_MODE_OPTIONS}
              onChange={(mode) => void patchAppConfigAndRestart({ coreStartupMode: mode })}
            />
          }
        />
        <Cell
          title="独立工作目录"
          right={
            <Switch
              on={diffWorkDir}
              onToggle={() => void patchAppConfigAndRestart({ diffWorkDir: !diffWorkDir })}
            />
          }
        />
        <Cell
          title="启动时测试订阅"
          right={
            <Switch
              on={testProfileOnStart}
              onToggle={() => void patchAppConfig({ testProfileOnStart: !testProfileOnStart })}
            />
          }
        />
      </Group>

      <Group title="其它">
        <Cell
          title="日志级别"
          right={
            <Segmented value={logLevel} options={LOG_LEVEL_OPTIONS} onChange={changeLogLevel} />
          }
        />
        <Cell title="IPv6" right={<Switch on={ipv6} onToggle={toggleIpv6} />} />
        <Cell title="统一延迟" right={<Switch on={unifiedDelay} onToggle={toggleUnifiedDelay} />} />
        <Cell title="更新 GEO 数据库" onClick={upgradeGeo} />
      </Group>
    </SubPage>
  )
}

export default MihomoPage
