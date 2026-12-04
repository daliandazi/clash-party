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
import { Cell, Group, Segmented, Switch } from '../components/ui'
import { SubPage } from '../nav'
import { DEFAULT_CONTROL_DNS } from '../../../../shared/appConfig'

// 只读展示 nameserver 列表：最多显示前 3 条，超过则追加「等 N 条」
function formatServerList(list: string[] | undefined): string {
  const arr = list ?? []
  if (arr.length === 0) return '未设置'
  const head = arr.slice(0, 3).join(', ')
  return arr.length > 3 ? `${head} 等 ${arr.length} 条` : head
}

const DnsPage: React.FC = () => {
  const { appConfig, mutateAppConfig } = useAppConfig()
  const { controledMihomoConfig, mutateControledMihomoConfig } = useControledMihomoConfig()
  const toast = usePopoverToast()

  const controlDns = appConfig?.controlDns ?? DEFAULT_CONTROL_DNS
  const dns = controledMihomoConfig?.dns

  const enable = dns?.enable ?? true
  const ipv6 = dns?.ipv6 ?? false
  const enhancedMode = dns?.['enhanced-mode'] ?? 'fake-ip'
  const useHosts = dns?.['use-hosts'] ?? false
  const useSystemHosts = dns?.['use-system-hosts'] ?? false

  const nameserverText = formatServerList(dns?.nameserver)
  const defaultNameserverText = formatServerList(dns?.['default-nameserver'])
  const fallbackText = (dns?.fallback?.length ?? 0) > 0 ? '已设置' : '未设置'

  // 接管 DNS 开关：与侧栏 dns-card 一致，改完热更新内核
  const toggleControlDns = useCallback(async () => {
    try {
      await patchAppConfigIpc({ controlDns: !controlDns })
      mutateAppConfig()
      await mihomoHotReloadConfig()
    } catch (e) {
      toast(String(e))
      mutateAppConfig()
    }
  }, [controlDns, mutateAppConfig, toast])

  // 单个 DNS 字段即时提交：与旧 dns.tsx 保存逻辑一致，接管时热更新内核
  const patchDns = useCallback(
    async (patch: Partial<IMihomoDNSConfig>): Promise<void> => {
      try {
        await patchControledMihomoConfigIpc({ dns: patch })
        mutateControledMihomoConfig()
        if (controlDns) {
          await mihomoHotReloadConfig()
        }
      } catch (e) {
        toast(String(e))
        mutateControledMihomoConfig()
      }
    },
    [controlDns, mutateControledMihomoConfig, toast]
  )

  // 接管关闭时子项灰显、开关禁用；标题文字降为灰色
  const label = (text: string): React.ReactNode =>
    controlDns ? text : <span style={{ color: 'var(--text3)' }}>{text}</span>

  return (
    <SubPage title="DNS">
      <Group title="接管">
        <Cell title="接管 DNS" right={<Switch on={controlDns} onToggle={toggleControlDns} />} />
      </Group>

      <Group title="DNS 设置" footer={!controlDns ? '开启接管 DNS 后可修改' : undefined}>
        <Cell
          title={label('启用 DNS')}
          right={
            <Switch
              on={enable}
              onToggle={() => void patchDns({ enable: !enable })}
              disabled={!controlDns}
            />
          }
        />
        <Cell
          title={label('IPv6')}
          right={
            <Switch
              on={ipv6}
              onToggle={() => void patchDns({ ipv6: !ipv6 })}
              disabled={!controlDns}
            />
          }
        />
        <Cell
          title={label('增强模式')}
          right={
            <span
              style={{ opacity: controlDns ? 1 : 0.4, pointerEvents: controlDns ? 'auto' : 'none' }}
            >
              <Segmented<DnsMode>
                value={enhancedMode}
                options={[
                  { value: 'fake-ip', label: 'Fake-IP' },
                  { value: 'redir-host', label: 'Redir-Host' }
                ]}
                onChange={(v) => void patchDns({ 'enhanced-mode': v })}
              />
            </span>
          }
        />
        <Cell
          title={label('使用 hosts')}
          right={
            <Switch
              on={useHosts}
              onToggle={() => void patchDns({ 'use-hosts': !useHosts })}
              disabled={!controlDns}
            />
          }
        />
        <Cell
          title={label('使用系统 hosts')}
          right={
            <Switch
              on={useSystemHosts}
              onToggle={() => void patchDns({ 'use-system-hosts': !useSystemHosts })}
              disabled={!controlDns}
            />
          }
        />
      </Group>

      <Group title="服务器">
        <Cell title="nameserver" value={nameserverText} />
        <Cell title="default-nameserver" value={defaultNameserverText} />
        <Cell title="fallback" value={fallbackText} />
      </Group>

      <div className="card">
        <Cell
          title="编辑全部 DNS 设置"
          value="窗口"
          onClick={() => void navigateMainWindow('/dns')}
        />
      </div>
    </SubPage>
  )
}

export default DnsPage
