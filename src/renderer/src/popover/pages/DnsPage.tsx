import React, { useCallback, useEffect, useState } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'
import {
  mihomoHotReloadConfig,
  patchAppConfig as patchAppConfigIpc,
  patchControledMihomoConfig as patchControledMihomoConfigIpc
} from '@renderer/utils/ipc'
import { usePopoverToast } from '../components/toast'
import { Cell, Group, ListField, Segmented, Switch, TextField } from '../components/ui'
import { SubPage } from '../nav'
import {
  DEFAULT_CONTROL_DNS,
  DEFAULT_MIHOMO_DNS_CONFIG,
  DEFAULT_USE_NAMESERVER_POLICY
} from '../../../../shared/appConfig'
import {
  entriesFromMap,
  hostsFromEntries,
  nameserverPolicyFromEntries,
  updateKeyValueEntry,
  type KeyValueEntry,
  type KeyValueKind
} from '../logic/dns'

const ENHANCED_MODE_OPTIONS: { value: DnsMode; label: string }[] = [
  { value: 'fake-ip', label: 'Fake-IP' },
  { value: 'redir-host', label: 'Redir-Host' },
  { value: 'normal', label: 'Normal' }
]

const FILTER_MODE_OPTIONS: { value: FilterMode; label: string }[] = [
  { value: 'blacklist', label: '黑名单' },
  { value: 'whitelist', label: '白名单' },
  { value: 'rule', label: '规则' }
]

interface DnsDraft {
  enable: boolean
  ipv6: boolean
  enhancedMode: DnsMode
  fakeIPRange: string
  fakeIPFilterMode: FilterMode
  fakeIPFilter: string[]
  useHosts: boolean
  useSystemHosts: boolean
  respectRules: boolean
  defaultNameserver: string[]
  nameserver: string[]
  proxyServerNameserver: string[]
  directNameserver: string[]
  fallback: string[]
  fallbackGeoip: boolean
  fallbackGeoipCode: string
  fallbackIpcidr: string[]
  fallbackDomain: string[]
  useNameserverPolicy: boolean
  nameserverPolicy: KeyValueEntry[]
  hosts: KeyValueEntry[]
}

function stringArray(value: boolean | string | string[] | undefined, fallback: string[]): string[] {
  return Array.isArray(value) ? value.map((item) => String(item)) : fallback
}

function stringValue(value: boolean | string | string[] | undefined, fallback: string): string {
  return typeof value === 'string' ? value : fallback
}

/** 把 appConfig + mihomo 配置转成编辑草稿，默认值逐项照旧 dns.tsx。 */
function makeDraft(
  appConfig: IAppConfig | undefined,
  controled: Partial<IMihomoConfig> | undefined
): DnsDraft {
  const dns = controled?.dns
  const dftFallback = DEFAULT_MIHOMO_DNS_CONFIG['fallback-filter'] ?? {}
  const fallbackFilter = dns?.['fallback-filter'] ?? {}
  return {
    enable: dns?.enable ?? DEFAULT_MIHOMO_DNS_CONFIG.enable ?? true,
    ipv6: dns?.ipv6 ?? DEFAULT_MIHOMO_DNS_CONFIG.ipv6 ?? false,
    enhancedMode: dns?.['enhanced-mode'] ?? DEFAULT_MIHOMO_DNS_CONFIG['enhanced-mode'] ?? 'fake-ip',
    fakeIPRange:
      dns?.['fake-ip-range'] ?? DEFAULT_MIHOMO_DNS_CONFIG['fake-ip-range'] ?? '198.18.0.1/16',
    fakeIPFilterMode: dns?.['fake-ip-filter-mode'] ?? 'blacklist',
    fakeIPFilter: dns?.['fake-ip-filter'] ?? DEFAULT_MIHOMO_DNS_CONFIG['fake-ip-filter'] ?? [],
    useHosts: dns?.['use-hosts'] ?? DEFAULT_MIHOMO_DNS_CONFIG['use-hosts'] ?? false,
    useSystemHosts:
      dns?.['use-system-hosts'] ?? DEFAULT_MIHOMO_DNS_CONFIG['use-system-hosts'] ?? false,
    respectRules: dns?.['respect-rules'] ?? DEFAULT_MIHOMO_DNS_CONFIG['respect-rules'] ?? false,
    defaultNameserver:
      dns?.['default-nameserver'] ?? DEFAULT_MIHOMO_DNS_CONFIG['default-nameserver'] ?? [],
    nameserver: dns?.nameserver ?? DEFAULT_MIHOMO_DNS_CONFIG.nameserver ?? [],
    proxyServerNameserver:
      dns?.['proxy-server-nameserver'] ??
      DEFAULT_MIHOMO_DNS_CONFIG['proxy-server-nameserver'] ??
      [],
    directNameserver:
      dns?.['direct-nameserver'] ?? DEFAULT_MIHOMO_DNS_CONFIG['direct-nameserver'] ?? [],
    fallback: dns?.fallback ?? DEFAULT_MIHOMO_DNS_CONFIG.fallback ?? [],
    fallbackGeoip: Boolean(fallbackFilter.geoip ?? dftFallback.geoip ?? true),
    fallbackGeoipCode: stringValue(
      fallbackFilter['geoip-code'],
      stringValue(dftFallback['geoip-code'], 'CN')
    ),
    fallbackIpcidr: stringArray(fallbackFilter.ipcidr, stringArray(dftFallback.ipcidr, [])),
    fallbackDomain: stringArray(fallbackFilter.domain, stringArray(dftFallback.domain, [])),
    useNameserverPolicy: appConfig?.useNameserverPolicy ?? DEFAULT_USE_NAMESERVER_POLICY,
    nameserverPolicy: entriesFromMap(appConfig?.nameserverPolicy),
    hosts: entriesFromMap(controled?.hosts)
  }
}

