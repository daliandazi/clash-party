/**
 * 插件子页面：插件列表 + 安装 .cpx 文件的二级视图。
 *
 * 对照旧主窗口 pages/profiles.tsx 里的插件部分、components/plugins/{plugin-item,plugin-install-modal}.tsx：
 * - 列表：名称、登录域名、状态；登录（loginPlugin）、更新订阅（updatePluginProfile）、
 *   走代理 / 自动更新 / 更新间隔（patchPluginItem）、删除（confirm 后 removePlugin）。
 * - 安装：选择 .cpx → previewPlugin 预览（名称、官网、登录域名、格式）→ installPlugin。
 * - 双击 .cpx 拉起 App 时，主代理调用 usePluginFileOpen 自动跳到安装页。
 * 直接写中文，不使用 HeroUI 与 react-i18next；样式见 plugins.css。
 */
import React, { useCallback, useEffect, useRef, useState } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { PluginConfigProvider, usePluginConfig } from '@renderer/hooks/use-plugin-config'
import {
  installPlugin,
  loginPlugin,
  patchAppConfig as patchAppConfigIpc,
  patchPluginItem,
  previewPlugin,
  removePlugin,
  updatePluginProfile
} from '@renderer/utils/ipc'
import { SubPage } from '../nav'
import { Cell, Group, NumberField, Switch } from '../components/ui'
import { usePopoverToast } from '../components/toast'
import { usePluginFileOpen, type PluginFileOpenResult } from '../logic/plugin-open'
import './plugins.css'

// 与旧安装弹窗一致：防止误选超大文件把渲染层卡死。
// （Rust 的 1 MB MAX_PLUGIN_FILE_BYTES 只限制远程下载，本地文件没有这个限制）
const MAX_CPX_BYTES = 10 * 1024 * 1024

const STATUS_LABEL: Record<IPluginStatus, string> = {
  'needs-login': '待登录',
  active: '正常',
  'needs-reauth': '需重新登录'
}

function abToBase64(buf: ArrayBuffer): string {
  if (typeof Buffer !== 'undefined') {
    return Buffer.from(buf).toString('base64')
  }
  let binary = ''
  const bytes = new Uint8Array(buf)
  const chunkSize = 0x8000
  for (let i = 0; i < bytes.length; i += chunkSize) {
    const chunk = bytes.subarray(i, i + chunkSize)
    binary += String.fromCharCode.apply(null, chunk as unknown as number[])
  }
  return btoa(binary)
}

function hostOf(url: string): string {
  try {
    return new URL(url).host
  } catch {
    return url
  }
}

