/**
 * 外部资源子页面：GEO 数据、代理集合、规则集合。
 *
 * 对照旧主窗口 pages/resources.tsx + components/resources/{geo-data,proxy-provider,rule-provider,viewer}.tsx：
 * - GEO 数据：四个数据文件地址可编辑、数据模式（db/dat）、自动更新开关与间隔（小时）、立即更新 mihomoUpgradeGeo。
 * - 代理集合：名称、节点数、更新时间、单个/全部更新 mihomoUpdateProxyProviders。
 * - 规则集合：名称、规则数、更新时间、搜索、单个/全部更新 mihomoUpdateRuleProviders。
 * - 查看内容：在编辑器窗口里只读打开（mrs 转文本、内联集合取 payload，见 editor/io.ts）。
 */
import React, { useCallback, useMemo, useState } from 'react'
import {
  mihomoProxyProviders,
  mihomoRuleProviders,
  mihomoUpdateProxyProviders,
  mihomoUpdateRuleProviders,
  mihomoUpgradeGeo,
  openEditor,
  patchControledMihomoConfig as patchControledMihomoConfigIpc
} from '@renderer/utils/ipc'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'
import useSWR from 'swr'
import { SubPage } from '../nav'
import { Cell, Group, NumberField, SearchBox, Segmented, Switch, TextField } from '../components/ui'
import { usePopoverToast } from '../components/toast'
import { includesIgnoreCase, sortProxyProviders, sortRuleProviders } from '../logic/providers'
import './resources.css'

// GeoData 数据地址与更新间隔的默认值（与旧 geo-data.tsx 保持一致）
const DEFAULT_GEOX_URL = {
  geoip: 'https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip-lite.dat',
  geosite: 'https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geosite.dat',
  mmdb: 'https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/geoip.metadb',
  asn: 'https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/GeoLite2-ASN.mmdb'
}

function relativeTime(value: string | undefined): string {
  if (!value) return '-'
  const time = new Date(value).getTime()
  if (Number.isNaN(time)) return '-'
  const diff = Math.max(0, Math.floor((Date.now() - time) / 1000))
  if (diff < 60) return '刚刚'
  if (diff < 3600) return `${Math.floor(diff / 60)} 分钟前`
  if (diff < 86400) return `${Math.floor(diff / 3600)} 小时前`
  return `${Math.floor(diff / 86400)} 天前`
}