/** nameserver-policy / hosts 的键值编辑：每行「域名 = 服务器列表」，值用逗号分隔多服务器。 */
const KeyValueEditor: React.FC<{
  entries: KeyValueEntry[]
  kind: KeyValueKind
  domainPlaceholder: string
  valuePlaceholder: string
  onChange: (entries: KeyValueEntry[]) => void
}> = ({ entries, kind, domainPlaceholder, valuePlaceholder, onChange }) => {
  const rows: KeyValueEntry[] = [...entries, { domain: '', value: '' }]
  return (
    <>
      {rows.map((entry, index) => {
        const isNew = index >= entries.length
        const valueText = Array.isArray(entry.value) ? entry.value.join(',') : entry.value
        return (
          <div className="field" key={index}>
            <input
              className="txt"
              placeholder={domainPlaceholder}
              value={entry.domain}
              spellCheck={false}
              onChange={(e) =>
                onChange(updateKeyValueEntry(entries, kind, index, e.target.value, valueText))
              }
            />
            <span style={{ color: 'var(--text3)', fontSize: 12 }}>=</span>
            <input
              className="txt"
              placeholder={valuePlaceholder}
              value={valueText}
              spellCheck={false}
              onChange={(e) =>
                onChange(updateKeyValueEntry(entries, kind, index, entry.domain, e.target.value))
              }
            />
            {!isNew ? (
              <button
                className="mini-icon danger"
                aria-label="删除"
                onClick={() => onChange(updateKeyValueEntry(entries, kind, index, '', ''))}
              >
                ×
              </button>
            ) : null}
          </div>
        )
      })}
    </>
  )
}

