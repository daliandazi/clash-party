import React, { useCallback, useEffect, useState } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import {
  openEditor,
  patchAppConfig as patchAppConfigIpc,
  triggerSysProxy
} from '@renderer/utils/ipc'
import { platform } from '@renderer/utils/init'
import { sysProxyBypassValidator } from '@renderer/utils/validate'
import { usePopoverToast } from '../components/toast'
import { Cell, Group, ListField, Segmented, TextField } from '../components/ui'
import { SubPage } from '../nav'

// 旧页面默认 PAC 脚本，保持占位符 %mixed-port% 不变
const DEFAULT_PAC_SCRIPT = `
function FindProxyForURL(url, host) {
  return "PROXY 127.0.0.1:%mixed-port%; SOCKS5 127.0.0.1:%mixed-port%; DIRECT;";
}
`

/** 与旧 sysproxy.tsx 一致的默认绕过列表。 */
function defaultBypass(targetPlatform: NodeJS.Platform | string): string[] {
  if (targetPlatform === 'linux') {
    return ['localhost', '127.0.0.1', '192.168.0.0/16', '10.0.0.0/8', '172.16.0.0/12', '::1']
  }
  if (targetPlatform === 'darwin') {
    return [
      '127.0.0.1',
      '192.168.0.0/16',
      '10.0.0.0/8',
      '172.16.0.0/12',
      'localhost',
      '*.local',
      '*.crashlytics.com',
      '<local>'
    ]
  }
  return [
    'localhost',
    '127.*',
    '192.168.*',
    '10.*',
    '172.16.*',
    '172.17.*',
    '172.18.*',
    '172.19.*',
    '172.20.*',
    '172.21.*',
    '172.22.*',
    '172.23.*',
    '172.24.*',
    '172.25.*',
    '172.26.*',
    '172.27.*',
    '172.28.*',
    '172.29.*',
    '172.30.*',
    '172.31.*',
    '<local>'
  ]
}

const MODE_OPTIONS: { value: SysProxyMode; label: string }[] = [
  { value: 'manual', label: '手动' },
  { value: 'auto', label: 'PAC' }
]

interface SysproxyDraft {
  enable: boolean
  host: string
  bypass: string[]
  mode: SysProxyMode
  pacScript: string
}

const SysproxyPage: React.FC = () => {
  const { appConfig, mutateAppConfig } = useAppConfig()
  const showToast = usePopoverToast()

  const [draft, setDraft] = useState<SysproxyDraft>(() => {
    const sysProxy = appConfig?.sysProxy
    return {
      enable: sysProxy?.enable ?? false,
      host: sysProxy?.host ?? '',
      bypass: sysProxy?.bypass ?? defaultBypass(platform),
      mode: sysProxy?.mode ?? 'manual',
      pacScript: sysProxy?.pacScript ?? DEFAULT_PAC_SCRIPT
    }
  })
  // 用户改过草稿后，不再用磁盘配置覆盖；保存成功后重置
  const [dirty, setDirty] = useState(false)

  useEffect(() => {
    if (dirty) return
    const sysProxy = appConfig?.sysProxy
    setDraft({
      enable: sysProxy?.enable ?? false,
      host: sysProxy?.host ?? '',
      bypass: sysProxy?.bypass ?? defaultBypass(platform),
      mode: sysProxy?.mode ?? 'manual',
      pacScript: sysProxy?.pacScript ?? DEFAULT_PAC_SCRIPT
    })
  }, [appConfig?.sysProxy, dirty])

  const patchDraft = useCallback((patch: Partial<SysproxyDraft>): void => {
    setDirty(true)
    setDraft((prev) => ({ ...prev, ...patch }))
  }, [])

  const normalizedBypass = draft.bypass.map((entry) => entry.trim()).filter(Boolean)
  const hasInvalidBypass = normalizedBypass.some(
    (entry) => !sysProxyBypassValidator(entry, platform)
  )

  const addDefaultBypass = useCallback(() => {
    setDirty(true)
    setDraft((prev) => ({ ...prev, bypass: [...defaultBypass(platform), ...prev.bypass] }))
  }, [])

  // PAC 脚本在编辑器窗口里改；保存时编辑器负责写配置并按需重新应用系统代理
  const openPacEditor = useCallback(() => {
    void openEditor('pac', 'pac', 'PAC 脚本')
  }, [])

  const save = useCallback(async () => {
    const sysProxyPatch: ISysProxyConfig = { ...draft }
    if (hasInvalidBypass) {
      // 存在非法条目时不覆盖已保存的绕过列表，其它设置照常保存
      delete sysProxyPatch.bypass
    } else {
      sysProxyPatch.bypass = normalizedBypass
    }
    try {
      await patchAppConfigIpc({ sysProxy: sysProxyPatch })
      // 系统代理已开启时重新应用，让 host / 模式 / PAC / 绕过列表立即生效
      if (appConfig?.sysProxy?.enable) {
        await triggerSysProxy(true)
      }
      setDirty(false)
      showToast('已保存')
    } catch (e) {
      showToast('保存失败：' + String(e))
    } finally {
      mutateAppConfig()
    }
  }, [
    appConfig?.sysProxy?.enable,
    draft,
    hasInvalidBypass,
    mutateAppConfig,
    normalizedBypass,
    showToast
  ])

  return (
    <SubPage
      title="系统代理"
      action={
        dirty ? (
          <button className="mini-btn primary" onClick={() => void save()}>
            保存
          </button>
        ) : undefined
      }
    >
      <Group title="代理模式">
        <Cell
          title="代理模式"
          right={
            <Segmented<SysProxyMode>
              value={draft.mode}
              options={MODE_OPTIONS}
              onChange={(mode) => patchDraft({ mode })}
            />
          }
        />
        {draft.mode === 'auto' ? (
          <Cell title="PAC 脚本" value="编辑" onClick={openPacEditor} />
        ) : null}
      </Group>

      <Group title="代理主机">
        <TextField
          label="代理主机"
          value={draft.host}
          placeholder="默认 127.0.0.1 若无特殊需求请勿修改"
          onCommit={(host) => patchDraft({ host })}
        />
      </Group>

      {draft.mode === 'manual' ? (
        <Group
          title="绕过列表"
          footer={hasInvalidBypass ? '无效的绕过项不会被保存，请先修正或删除。' : undefined}
        >
          <div className="region-actions">
            <button className="mini-btn" onClick={addDefaultBypass}>
              添加默认绕过
            </button>
          </div>
          <ListField
            value={draft.bypass}
            placeholder={`每行一个，如：${platform === 'win32' ? '127.*' : '192.168.0.0/16'}`}
            onCommit={(bypass) => patchDraft({ bypass })}
          />
        </Group>
      ) : null}
    </SubPage>
  )
}

export default SysproxyPage
