import React, { memo, useCallback } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'
import {
  navigateMainWindow,
  quitApp,
  triggerSysProxy,
  updateTrayIconImmediate
} from '@renderer/utils/ipc'
import { send as ipcSend } from '@renderer/utils/bridge'
import { Cell, Switch } from '../components/ui'
import { usePopoverNav } from '../nav'
import { usePopoverTun } from '../use-tun'

const SettingsTab: React.FC = () => {
  const { appConfig, patchAppConfig } = useAppConfig()
  const { controledMihomoConfig } = useControledMihomoConfig()

  const sysProxyEnabled = appConfig?.sysProxy?.enable ?? false
  const { tunEnabled, toggleTun } = usePopoverTun()
  const sniffEnabled = controledMihomoConfig?.sniffer?.enable ?? false
  // 自动切换开关（运行/暂停的详细信息在子页面里，这里只显示是否开启）
  const autoSwitch = appConfig?.proxyAutoSwitch
  const autoSwitchStateText = autoSwitch?.enabled ? '开启' : '关闭'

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

  const { push } = usePopoverNav()
  // 弹窗内实现的子页面
  const sub = useCallback((page: Parameters<typeof push>[0]) => () => push(page), [push])
  // 仍在主窗口里的完整页面（编辑器 / 长表格）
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
        <Cell glyph="dns" color="#30b0c7" title="DNS" value="覆写" onClick={sub('dns')} />
        <Cell
          glyph="sniff"
          color="#64d2ff"
          title="嗅探"
          value={sniffEnabled ? '开启' : '关闭'}
          onClick={sub('sniffer')}
        />
      </div>

      <div className="group-title">活动</div>
      <div className="card">
        <Cell glyph="conn" color="#30d158" title="连接" onClick={sub('connections')} />
        <Cell glyph="log" color="#8e8e93" title="日志" onClick={sub('logs')} />
        <Cell
          glyph="chart"
          color="#ff9f0a"
          title="流量统计"
          value="窗口"
          onClick={open('/traffic')}
        />
      </div>

      <div className="group-title">高级</div>
      <div className="card">
        <Cell glyph="group" color="#ff375f" title="策略组" onClick={sub('proxies')} />
        <Cell
          glyph="conn"
          color="#32ade6"
          title="自动切换"
          value={autoSwitchStateText}
          onClick={sub('autoswitch')}
        />
        <Cell glyph="rule" color="#bf5af2" title="规则" value="窗口" onClick={open('/rules')} />
        <Cell
          glyph="res"
          color="#ac8e68"
          title="外部资源"
          value="窗口"
          onClick={open('/resources')}
        />
        <Cell glyph="edit" color="#ff9500" title="覆写" value="窗口" onClick={open('/override')} />
        <Cell glyph="cpu" color="#636366" title="内核" onClick={sub('mihomo')} />
      </div>

      <div className="group-title">应用</div>
      <div className="card">
        <Cell glyph="gear" color="#8e8e93" title="通用" onClick={sub('general')} />
      </div>

      <button className="quit" onClick={() => void quitApp()}>
        退出 Clash Party
      </button>
    </>
  )
}

export default memo(SettingsTab)
