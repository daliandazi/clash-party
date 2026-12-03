import React, { memo, useCallback } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'
import {
  checkAutoRun,
  checkMihomoCorePermissions,
  enableAutoRun,
  navigateMainWindow,
  quitApp,
  restartAsAdmin,
  showErrorDialog,
  showTunPermissionDialog,
  triggerSysProxy,
  updateTrayIconImmediate
} from '@renderer/utils/ipc'
import { invoke as ipcInvoke, send as ipcSend } from '@renderer/utils/bridge'
import { platform } from '@renderer/utils/init'
import { SettingsGlyph, ChevronIcon } from '../components/icons'

interface CellProps {
  glyph: string
  color: string
  title: string
  value?: string
  onClick?: () => void
  right?: React.ReactNode
}

const Cell = memo(function Cell({ glyph, color, title, value, onClick, right }: CellProps) {
  const chevron = right ?? (
    <>
      {value ? <span className="v">{value}</span> : null}
      <ChevronIcon />
    </>
  )
  return (
    <div className="cell" onClick={onClick} role="button">
      <SettingsGlyph name={glyph} color={color} />
      <span className="t">{title}</span>
      {chevron}
    </div>
  )
})

const Switch = memo(function Switch({ on, onToggle }: { on: boolean; onToggle: () => void }) {
  return (
    <button
      className={`switch ${on ? 'on' : ''}`}
      onClick={(e) => {
        e.stopPropagation()
        onToggle()
      }}
      aria-pressed={on}
    />
  )
})

const SettingsTab: React.FC = () => {
  const { appConfig, patchAppConfig } = useAppConfig()
  const { controledMihomoConfig, patchControledMihomoConfig } = useControledMihomoConfig()

  const sysProxyEnabled = appConfig?.sysProxy?.enable ?? false
  const tunEnabled = controledMihomoConfig?.tun?.enable ?? false
  const sniffEnabled = controledMihomoConfig?.sniffer?.enable ?? false

  const toggleSysProxy = useCallback(async () => {
    const enable = !sysProxyEnabled
    updateTrayIconImmediate(enable, tunEnabled)
    try {
      await patchAppConfig({ sysProxy: { enable } })
      await triggerSysProxy(enable)
      ipcSend('updateFloatingWindow')
      ipcSend('updateTrayMenu')
    } catch (e) {
      await patchAppConfig({ sysProxy: { enable: !enable } })
      updateTrayIconImmediate(!enable, tunEnabled)
      console.error('[popover] sysproxy failed', e)
    }
  }, [sysProxyEnabled, tunEnabled, patchAppConfig])

  // 与侧栏 TUN 开关同一流程：先确认内核权限（macOS 自动申请授权，Windows 提示以管理员重启），
  // 没权限时开 TUN 内核会启动失败，必须先处理
  const toggleTun = useCallback(async () => {
    const enable = !tunEnabled
    updateTrayIconImmediate(sysProxyEnabled, enable)
    try {
      if (enable) {
        const hasPermissions = await checkMihomoCorePermissions().catch(() => true)
        if (!hasPermissions) {
          if (platform === 'win32') {
            if (await showTunPermissionDialog()) await restartAsAdmin()
            updateTrayIconImmediate(sysProxyEnabled, false)
            return
          }
          try {
            await ipcInvoke('requestTunPermissions')
          } catch (e) {
            await showErrorDialog('虚拟网卡授权失败', String(e))
            updateTrayIconImmediate(sysProxyEnabled, false)
            return
          }
        }
        await patchControledMihomoConfig({ tun: { enable }, dns: { enable: true } })
        if (await checkAutoRun().catch(() => false)) await enableAutoRun()
      } else {
        await patchControledMihomoConfig({ tun: { enable } })
      }
      ipcSend('updateFloatingWindow')
      ipcSend('updateTrayMenu')
    } catch (e) {
      console.error('[popover] tun failed', e)
      updateTrayIconImmediate(sysProxyEnabled, tunEnabled)
    }
  }, [tunEnabled, sysProxyEnabled, patchControledMihomoConfig])

  const open = useCallback((route: string) => () => void navigateMainWindow(route), [])

  return (
    <>
      <h1 className="title">设置</h1>

      <div className="group-title">网络</div>
      <div className="card">
        <Cell
          glyph="globe"
          color="#0a84ff"
          title="系统代理"
          right={<Switch on={sysProxyEnabled} onToggle={toggleSysProxy} />}
        />
        <Cell
          glyph="tun"
          color="#5e5ce6"
          title="虚拟网卡（TUN）"
          right={<Switch on={tunEnabled} onToggle={toggleTun} />}
        />
        <Cell glyph="dns" color="#30b0c7" title="DNS" value="覆写" onClick={open('/dns')} />
        <Cell
          glyph="sniff"
          color="#64d2ff"
          title="嗅探"
          value={sniffEnabled ? '开启' : '关闭'}
          onClick={open('/sniffer')}
        />
      </div>

      <div className="group-title">活动</div>
      <div className="card">
        <Cell glyph="conn" color="#30d158" title="连接" onClick={open('/connections')} />
        <Cell glyph="log" color="#8e8e93" title="日志" onClick={open('/logs')} />
        <Cell glyph="chart" color="#ff9f0a" title="流量统计" onClick={open('/traffic')} />
      </div>

      <div className="group-title">高级</div>
      <div className="card">
        <Cell glyph="group" color="#ff375f" title="策略组" onClick={open('/proxies')} />
        <Cell glyph="rule" color="#bf5af2" title="规则" onClick={open('/rules')} />
        <Cell glyph="res" color="#ac8e68" title="外部资源" onClick={open('/resources')} />
        <Cell glyph="edit" color="#ff9500" title="覆写" onClick={open('/override')} />
        <Cell glyph="cpu" color="#636366" title="内核" onClick={open('/mihomo')} />
      </div>

      <div className="group-title">应用</div>
      <div className="card">
        <Cell glyph="gear" color="#8e8e93" title="通用" onClick={open('/settings')} />
      </div>

      <button className="quit" onClick={() => void quitApp()}>
        退出 Clash Party
      </button>
    </>
  )
}

export default memo(SettingsTab)
