import React, { useCallback } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'
import {
  mihomoHotReloadConfig,
  mihomoUpgrade,
  mihomoUpgradeGeo,
  mihomoVersion,
  navigateMainWindow,
  patchAppConfig as patchAppConfigIpc,
  patchControledMihomoConfig as patchControledMihomoConfigIpc,
  restartCore
} from '@renderer/utils/ipc'
import useSWR from 'swr'
import { SubPage } from '../nav'
import { Cell, Group, Segmented, Switch } from '../components/ui'
import { usePopoverToast } from '../components/toast'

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
  const mixedPort = controledMihomoConfig?.['mixed-port'] ?? 0
  const socksPort = controledMihomoConfig?.['socks-port'] ?? 0
  const httpPort = controledMihomoConfig?.port ?? 0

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

  const upgradeGeo = useCallback(async () => {
    try {
      await mihomoUpgradeGeo()
      showToast('GEO 数据库更新完成')
    } catch (e) {
      showToast('更新失败：' + String(e))
    }
  }, [showToast])

  const openAllMihomoSettings = useCallback(() => {
    void navigateMainWindow('/mihomo')
  }, [])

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
      </Group>

      <Group title="端口">
        <Cell title="混合端口" value={mixedPort.toString()} />
        <Cell title="Socks 端口" value={socksPort.toString()} />
        <Cell title="HTTP 端口" value={httpPort.toString()} />
        <Cell title="允许局域网" right={<Switch on={allowLan} onToggle={toggleAllowLan} />} />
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
        <Cell title="全部内核设置" value="窗口" onClick={openAllMihomoSettings} />
      </Group>
    </SubPage>
  )
}

export default MihomoPage