/** 安装视图：选择 .cpx → 预览 → 安装，与旧 plugin-install-modal 流程一致。 */
const InstallView: React.FC<{
  initial: PluginFileOpenResult | null
  onClose: () => void
  onInstalled: () => void
}> = ({ initial, onClose, onInstalled }) => {
  const { appConfig, mutateAppConfig } = useAppConfig()
  const showToast = usePopoverToast()
  const pluginUseProxy = appConfig?.pluginUseProxy ?? false

  const fileInput = useRef<HTMLInputElement>(null)
  const [fileName, setFileName] = useState('')
  const [fileB64, setFileB64] = useState('')
  const [preview, setPreview] = useState<IPluginDescriptorPreview | null>(null)
  const [busy, setBusy] = useState(false)

  const previewB64 = useCallback(
    async (b64: string): Promise<void> => {
      setBusy(true)
      try {
        setPreview(await previewPlugin(b64))
      } catch (e) {
        const msg = e instanceof Error ? e.message : ''
        showToast(msg.includes('v1') ? '该插件文件格式已过期，请从机场重新获取' : '插件文件无效')
      } finally {
        setBusy(false)
      }
    },
    [showToast]
  )

  const loadFile = useCallback(
    async (f: File): Promise<void> => {
      if (f.size > MAX_CPX_BYTES) {
        showToast('插件文件过大')
        return
      }
      try {
        const b64 = abToBase64(await f.arrayBuffer())
        setFileName(f.name)
        setFileB64(b64)
        setPreview(null)
        await previewB64(b64)
      } catch {
        showToast('插件文件无效')
      }
    },
    [previewB64, showToast]
  )

  // 双击 .cpx 拉起 App：文件已由主进程读取，直接预览
  useEffect(() => {
    if (!initial) return
    setFileName(initial.name)
    setFileB64(initial.fileBytesB64)
    setPreview(null)
    void previewB64(initial.fileBytesB64)
    // 只在挂载时消费 initial，之后的文件切换由父组件重挂载（key）处理
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  const onPickFile = (e: React.ChangeEvent<HTMLInputElement>): void => {
    const f = e.target.files?.[0]
    if (f) void loadFile(f)
  }

  const doInstall = useCallback(async (): Promise<void> => {
    setBusy(true)
    try {
      await installPlugin(fileB64)
      showToast('已安装')
      onInstalled()
    } catch {
      showToast('安装失败')
    } finally {
      setBusy(false)
    }
  }, [fileB64, onInstalled, showToast])

  const toggleProxy = useCallback(
    async (v: boolean): Promise<void> => {
      try {
        await patchAppConfigIpc({ pluginUseProxy: v })
      } catch (e) {
        showToast('设置失败：' + String(e))
      } finally {
        mutateAppConfig()
      }
    },
    [mutateAppConfig, showToast]
  )

  return (
    <>
      {preview ? (
        <Group title="确认安装">
          <Cell title="机场" value={preview.name} />
          {preview.site ? <Cell title="官网" value={preview.site} /> : null}
          <Cell title="登录域名" value={hostOf(preview.loginUrl)} />
          <Cell title="格式" value={preview.spec} />
          <div className="group-foot">
            安装后将在系统浏览器打开该域名登录；密码只输入在机场官网，本应用不会接触你的密码。
          </div>
        </Group>
      ) : (
        <Group title="选择插件文件">
          <div className="plugin-file-row">
            <input
              ref={fileInput}
              type="file"
              accept=".cpx"
              className="plugin-file-hidden"
              onChange={onPickFile}
            />
            <button
              className="plugin-file-btn"
              disabled={busy}
              onClick={() => fileInput.current?.click()}
            >
              {fileName || '选择文件 (.cpx)'}
            </button>
          </div>
        </Group>
      )}

      <Group
        title="安装选项"
        footer="插件请求经由本地混合端口代理发出。仍校验 https、主机、重定向和大小，但无法验证代理最终解析到的 IP，SSRF 防护降级。"
      >
        <Cell
          title="走代理"
          right={<Switch on={pluginUseProxy} onToggle={() => void toggleProxy(!pluginUseProxy)} />}
        />
      </Group>

      <div className="plugin-install-actions">
        <button className="plugin-btn" onClick={onClose}>
          取消
        </button>
        {!preview ? (
          <button
            className="plugin-btn primary"
            disabled={busy || !fileB64}
            onClick={() => void previewB64(fileB64)}
          >
            {busy ? '读取中…' : '下一步'}
          </button>
        ) : (
          <button className="plugin-btn primary" disabled={busy} onClick={() => void doInstall()}>
            {busy ? '安装中…' : '安装'}
          </button>
        )}
      </div>
    </>
  )
}

/** 插件页主体（PluginConfigProvider 内层）。 */
const PluginsPageInner: React.FC = () => {
  const { appConfig } = useAppConfig()
  const { pluginConfig, mutatePluginConfig } = usePluginConfig()
  const showToast = usePopoverToast()

  const items = pluginConfig?.items ?? []
  const [view, setView] = useState<'list' | 'install'>('list')
  const [installFile, setInstallFile] = useState<PluginFileOpenResult | null>(null)
  const [installSeq, setInstallSeq] = useState(0)
  // 记录每个插件的进行中动作：login / update / remove
  const [busy, setBusy] = useState<Record<string, string | undefined>>({})

  const setBusyFor = useCallback((id: string, action?: string): void => {
    setBusy((prev) => {
      const next = { ...prev }
      if (action) next[id] = action
      else delete next[id]
      return next
    })
  }, [])

  const openInstall = useCallback((file: PluginFileOpenResult | null): void => {
    setInstallFile(file)
    setInstallSeq((n) => n + 1)
    setView('install')
  }, [])

  // 双击 .cpx 拉起 App → openPluginFile 事件 → 自动跳到安装页
  usePluginFileOpen((file) => openInstall(file))

  const doLogin = useCallback(
    async (id: string): Promise<void> => {
      setBusyFor(id, 'login')
      showToast('已在系统浏览器打开，请完成登录…')
      try {
        await loginPlugin(id)
        showToast('登录成功')
      } catch {
        showToast('登录失败')
      } finally {
        setBusyFor(id, undefined)
        mutatePluginConfig()
      }
    },
    [mutatePluginConfig, setBusyFor, showToast]
  )

  const doUpdate = useCallback(
    async (id: string): Promise<void> => {
      setBusyFor(id, 'update')
      try {
        await updatePluginProfile(id, true)
        showToast('订阅已更新')
      } catch (e) {
        showToast('更新失败：' + String(e))
      } finally {
        setBusyFor(id, undefined)
        mutatePluginConfig()
      }
    },
    [mutatePluginConfig, setBusyFor, showToast]
  )

  const doRemove = useCallback(
    async (item: IPluginItem): Promise<void> => {
      if (!window.confirm(`确定删除插件「${item.name}」及其订阅吗？`)) return
      setBusyFor(item.id, 'remove')
      try {
        await removePlugin(item.id)
        showToast('已删除')
      } catch (e) {
        showToast('删除失败：' + String(e))
      } finally {
        setBusyFor(item.id, undefined)
        mutatePluginConfig()
      }
    },
    [mutatePluginConfig, setBusyFor, showToast]
  )

  const doPatch = useCallback(
    async (id: string, patch: Partial<IPluginItem>): Promise<void> => {
      try {
        await patchPluginItem(id, patch)
      } catch (e) {
        showToast('保存失败：' + String(e))
      } finally {
        mutatePluginConfig()
      }
    },
    [mutatePluginConfig, showToast]
  )

  const handleInstalled = useCallback((): void => {
    mutatePluginConfig()
    setView('list')
  }, [mutatePluginConfig])

  return (
    <SubPage
      title="插件"
      action={
        view === 'list' ? (
          <button className="mini-btn primary" onClick={() => openInstall(null)}>
            安装
          </button>
        ) : undefined
      }
    >
      {view === 'install' ? (
        <>
          <button className="plugin-back" onClick={() => setView('list')}>
            <svg viewBox="0 0 24 24" width="20" height="20">
              <path
                d="M15 5l-7 7 7 7"
                fill="none"
                stroke="currentColor"
                strokeWidth="2.2"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>
            插件
          </button>
          <InstallView
            key={installSeq}
            initial={installFile}
            onClose={() => setView('list')}
            onInstalled={handleInstalled}
          />
        </>
      ) : items.length === 0 ? (
        <div className="empty">还没有插件，点右上角「安装」添加 .cpx 文件</div>
      ) : (
        <Group title="已安装">
          {items.map((item) => {
            const useProxy =
              typeof item.useProxy === 'boolean'
                ? item.useProxy
                : (appConfig?.pluginUseProxy ?? false)
            const autoUpdate = item.autoUpdate ?? true
            const interval = typeof item.interval === 'number' ? item.interval : 1440
            const needsLogin = item.status === 'needs-login'
            const needsReauth = item.status === 'needs-reauth'
            const loginBusy = busy[item.id] === 'login'
            const updateBusy = busy[item.id] === 'update'
            const removeBusy = busy[item.id] === 'remove'

            return (
              <div className="plugin-card" key={item.id}>
                <div className="plugin-head">
                  <div className="plugin-name">{item.name}</div>
                  <span className={`plugin-status ${item.status}`}>
                    {STATUS_LABEL[item.status]}
                  </span>
                </div>
                {item.loginUrl ? (
                  <div className="plugin-login" title={item.loginUrl}>
                    {hostOf(item.loginUrl)}
                  </div>
                ) : null}
                {needsLogin ? <div className="plugin-tip">已安装，请登录以获取订阅</div> : null}
                {needsReauth ? <div className="plugin-tip warn">登录已失效，请重新登录</div> : null}

                <div className="plugin-actions">
                  {needsLogin || needsReauth ? (
                    <button
                      className="mini-btn"
                      disabled={loginBusy}
                      onClick={() => void doLogin(item.id)}
                    >
                      {loginBusy ? '登录中…' : needsLogin ? '登录' : '重新登录'}
                    </button>
                  ) : null}
                  <button
                    className="mini-btn"
                    disabled={updateBusy || item.status !== 'active'}
                    onClick={() => void doUpdate(item.id)}
                  >
                    {updateBusy ? '更新中…' : '更新订阅'}
                  </button>
                  <button
                    className="mini-btn danger"
                    disabled={removeBusy}
                    onClick={() => void doRemove(item)}
                  >
                    {removeBusy ? '删除中…' : '删除'}
                  </button>
                </div>

                <div className="card">
                  <Cell
                    title="走代理"
                    sub="插件请求经本地混合端口代理发出，SSRF 防护降级"
                    right={
                      <Switch
                        on={useProxy}
                        onToggle={() => void doPatch(item.id, { useProxy: !useProxy })}
                      />
                    }
                  />
                  <Cell
                    title="自动更新"
                    right={
                      <Switch
                        on={autoUpdate}
                        onToggle={() => void doPatch(item.id, { autoUpdate: !autoUpdate })}
                      />
                    }
                  />
                  {autoUpdate ? (
                    <NumberField
                      label="更新间隔（分钟）"
                      value={interval}
                      min={1}
                      onCommit={(v) => void doPatch(item.id, { interval: v })}
                    />
                  ) : null}
                </div>
              </div>
            )
          })}
        </Group>
      )}
    </SubPage>
  )
}

/** 页面内自己包 PluginConfigProvider，不要求外部提供。 */
const PluginsPage: React.FC = () => (
  <PluginConfigProvider>
    <PluginsPageInner />
  </PluginConfigProvider>
)

export default PluginsPage
