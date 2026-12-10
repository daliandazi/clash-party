import React, { useCallback, useEffect, useState } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'
import {
  checkMihomoCorePermissions,
  manualGrantCorePermition,
  mihomoHotReloadConfig,
  patchAppConfig as patchAppConfigIpc,
  patchControledMihomoConfig as patchControledMihomoConfigIpc,
  restartCore
} from '@renderer/utils/ipc'
import { platform } from '@renderer/utils/init'
import { ipCIDRValidator } from '@renderer/utils/validate'
import { usePopoverToast } from '../components/toast'
import { Cell, Group, ListField, NumberField, Segmented, Switch, TextField } from '../components/ui'
import { SubPage } from '../nav'
import { DEFAULT_MIHOMO_TUN_CONFIG, getDefaultMihomoTunDevice } from '../../../../shared/appConfig'

const STACK_OPTIONS: { value: TunStack; label: string }[] = [
  { value: 'gvisor', label: 'gVisor' },
  { value: 'system', label: 'System' },
  { value: 'mixed', label: 'Mixed' }
]

interface TunDraft {
  device: string
  stack: TunStack
  autoRoute: boolean
  autoRedirect: boolean
  autoDetectInterface: boolean
  strictRoute: boolean
  dnsHijack: string[]
  routeExcludeAddress: string[]
  mtu: number
}