const ResourcesPage: React.FC = () => {
  const { controledMihomoConfig, mutateControledMihomoConfig } = useControledMihomoConfig()
  const showToast = usePopoverToast()

  const geoxUrl = controledMihomoConfig?.['geox-url'] ?? DEFAULT_GEOX_URL
  const geoMode: 'db' | 'dat' = controledMihomoConfig?.['geodata-mode'] ? 'dat' : 'db'
  const geoAutoUpdate = controledMihomoConfig?.['geo-auto-update'] ?? false
  const geoUpdateInterval = controledMihomoConfig?.['geo-update-interval'] ?? 24

  const [updatingGeo, setUpdatingGeo] = useState(false)
  const [updatingProxy, setUpdatingProxy] = useState<Record<string, boolean>>({})
  const [updatingRule, setUpdatingRule] = useState<Record<string, boolean>>({})
  const [ruleFilter, setRuleFilter] = useState('')

  const { data: proxyData, mutate: mutateProxy } = useSWR(
    'mihomoProxyProviders',
    mihomoProxyProviders
  )
  const { data: ruleData, mutate: mutateRule } = useSWR('mihomoRuleProviders', mihomoRuleProviders)

  const proxyProviders = useMemo(() => {
    if (!proxyData?.providers) return []
    return sortProxyProviders(
      Object.values(proxyData.providers).filter((provider) => provider.vehicleType !== 'Compatible')
    )
  }, [proxyData])

  const allRuleProviders = useMemo(() => {
    if (!ruleData?.providers) return []
    return sortRuleProviders(Object.values(ruleData.providers))
  }, [ruleData])

  const ruleProviders = useMemo(
    () => allRuleProviders.filter((p) => !ruleFilter || includesIgnoreCase(p.name, ruleFilter)),
    [allRuleProviders, ruleFilter]
  )

  // GEO 配置写入：与旧 geo-data.tsx 一致，直接 patchControledMihomoConfig，不重启内核
  const patchGeoConfig = useCallback(
    async (patch: Partial<IMihomoConfig>): Promise<void> => {
      try {
        await patchControledMihomoConfigIpc(patch)
      } catch (e) {
        showToast('保存失败：' + String(e))
      } finally {
        mutateControledMihomoConfig()
      }
    },
    [mutateControledMihomoConfig, showToast]
  )

  const patchGeoUrl = useCallback(
    (key: keyof typeof DEFAULT_GEOX_URL, value: string) => {
      void patchGeoConfig({ 'geox-url': { ...geoxUrl, [key]: value } })
    },
    [geoxUrl, patchGeoConfig]
  )

  const upgradeGeo = useCallback(async () => {
    setUpdatingGeo(true)
    try {
      await mihomoUpgradeGeo()
      showToast('GEO 数据更新完成')
    } catch (e) {
      showToast('更新失败：' + String(e))
    } finally {
      setUpdatingGeo(false)
    }
  }, [showToast])

  const updateProxyProvider = useCallback(
    async (name: string): Promise<void> => {
      setUpdatingProxy((prev) => ({ ...prev, [name]: true }))
      try {
        await mihomoUpdateProxyProviders(name)
        await mutateProxy()
        showToast('代理集合已更新')
      } catch (e) {
        showToast('更新失败：' + String(e))
      } finally {
        setUpdatingProxy((prev) => {
          const next = { ...prev }
          delete next[name]
          return next
        })
      }
    },
    [mutateProxy, showToast]
  )

  const updateAllProxyProviders = useCallback(async () => {
    for (const provider of proxyProviders) {
      await updateProxyProvider(provider.name)
    }
  }, [proxyProviders, updateProxyProvider])

  const updateRuleProvider = useCallback(
    async (name: string): Promise<void> => {
      setUpdatingRule((prev) => ({ ...prev, [name]: true }))
      try {
        await mihomoUpdateRuleProviders(name)
        await mutateRule()
        showToast('规则集合已更新')
      } catch (e) {
        showToast('更新失败：' + String(e))
      } finally {
        setUpdatingRule((prev) => {
          const next = { ...prev }
          delete next[name]
          return next
        })
      }
    },
    [mutateRule, showToast]
  )

  const updateAllRuleProviders = useCallback(async () => {
    for (const provider of ruleProviders) {
      await updateRuleProvider(provider.name)
    }
  }, [ruleProviders, updateRuleProvider])

  // 查看集合内容：在编辑器窗口里只读打开（参数与旧版 Viewer 一致）
  const openViewer = useCallback(
    (
      providerType: 'proxy-providers' | 'rule-providers',
      name: string,
      vehicle: string,
      format = '',
      behavior = ''
    ): void => {
      const params = new URLSearchParams({ path: name, vehicle, providerType, format, behavior })
      void openEditor('provider', name, name, params.toString())
    },
    []
  )

  return (
    <SubPage
      title="外部资源"
      action={
        proxyProviders.length > 0 ? (
          <button onClick={() => void updateAllProxyProviders()}>更新全部代理</button>
        ) : undefined
      }
    >
      <Group title="GEO 数据">
        <TextField
          label="GeoIP"
          value={geoxUrl.geoip ?? ''}
          onCommit={(v) => patchGeoUrl('geoip', v)}
        />
        <TextField
          label="GeoSite"
          value={geoxUrl.geosite ?? ''}
          onCommit={(v) => patchGeoUrl('geosite', v)}
        />
        <TextField
          label="MMDB"
          value={geoxUrl.mmdb ?? ''}
          onCommit={(v) => patchGeoUrl('mmdb', v)}
        />
        <TextField label="ASN" value={geoxUrl.asn ?? ''} onCommit={(v) => patchGeoUrl('asn', v)} />
        <Cell
          title="数据模式"
          right={
            <Segmented<'db' | 'dat'>
              value={geoMode}
              options={[
                { value: 'db', label: 'db' },
                { value: 'dat', label: 'dat' }
              ]}
              onChange={(v) => void patchGeoConfig({ 'geodata-mode': v === 'dat' })}
            />
          }
        />
        <Cell
          title="自动更新"
          right={
            <Switch
              on={geoAutoUpdate}
              onToggle={() => void patchGeoConfig({ 'geo-auto-update': !geoAutoUpdate })}
            />
          }
        />
        {geoAutoUpdate && (
          <NumberField
            label="更新间隔（小时）"
            value={geoUpdateInterval}
            min={1}
            onCommit={(v) => void patchGeoConfig({ 'geo-update-interval': v })}
          />
        )}
        <Cell title="立即更新" value={updatingGeo ? '更新中' : '更新'} onClick={upgradeGeo} />
      </Group>

      {proxyProviders.length > 0 && (
        <Group title="代理集合" footer="点击集合名称查看内容。">
          {proxyProviders.map((provider) => (
            <div className="provider-item" key={provider.name}>
              <Cell
                title={provider.name}
                sub={`${provider.proxies?.length ?? 0} 个节点 · ${relativeTime(provider.updatedAt)}`}
                onClick={() => openViewer('proxy-providers', provider.name, provider.vehicleType)}
              />
              <button className="link-btn" onClick={() => void updateProxyProvider(provider.name)}>
                {updatingProxy[provider.name] ? '更新中' : '更新'}
              </button>
            </div>
          ))}
        </Group>
      )}

      {allRuleProviders.length > 0 && (
        <Group title="规则集合">
          <SearchBox value={ruleFilter} onChange={setRuleFilter} placeholder="搜索规则集合" />
          {ruleProviders.length === 0 ? (
            <div className="empty">没有匹配的集合</div>
          ) : (
            ruleProviders.map((provider) => (
              <div className="provider-item" key={provider.name}>
                <Cell
                  title={provider.name}
                  sub={`${provider.ruleCount} 条规则 · ${relativeTime(provider.updatedAt)}`}
                  onClick={() =>
                    openViewer(
                      'rule-providers',
                      provider.name,
                      provider.vehicleType,
                      provider.format ?? '',
                      provider.behavior ?? ''
                    )
                  }
                />
                <button className="link-btn" onClick={() => void updateRuleProvider(provider.name)}>
                  {updatingRule[provider.name] ? '更新中' : '更新'}
                </button>
              </div>
            ))
          )}
          {ruleProviders.length > 0 && (
            <button className="note-btn" onClick={() => void updateAllRuleProviders()}>
              更新全部规则集合
            </button>
          )}
        </Group>
      )}
    </SubPage>
  )
}

export default ResourcesPage