const DnsPage: React.FC = () => {
  const { appConfig, mutateAppConfig } = useAppConfig()
  const { controledMihomoConfig, mutateControledMihomoConfig } = useControledMihomoConfig()
  const toast = usePopoverToast()

  const controlDns = appConfig?.controlDns ?? DEFAULT_CONTROL_DNS

  const [draft, setDraft] = useState<DnsDraft>(() => makeDraft(appConfig, controledMihomoConfig))
  // 用户改过草稿后，不再用磁盘配置覆盖；保存成功后重置
  const [dirty, setDirty] = useState(false)

  useEffect(() => {
    if (dirty) return
    setDraft(makeDraft(appConfig, controledMihomoConfig))
  }, [appConfig, controledMihomoConfig, dirty])

  const patchDraft = useCallback((patch: Partial<DnsDraft>): void => {
    setDirty(true)
    setDraft((prev) => ({ ...prev, ...patch }))
  }, [])

  const patchPolicyEntries = useCallback((nameserverPolicy: KeyValueEntry[]): void => {
    setDirty(true)
    setDraft((prev) => ({ ...prev, nameserverPolicy }))
  }, [])

  const patchHostsEntries = useCallback((hosts: KeyValueEntry[]): void => {
    setDirty(true)
    setDraft((prev) => ({ ...prev, hosts }))
  }, [])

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

  // 保存：与旧 dns.tsx onSave 一致，nameserverPolicy 同时写 appConfig 与内核配置；
  // 接管 DNS 时才热更新，未接管时仅落盘（下次接管 / 重启生效）。
  const save = useCallback(async () => {
    const nameserverPolicy = draft.useNameserverPolicy
      ? nameserverPolicyFromEntries(draft.nameserverPolicy)
      : {}

    const fallbackFilterPatch: NonNullable<IMihomoDNSConfig['fallback-filter']> = {
      ...(draft.fallbackGeoip ? { geoip: true } : {}),
      'geoip-code': draft.fallbackGeoipCode,
      ipcidr: draft.fallbackIpcidr,
      domain: draft.fallbackDomain
    }

    const dnsPatch: IMihomoDNSConfig = {
      enable: draft.enable,
      ipv6: draft.ipv6,
      'fake-ip-range': draft.fakeIPRange,
      'fake-ip-filter': draft.fakeIPFilter,
      'fake-ip-filter-mode': draft.fakeIPFilterMode,
      'enhanced-mode': draft.enhancedMode,
      'use-hosts': draft.useHosts,
      'use-system-hosts': draft.useSystemHosts,
      'respect-rules': draft.respectRules,
      'default-nameserver': draft.defaultNameserver,
      nameserver: draft.nameserver,
      'proxy-server-nameserver': draft.proxyServerNameserver,
      'direct-nameserver': draft.directNameserver,
      fallback: draft.fallback,
      'fallback-filter': fallbackFilterPatch
    }
    if (draft.useNameserverPolicy) {
      dnsPatch['nameserver-policy'] = nameserverPolicy
    }

    const controledPatch: Partial<IMihomoConfig> = { dns: dnsPatch }
    if (draft.useHosts) {
      controledPatch.hosts = hostsFromEntries(draft.hosts)
    }

    try {
      // nameserverPolicy 在 Rust 侧是整体替换，这里始终传完整对象（关闭时传 {}）
      await patchAppConfigIpc({
        nameserverPolicy,
        useNameserverPolicy: draft.useNameserverPolicy
      })
      await patchControledMihomoConfigIpc(controledPatch)
      if (controlDns) {
        await mihomoHotReloadConfig()
      }
      setDirty(false)
      toast('已保存')
    } catch (e) {
      toast('保存失败：' + String(e))
    } finally {
      mutateAppConfig()
      mutateControledMihomoConfig()
    }
  }, [controlDns, draft, mutateAppConfig, mutateControledMihomoConfig, toast])

  return (
    <SubPage
      title="DNS"
      action={
        dirty ? (
          <button className="mini-btn primary" onClick={() => void save()}>
            保存
          </button>
        ) : undefined
      }
    >
      <Group title="接管">
        <Cell title="接管 DNS" right={<Switch on={controlDns} onToggle={toggleControlDns} />} />
      </Group>

      <Group
        title="基础"
        footer={!controlDns ? '未接管 DNS 时仅保存，下次接管或重启内核后生效。' : undefined}
      >
        <Cell
          title="启用 DNS"
          right={
            <Switch on={draft.enable} onToggle={() => patchDraft({ enable: !draft.enable })} />
          }
        />
        <Cell
          title="IPv6"
          right={<Switch on={draft.ipv6} onToggle={() => patchDraft({ ipv6: !draft.ipv6 })} />}
        />
        <Cell
          title="增强模式"
          right={
            <Segmented<DnsMode>
              value={draft.enhancedMode}
              options={ENHANCED_MODE_OPTIONS}
              onChange={(enhancedMode) => patchDraft({ enhancedMode })}
            />
          }
        />
        <Cell
          title="使用 hosts"
          right={
            <Switch
              on={draft.useHosts}
              onToggle={() => patchDraft({ useHosts: !draft.useHosts })}
            />
          }
        />
        <Cell
          title="使用系统 hosts"
          right={
            <Switch
              on={draft.useSystemHosts}
              onToggle={() => patchDraft({ useSystemHosts: !draft.useSystemHosts })}
            />
          }
        />
        <Cell
          title="遵循规则"
          right={
            <Switch
              on={draft.respectRules}
              onToggle={() => patchDraft({ respectRules: !draft.respectRules })}
            />
          }
        />
      </Group>

      {draft.enhancedMode === 'fake-ip' ? (
        <Group title="Fake-IP">
          <TextField
            label="Fake-IP 范围"
            value={draft.fakeIPRange}
            placeholder="198.18.0.1/16"
            onCommit={(fakeIPRange) => patchDraft({ fakeIPRange })}
          />
          <Cell
            title="过滤模式"
            right={
              <Segmented<FilterMode>
                value={draft.fakeIPFilterMode}
                options={FILTER_MODE_OPTIONS}
                onChange={(fakeIPFilterMode) => patchDraft({ fakeIPFilterMode })}
              />
            }
          />
          <ListField
            value={draft.fakeIPFilter}
            placeholder="每行一个，如：+.lan"
            onCommit={(fakeIPFilter) => patchDraft({ fakeIPFilter })}
          />
        </Group>
      ) : null}

      <Group title="服务器">
        <ListField
          value={draft.defaultNameserver}
          placeholder="每行一个，如：tls://223.5.5.5"
          onCommit={(defaultNameserver) => patchDraft({ defaultNameserver })}
        />
        <ListField
          value={draft.proxyServerNameserver}
          placeholder="每行一个，如：https://doh.pub/dns-query"
          onCommit={(proxyServerNameserver) => patchDraft({ proxyServerNameserver })}
        />
        <ListField
          value={draft.nameserver}
          placeholder="每行一个，如：https://doh.pub/dns-query"
          onCommit={(nameserver) => patchDraft({ nameserver })}
        />
        <ListField
          value={draft.directNameserver}
          placeholder="每行一个"
          onCommit={(directNameserver) => patchDraft({ directNameserver })}
        />
        <ListField
          value={draft.fallback}
          placeholder="每行一个"
          onCommit={(fallback) => patchDraft({ fallback })}
        />
      </Group>

      <Group title="覆盖 DNS 策略">
        <Cell
          title="启用"
          right={
            <Switch
              on={draft.useNameserverPolicy}
              onToggle={() => patchDraft({ useNameserverPolicy: !draft.useNameserverPolicy })}
            />
          }
        />
        {draft.useNameserverPolicy ? (
          <KeyValueEditor
            entries={draft.nameserverPolicy}
            kind="nameserver-policy"
            domainPlaceholder="域名，如：+.google.com"
            valuePlaceholder="服务器，多个用逗号分隔"
            onChange={patchPolicyEntries}
          />
        ) : null}
      </Group>

      <Group title="自定义 hosts">
        <Cell
          title="启用"
          right={
            <Switch
              on={draft.useHosts}
              onToggle={() => patchDraft({ useHosts: !draft.useHosts })}
            />
          }
        />
        {draft.useHosts ? (
          <KeyValueEditor
            entries={draft.hosts}
            kind="hosts"
            domainPlaceholder="域名，如：example.com"
            valuePlaceholder="IP，多个用逗号分隔"
            onChange={patchHostsEntries}
          />
        ) : null}
      </Group>

      <Group title="备用 DNS 过滤">
        <Cell
          title="GeoIP"
          right={
            <Switch
              on={draft.fallbackGeoip}
              onToggle={() => patchDraft({ fallbackGeoip: !draft.fallbackGeoip })}
            />
          }
        />
        <TextField
          label="GeoIP 代码"
          value={draft.fallbackGeoipCode}
          placeholder="CN"
          onCommit={(fallbackGeoipCode) => patchDraft({ fallbackGeoipCode })}
        />
        <ListField
          value={draft.fallbackIpcidr}
          placeholder="每行一个，如：240.0.0.0/4"
          onCommit={(fallbackIpcidr) => patchDraft({ fallbackIpcidr })}
        />
        <ListField
          value={draft.fallbackDomain}
          placeholder="每行一个，如：+.google.com"
          onCommit={(fallbackDomain) => patchDraft({ fallbackDomain })}
        />
      </Group>
    </SubPage>
  )
}

export default DnsPage