const TunPage: React.FC = () => {
  const { appConfig, mutateAppConfig } = useAppConfig()
  const { controledMihomoConfig, mutateControledMihomoConfig } = useControledMihomoConfig()
  const showToast = usePopoverToast()

  const { autoSetDNS = true } = appConfig || {}
  const tun = controledMihomoConfig?.tun

  const [draft, setDraft] = useState<TunDraft>(() => {
    const device = tun?.device ?? getDefaultMihomoTunDevice(platform)
    const mtu = tun?.mtu ?? DEFAULT_MIHOMO_TUN_CONFIG.mtu
    return {
      device,
      stack: tun?.stack ?? DEFAULT_MIHOMO_TUN_CONFIG.stack,
      autoRoute: tun?.['auto-route'] ?? DEFAULT_MIHOMO_TUN_CONFIG['auto-route'],
      autoRedirect: tun?.['auto-redirect'] ?? DEFAULT_MIHOMO_TUN_CONFIG['auto-redirect'],
      autoDetectInterface:
        tun?.['auto-detect-interface'] ?? DEFAULT_MIHOMO_TUN_CONFIG['auto-detect-interface'],
      strictRoute: tun?.['strict-route'] ?? false,
      dnsHijack: tun?.['dns-hijack'] ?? DEFAULT_MIHOMO_TUN_CONFIG['dns-hijack'],
      routeExcludeAddress:
        tun?.['route-exclude-address'] ?? DEFAULT_MIHOMO_TUN_CONFIG['route-exclude-address'],
      mtu: Math.min(Math.max(mtu, 1), 65535)
    }
  })
  const [dirty, setDirty] = useState(false)

  useEffect(() => {
    if (dirty) return
    const nextTun = controledMihomoConfig?.tun
    const mtu = nextTun?.mtu ?? DEFAULT_MIHOMO_TUN_CONFIG.mtu
    setDraft({
      device: nextTun?.device ?? getDefaultMihomoTunDevice(platform),
      stack: nextTun?.stack ?? DEFAULT_MIHOMO_TUN_CONFIG.stack,
      autoRoute: nextTun?.['auto-route'] ?? DEFAULT_MIHOMO_TUN_CONFIG['auto-route'],
      autoRedirect: nextTun?.['auto-redirect'] ?? DEFAULT_MIHOMO_TUN_CONFIG['auto-redirect'],
      autoDetectInterface:
        nextTun?.['auto-detect-interface'] ?? DEFAULT_MIHOMO_TUN_CONFIG['auto-detect-interface'],
      strictRoute: nextTun?.['strict-route'] ?? false,
      dnsHijack: nextTun?.['dns-hijack'] ?? DEFAULT_MIHOMO_TUN_CONFIG['dns-hijack'],
      routeExcludeAddress:
        nextTun?.['route-exclude-address'] ?? DEFAULT_MIHOMO_TUN_CONFIG['route-exclude-address'],
      mtu: Math.min(Math.max(mtu, 1), 65535)
    })
  }, [controledMihomoConfig?.tun, dirty])

  const patchDraft = useCallback((patch: Partial<TunDraft>): void => {
    setDirty(true)
    setDraft((prev) => ({ ...prev, ...patch }))
  }, [])

  const normalizedRouteExcludeAddress = draft.routeExcludeAddress
    .map((address) => address.trim())
    .filter(Boolean)
  const hasInvalidExcludeAddress = normalizedRouteExcludeAddress.some(
    (address) => !ipCIDRValidator(address)
  )

  // 保存 TUN 配置：与旧 tun.tsx onSave 一致，写入后热重载内核
  const save = useCallback(async () => {
    const tunPatch: Partial<IMihomoTunConfig> = {
      device: draft.device,
      stack: draft.stack,
      'auto-route': draft.autoRoute,
      'auto-redirect': draft.autoRedirect,
      'auto-detect-interface': draft.autoDetectInterface,
      'strict-route': draft.strictRoute,
      'dns-hijack': draft.dnsHijack,
      mtu: draft.mtu
    }
    if (hasInvalidExcludeAddress) {
      // 存在非法条目时不覆盖已保存的排除地址，其它设置照常保存
      delete tunPatch['route-exclude-address']
    } else {
      tunPatch['route-exclude-address'] = normalizedRouteExcludeAddress
    }
    try {
      await patchControledMihomoConfigIpc({ tun: tunPatch })
      await mihomoHotReloadConfig()
      setDirty(false)
      showToast('已保存')
    } catch (e) {
      showToast('保存失败：' + String(e))
    } finally {
      mutateControledMihomoConfig()
    }
  }, [
    draft,
    hasInvalidExcludeAddress,
    mutateControledMihomoConfig,
    normalizedRouteExcludeAddress,
    showToast
  ])

  // 手动授权内核：macOS / Linux 授权成功后重启内核（旧页面 grantTunPermissions 流程）
  const grantPermission = useCallback(async () => {
    try {
      await manualGrantCorePermition()
      showToast('内核授权成功')
      await restartCore()
    } catch (e) {
      showToast('内核授权失败：' + String(e))
    }
  }, [showToast])

  // 检查当前内核是否已具备 TUN 权限（旧页面手动授权项旁边的状态）
  const [authorized, setAuthorized] = useState(false)
  useEffect(() => {
    let cancelled = false
    checkMihomoCorePermissions()
      .then((ok) => {
        if (!cancelled) setAuthorized(ok)
      })
      .catch(() => {})
    return () => {
      cancelled = true
    }
  }, [])

  const changeAutoSetDNS = useCallback(async () => {
    try {
      await patchAppConfigIpc({ autoSetDNS: !autoSetDNS })
    } catch (e) {
      showToast('设置失败：' + String(e))
    } finally {
      mutateAppConfig()
    }
  }, [autoSetDNS, mutateAppConfig, showToast])

  return (
    <SubPage
      title="虚拟网卡"
      action={
        dirty ? (
          <button className="mini-btn primary" onClick={() => void save()}>
            保存
          </button>
        ) : undefined
      }
    >
      {platform !== 'win32' ? (
        <Group title="内核授权">
          <Cell
            title="手动授权内核"
            value={authorized ? '已授权' : '未授权'}
            onClick={grantPermission}
          />
        </Group>
      ) : null}

      {platform === 'darwin' ? (
        <Group title="DNS">
          <Cell
            title="自动设置 DNS"
            right={<Switch on={autoSetDNS} onToggle={() => void changeAutoSetDNS()} />}
          />
        </Group>
      ) : null}

      <Group title="基础">
        <Cell
          title="协议栈"
          right={
            <Segmented<TunStack>
              value={draft.stack}
              options={STACK_OPTIONS}
              onChange={(stack) => patchDraft({ stack })}
            />
          }
        />
        <TextField
          label="网卡名称"
          value={draft.device}
          placeholder={getDefaultMihomoTunDevice(platform)}
          onCommit={(device) => patchDraft({ device })}
        />
        <NumberField
          label="MTU"
          value={draft.mtu}
          min={1}
          max={65535}
          onCommit={(mtu) => patchDraft({ mtu })}
        />
      </Group>

      <Group title="路由">
        <Cell
          title="自动设置全局路由"
          right={
            <Switch
              on={draft.autoRoute}
              onToggle={() => patchDraft({ autoRoute: !draft.autoRoute })}
            />
          }
        />
        <Cell
          title="自动选择流量出口接口"
          right={
            <Switch
              on={draft.autoDetectInterface}
              onToggle={() => patchDraft({ autoDetectInterface: !draft.autoDetectInterface })}
            />
          }
        />
        <Cell
          title="严格路由"
          right={
            <Switch
              on={draft.strictRoute}
              onToggle={() => patchDraft({ strictRoute: !draft.strictRoute })}
            />
          }
        />
        {platform === 'linux' ? (
          <Cell
            title="自动设置 TCP 重定向"
            right={
              <Switch
                on={draft.autoRedirect}
                onToggle={() => patchDraft({ autoRedirect: !draft.autoRedirect })}
              />
            }
          />
        ) : null}
      </Group>

      <Group
        title="排除地址"
        footer={
          hasInvalidExcludeAddress
            ? '含有无效网段时该排除列表不会被保存，请先修正或删除。'
            : 'Tailscale 的网段（100.64.0.0/10、fd7a:115c:a1e0::/48）已自动排除，不用再填。'
        }
      >
        <ListField
          value={draft.routeExcludeAddress}
          placeholder="每行一个，如：172.20.0.0/16"
          onCommit={(routeExcludeAddress) => patchDraft({ routeExcludeAddress })}
        />
      </Group>

      <Group title="DNS 劫持">
        <ListField
          value={draft.dnsHijack}
          placeholder="每行一个，如：any:53"
          onCommit={(dnsHijack) => patchDraft({ dnsHijack })}
        />
      </Group>
    </SubPage>
  )
}

export default TunPage
