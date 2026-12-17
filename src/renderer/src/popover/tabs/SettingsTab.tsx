import React, { memo, useCallback } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'
import { quitApp, triggerSysProxy, updateTrayIconImmediate } from '@renderer/utils/ipc'
import { Cell, Switch } from '../components/ui'
import { usePopoverNav, type SubPageId } from '../nav'
import { usePopoverTun } from '../use-tun'

/**
 * 设置 tab：所有设置都在弹窗子页面里（旧主窗口已删除）。
 * 分组按使用频率：网络开关 → 活动 → 代理 → 配置 → 应用。
 */
const SettingsTab: React.FC = () => {
  const { appConfig, patchAppConfig } = useAppConfig()
  const { controledMihomoConfig } = useControledMihomoConfig()

  const sysProxyEnabled = appConfig?.sysProxy?.enable ?? false
  const { tunEnabled, toggleTun } = usePopoverTun()
  const sniffEnabled = controledMihomoConfig?.sniffer?.enable ?? false
  const autoSwitchText = appConfig?.proxyAutoSwitch?.enabled ? '开启' : '关闭'

  const toggleSysProxy = useCallback(async () => {
    const enable = !sysProxyEnabled
    updateTrayIconImmediate(enable, tunEnabled)
    try {
      await patchAppConfig({ sysProxy: { enable } })
      await triggerSysProxy(enable)
    } catch (e) {
      await patchAppConfig({ sysProxy: { enable: !enable } })
      updateTrayIconImmediate(!enable, tunEnabled)
      console.error('[popover] sysproxy failed', e)
    }
  }, [sysProxyEnabled, tunEnabled, patchAppConfig])

  const { push } = usePopoverNav()
  const sub = useCallback((page: SubPageId) => () => push(page), [push])

  return (
    <>
      <h1 className="title">设置</h1>

      <div className="card">
        <Cell glyph="rule" color="#007aff" title="分流 · 域名与 IP" onClick={sub('routing')} />
      </div>
      <div className="group-title">网络</div>
      <div className="card">
        <Cell
          glyph="globe"
          color="#0a84ff"
          title="系统代理"
          right={<Switch on={sysProxyEnabled} onToggle={toggleSysProxy} />}
        />
        <Cell glyph="globe" color="#5ac8fa" title="系统代理设置" onClick={sub('sysproxy')} />
        <Cell
          glyph="tun"
          color="#5e5ce6"
          title="虚拟网卡（TUN）"
          right={<Switch on={tunEnabled} onToggle={toggleTun} />}
        />
        <Cell glyph="tun" color="#7d7aff" title="虚拟网卡设置" onClick={sub('tun')} />
        <Cell glyph="dns" color="#30b0c7" title="DNS" onClick={sub('dns')} />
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
        <Cell glyph="chart" color="#ff9f0a" title="流量统计" onClick={sub('traffic')} />
        <Cell glyph="globe" color="#34c759" title="网络" onClick={sub('network')} />
      </div>

      <div className="group-title">代理</div>
      <div className="card">
        <Cell glyph="group" color="#ff375f" title="策略组" onClick={sub('proxies')} />
        <Cell
          glyph="conn"
          color="#32ade6"
          title="自动切换"
          value={autoSwitchText}
          onClick={sub('autoswitch')}
        />
        <Cell glyph="rule" color="#bf5af2" title="规则" onClick={sub('rules')} />
      </div>

      <div className="group-title">配置</div>
      <div className="card">
        <Cell glyph="edit" color="#ff9500" title="订阅管理" onClick={sub('profiles')} />
        <Cell glyph="edit" color="#ff6482" title="覆写" onClick={sub('overrides')} />
        <Cell glyph="res" color="#ac8e68" title="外部资源" onClick={sub('resources')} />
        <Cell glyph="res" color="#a2845e" title="插件" onClick={sub('plugins')} />
        <Cell glyph="cpu" color="#636366" title="内核" onClick={sub('mihomo')} />
      </div>

      <div className="group-title">应用</div>
      <div className="card">
        <Cell glyph="gear" color="#8e8e93" title="通用" onClick={sub('general')} />
        <Cell glyph="res" color="#bf5af2" title="图标" onClick={sub('appicon')} />
        <Cell glyph="gear" color="#5856d6" title="快捷键" onClick={sub('shortcuts')} />
        <Cell glyph="res" color="#007aff" title="备份与同步" onClick={sub('backup')} />
      </div>

      <button className="quit" onClick={() => void quitApp()}>
        退出 Clash Party
      </button>
    </>
  )
}

export default memo(SettingsTab)
