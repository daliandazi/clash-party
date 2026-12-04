import React, { useCallback } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'
import {
  mihomoHotReloadConfig,
  navigateMainWindow,
  patchAppConfig as patchAppConfigIpc,
  patchControledMihomoConfig as patchControledMihomoConfigIpc
} from '@renderer/utils/ipc'
import { usePopoverToast } from '../components/toast'
import { Cell, Group, Switch } from '../components/ui'
import { SubPage } from '../nav'
import { DEFAULT_CONTROL_SNIFF, DEFAULT_MIHOMO_SNIFFER_CONFIG } from '../../../../shared/appConfig'

// 只读展示嗅探端口列表，空则「未设置」
function formatPorts(ports: (number | string)[] | undefined): string {
  const arr = ports ?? []
  return arr.length === 0 ? '未设置' : arr.join(', ')
}

const SnifferPage: React.FC = () => {
  const { appConfig, mutateAppConfig } = useAppConfig()
  const { controledMihomoConfig, mutateControledMihomoConfig } = useControledMihomoConfig()
  const toast = usePopoverToast()

  const controlSniff = appConfig?.controlSniff ?? DEFAULT_CONTROL_SNIFF
  const sniffer = controledMihomoConfig?.sniffer

  const enable = sniffer?.enable ?? DEFAULT_MIHOMO_SNIFFER_CONFIG.enable
  const overrideDestination =
    sniffer?.['override-destination'] ?? DEFAULT_MIHOMO_SNIFFER_CONFIG['override-destination']
  const forceDnsMapping =
    sniffer?.['force-dns-mapping'] ?? DEFAULT_MIHOMO_SNIFFER_CONFIG['force-dns-mapping']
  const parsePureIp = sniffer?.['parse-pure-ip'] ?? DEFAULT_MIHOMO_SNIFFER_CONFIG['parse-pure-ip']

  const httpPorts = formatPorts(sniffer?.sniff?.HTTP?.ports)
  const tlsPorts = formatPorts(sniffer?.sniff?.TLS?.ports)
  const quicPorts = formatPorts(sniffer?.sniff?.QUIC?.ports)

  // 接管嗅探开关：与侧栏 sniff-card 一致，改完热更新内核
  const toggleControlSniff = useCallback(async () => {
    try {
      await patchAppConfigIpc({ controlSniff: !controlSniff })
      mutateAppConfig()
      await mihomoHotReloadConfig()
    } catch (e) {
      toast(String(e))
      mutateAppConfig()
    }
  }, [controlSniff, mutateAppConfig, toast])

  // 单个嗅探字段即时提交：与旧 sniffer.tsx 保存逻辑一致，接管时热更新内核
  const patchSniffer = useCallback(
    async (patch: Partial<IMihomoSnifferConfig>): Promise<void> => {
      try {
        await patchControledMihomoConfigIpc({ sniffer: patch })
        mutateControledMihomoConfig()
        if (controlSniff) {
          await mihomoHotReloadConfig()
        }
      } catch (e) {
        toast(String(e))
        mutateControledMihomoConfig()
      }
    },
    [controlSniff, mutateControledMihomoConfig, toast]
  )

  return (
    <SubPage title="嗅探">
      <Group title="接管">
        <Cell title="接管嗅探" right={<Switch on={controlSniff} onToggle={toggleControlSniff} />} />
      </Group>

      <Group title="嗅探设置">
        <Cell
          title="启用嗅探"
          right={<Switch on={enable} onToggle={() => void patchSniffer({ enable: !enable })} />}
        />
        <Cell
          title="覆盖目标地址"
          right={
            <Switch
              on={overrideDestination}
              onToggle={() => void patchSniffer({ 'override-destination': !overrideDestination })}
            />
          }
        />
        <Cell
          title="强制 DNS 映射"
          right={
            <Switch
              on={forceDnsMapping}
              onToggle={() => void patchSniffer({ 'force-dns-mapping': !forceDnsMapping })}
            />
          }
        />
        <Cell
          title="解析纯 IP"
          right={
            <Switch
              on={parsePureIp}
              onToggle={() => void patchSniffer({ 'parse-pure-ip': !parsePureIp })}
            />
          }
        />
      </Group>

      <Group title="嗅探端口">
        <Cell title="HTTP" value={httpPorts} />
        <Cell title="TLS" value={tlsPorts} />
        <Cell title="QUIC" value={quicPorts} />
      </Group>

      <div className="card">
        <Cell
          title="编辑全部嗅探设置"
          value="窗口"
          onClick={() => void navigateMainWindow('/sniffer')}
        />
      </div>
    </SubPage>
  )
}

export default SnifferPage
