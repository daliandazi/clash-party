import React, { useCallback } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'
import {
  mihomoHotReloadConfig,
  patchAppConfig as patchAppConfigIpc,
  patchControledMihomoConfig as patchControledMihomoConfigIpc
} from '@renderer/utils/ipc'
import { usePopoverToast } from '../components/toast'
import { Cell, Group, ListField, Switch, TextField } from '../components/ui'
import { SubPage } from '../nav'
import { DEFAULT_CONTROL_SNIFF, DEFAULT_MIHOMO_SNIFFER_CONFIG } from '../../../../shared/appConfig'

// 逗号分隔端口文本 → 数组，与旧 sniffer.tsx 的 handleSniffPortChange 一致（不做端口号校验）。
function parsePorts(value: string): (number | string)[] {
  return value.split(',').map((port) => port.trim())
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

  const httpPorts = sniffer?.sniff?.HTTP?.ports ?? DEFAULT_MIHOMO_SNIFFER_CONFIG.sniff.HTTP.ports
  const tlsPorts = sniffer?.sniff?.TLS?.ports ?? DEFAULT_MIHOMO_SNIFFER_CONFIG.sniff.TLS.ports
  // QUIC 仅用于设置页编辑，不属于默认下发配置（与旧 sniffer.tsx 一致）。
  const quicPorts = sniffer?.sniff?.QUIC?.ports ?? []

  const skipDomain = sniffer?.['skip-domain'] ?? DEFAULT_MIHOMO_SNIFFER_CONFIG['skip-domain']
  const forceDomain = sniffer?.['force-domain'] ?? []
  const skipDstAddress =
    sniffer?.['skip-dst-address'] ?? DEFAULT_MIHOMO_SNIFFER_CONFIG['skip-dst-address']
  const skipSrcAddress = sniffer?.['skip-src-address'] ?? []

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

  // 覆盖目标地址开关：旧页面同时写入顶层与 HTTP 的 override-destination，端口沿用当前 HTTP 端口。
  const toggleOverrideDestination = useCallback(async () => {
    const next = !overrideDestination
    await patchSniffer({
      'override-destination': next,
      sniff: {
        HTTP: {
          'override-destination': next,
          ports: httpPorts
        }
      }
    })
  }, [overrideDestination, httpPorts, patchSniffer])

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
            <Switch on={overrideDestination} onToggle={() => void toggleOverrideDestination()} />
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
        <TextField
          label="HTTP"
          value={httpPorts.join(',')}
          placeholder="端口号，使用英文逗号分割"
          onCommit={(v) => void patchSniffer({ sniff: { HTTP: { ports: parsePorts(v) } } })}
        />
        <TextField
          label="TLS"
          value={tlsPorts.join(',')}
          placeholder="端口号，使用英文逗号分割"
          onCommit={(v) => void patchSniffer({ sniff: { TLS: { ports: parsePorts(v) } } })}
        />
        <TextField
          label="QUIC"
          value={quicPorts.join(',')}
          placeholder="端口号，使用英文逗号分割"
          onCommit={(v) => void patchSniffer({ sniff: { QUIC: { ports: parsePorts(v) } } })}
        />
      </Group>

      <Group title="跳过域名嗅探">
        <ListField
          value={skipDomain}
          placeholder="每行一个，如：+.push.apple.com"
          onCommit={(v) => void patchSniffer({ 'skip-domain': v })}
        />
      </Group>

      <Group title="强制域名嗅探">
        <ListField
          value={forceDomain}
          placeholder="每行一个，如：v2ex.com"
          onCommit={(v) => void patchSniffer({ 'force-domain': v })}
        />
      </Group>

      <Group title="跳过目标地址嗅探">
        <ListField
          value={skipDstAddress}
          placeholder="每行一个，如：1.1.1.1/32"
          onCommit={(v) => void patchSniffer({ 'skip-dst-address': v })}
        />
      </Group>

      <Group title="跳过来源地址嗅探">
        <ListField
          value={skipSrcAddress}
          placeholder="每行一个，如：192.168.1.1/24"
          onCommit={(v) => void patchSniffer({ 'skip-src-address': v })}
        />
      </Group>
    </SubPage>
  )
}

export default SnifferPage
