/**
 * 订阅管理子页面（360×620 托盘弹窗）。
 *
 * 对照旧主窗口 pages/profiles.tsx + components/profiles/{profile-item,edit-info-modal,qr-code-modal}.tsx：
 * - 订阅列表：名称 / 类型 / 更新时间 / 流量与到期，当前订阅打勾，点名称切换。
 * - 每项操作：更新、编辑信息（二级视图）、编辑文件（openEditor）、编辑规则片段、
 *   二维码、复制链接、打开文件所在位置、删除。
 * - 导入：远程 URL 与本地文件，复用「编辑信息」的 import 模式。
 * - 全部更新：与旧页批量更新顺序一致。
 * - 排序旧页用拖拽，这里改成上移 / 下移按钮（setProfileConfig）。
 * - 隧道与可视化规则编辑太大，改由「编辑文件」在 YAML 里直接改（见报告说明）。
 */
import React, { useCallback, useEffect, useMemo, useState } from 'react'
import { QRCodeSVG } from 'qrcode.react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { useOverrideConfig } from '@renderer/hooks/use-override-config'
import { useProfileConfig } from '@renderer/hooks/use-profile-config'
import { usePluginConfig } from '@renderer/hooks/use-plugin-config'
import {
  addProfileItem as addProfileItemIpc,
  addProfileUpdater,
  changeCurrentProfile,
  getFilePath,
  loginPlugin,
  mihomoHotReloadConfig,
  openEditor,
  openFile,
  patchPluginItem,
  readTextFile,
  removePlugin,
  removeProfileItem,
  setProfileConfig,
  updatePluginProfile,
  updateProfileItem as updateProfileItemIpc
} from '@renderer/utils/ipc'
import { send as ipcSend } from '@renderer/utils/bridge'
import { SubPage } from '../nav'
import { Cell, Empty, Group, SearchBox, Segmented, Switch, TextField } from '../components/ui'
import { CheckIcon } from '../components/icons'
import { usePopoverToast } from '../components/toast'
import { subscriptionSummary } from '../logic/subscription'
import { describeProfileInterval, parseProfileInterval } from '../logic/profile-interval'
import './profiles.css'

/** 订阅缩略字颜色，和订阅 tab 保持一致。 */
const TILE_COLORS = ['#5e5ce6', '#ff9f0a', '#30d158', '#ff375f', '#0a84ff', '#bf5af2', '#ac8e68']

function tileColor(name: string): string {
  let h = 0
  for (let i = 0; i < name.length; i++) h = (h * 31 + name.charCodeAt(i)) >>> 0
  return TILE_COLORS[h % TILE_COLORS.length]
}

/** 订阅列表项顶部标签：当前订阅优先，其次订阅类型。 */
function typeLabel(item: IProfileItem, isCurrent: boolean): string {
  if (isCurrent) return '当前'
  if (item.type === 'remote') return '远程'
  if (item.type === 'plugin') return '插件'
  return '本地'
}

/** 远程订阅的流量与到期概要（本地 / 插件没有 extra）。 */
function itemSummary(item: IProfileItem): string {
  const extra = item.extra
  if (!extra) return ''
  const total = extra.total ?? 0
  const used = (extra.upload ?? 0) + (extra.download ?? 0)
  const parts: string[] = []
  if (total > 0) {
    parts.push(`${calcTraffic(used)} / ${calcTraffic(total)}`)
  }
  if (extra.expire) {
    parts.push(`${new Date(extra.expire * 1000).toISOString().slice(0, 10)} 到期`)
  }
  return parts.join(' · ')
}

/** 流量格式化（与旧 utils/calc.ts 的 calcTraffic 一致，避免跨层引用 HeroUI 页面）。 */
function calcTraffic(byte: number): string {
  if (!Number.isFinite(byte) || byte < 0) return '0 B'
  if (byte < 1024) return `${formatByte(byte)} B`
  byte /= 1024
  if (byte < 1024) return `${formatByte(byte)} KB`
  byte /= 1024
  if (byte < 1024) return `${formatByte(byte)} MB`
  byte /= 1024
  if (byte < 1024) return `${formatByte(byte)} GB`
  byte /= 1024
  if (byte < 1024) return `${formatByte(byte)} TB`
  byte /= 1024
  return `${formatByte(byte)} PB`
}

function formatByte(num: number): string {
  const str = num.toFixed(2)
  if (str.length <= 5) return str
  if (str.length === 6) return num.toFixed(1)
  return Math.round(num).toString()
}

/** 更新时间：中文相对时间（纯函数，便于阅读）。 */
function relativeTime(updated?: number, now = Date.now()): string {
  if (!updated) return ''
  const diff = Math.max(0, now - updated)
  if (diff < 60 * 1000) return '刚刚更新'
  if (diff < 60 * 60 * 1000) return `${Math.floor(diff / 60000)} 分钟前更新`
  if (diff < 24 * 60 * 60 * 1000) return `${Math.floor(diff / 3600000)} 小时前更新`
  return `${Math.floor(diff / 86400000)} 天前更新`
}

/** 编辑信息视图里，输入框草稿：避免整页重渲染时把未提交的输入冲掉。 */
interface InfoDraft {
  name: string
  ageSecretKey: string
  url: string
  authToken: string
  userAgent: string
  interval: string
  updateTimeout: string
}

const ProfilesPage: React.FC = () => {
  const { profileConfig } = useProfileConfig()
  const { overrideConfig } = useOverrideConfig()
  const { pluginConfig, mutatePluginConfig } = usePluginConfig()
  const { appConfig } = useAppConfig()
  const showToast = usePopoverToast()

  const items = useMemo(() => profileConfig?.items ?? [], [profileConfig])
  const currentId = profileConfig?.current

  const [search, setSearch] = useState('')
  // 当前打开的二级视图：null 列表 | { mode: 'edit' | 'import'; id?: string }
  const [editing, setEditing] = useState<{ mode: 'edit' | 'import'; id?: string } | null>(null)
  const [busyId, setBusyId] = useState<string | null>(null)
  const [updatingAll, setUpdatingAll] = useState(false)
  const [saving, setSaving] = useState(false)
  const [selectingFile, setSelectingFile] = useState(false)
  const [now, setNow] = useState(() => Date.now())

  // 每分钟刷新一次相对时间
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 60000)
    return () => clearInterval(timer)
  }, [])

  // 二级视图里的草稿（编辑 / 导入共用），每次打开时重置。
  const [draft, setDraft] = useState<InfoDraft>(() => emptyDraft())
  // 导入模式下当前订阅类型
  const [draftType, setDraftType] = useState<'remote' | 'local'>('remote')
  const [draftFile, setDraftFile] = useState<string | undefined>(undefined)
  const [draftUseProxy, setDraftUseProxy] = useState(false)
  const [draftAutoUpdate, setDraftAutoUpdate] = useState(false)
  const [draftAllowFixedInterval, setDraftAllowFixedInterval] = useState(false)
  const [draftOverride, setDraftOverride] = useState<string[]>([])

  const overrideItems = useMemo(() => overrideConfig?.items ?? [], [overrideConfig])
  const availableOverrides = useMemo(
    () => overrideItems.filter((i) => !i.global && !draftOverride.includes(i.id)),
    [overrideItems, draftOverride]
  )
  const globalOverrides = useMemo(() => overrideItems.filter((i) => i.global), [overrideItems])

  const pluginItems = useMemo(() => pluginConfig?.items ?? [], [pluginConfig])
  const pluginById = useMemo(() => {
    const map = new Map<string, IPluginItem>()
    for (const p of pluginItems) map.set(p.id, p)
    return map
  }, [pluginItems])

  const filteredItems = useMemo(() => {
    const q = search.trim().toLowerCase()
    if (!q) return items
    return items.filter((i) => i.name.toLowerCase().includes(q))
  }, [items, search])

  function emptyDraft(): InfoDraft {
    return {
      name: '',
      ageSecretKey: '',
      url: '',
      authToken: '',
      userAgent: '',
      interval: '',
      updateTimeout: ''
    }
  }

  /** 打开编辑视图，用订阅项当前值初始化草稿。 */
  const openEdit = useCallback(
    (id: string): void => {
      const item = items.find((i) => i.id === id)
      if (!item) return
      setEditing({ mode: 'edit', id })
      setDraft({
        name: item.name ?? '',
        ageSecretKey: item.ageSecretKey ?? '',
        url: item.url ?? '',
        authToken: item.authToken ?? '',
        userAgent: item.userAgent ?? '',
        interval: item.interval?.toString() ?? '',
        updateTimeout: item.updateTimeout?.toString() ?? ''
      })
      setDraftType(item.type === 'local' ? 'local' : 'remote')
      setDraftFile(item.file)
      setDraftUseProxy(item.useProxy ?? false)
      setDraftAutoUpdate(item.autoUpdate ?? false)
      setDraftAllowFixedInterval(item.allowFixedInterval ?? false)
      setDraftOverride(item.override ?? [])
    },
    [items]
  )

  const openImport = useCallback((): void => {
    setEditing({ mode: 'import' })
    setDraft(emptyDraft())
    setDraftType('remote')
    setDraftFile(undefined)
    setDraftUseProxy(false)
    setDraftAutoUpdate(false)
    setDraftAllowFixedInterval(false)
    setDraftOverride([])
  }, [])

  const closeEditor = useCallback((): void => {
    setEditing(null)
    setSaving(false)
    setSelectingFile(false)
  }, [])

  const patchDraft = useCallback((patch: Partial<InfoDraft>): void => {
    setDraft((prev) => ({ ...prev, ...patch }))
  }, [])

  /** 选择本地订阅文件：读文本内容并填入导入草稿。 */
  const selectLocalFile = useCallback(async (): Promise<void> => {
    setSelectingFile(true)
    try {
      const files = await getFilePath(['yml', 'yaml'])
      if (!files?.length) return
      const content = await readTextFile(files[0])
      const fileName = files[0].split('/').pop()?.split('\\').pop()
      setDraftType('local')
      setDraftFile(content)
      setDraft((prev) => ({ ...prev, name: prev.name || fileName || '' }))
    } catch (e) {
      showToast('选择文件失败：' + String(e))
    } finally {
      setSelectingFile(false)
    }
  }, [showToast])

  /** 覆写选择列表：全局覆写只读展示，其余可添加 / 移除。 */
  const addOverride = useCallback((id: string): void => {
    setDraftOverride((prev) => (prev.includes(id) ? prev : [...prev, id]))
  }, [])

  const removeOverride = useCallback((id: string): void => {
    setDraftOverride((prev) => prev.filter((x) => x !== id))
  }, [])

  const canSave = (): boolean => {
    if (editing?.mode === 'import') {
      if (draftType === 'remote') return Boolean(draft.url.trim())
      return draftFile != null
    }
    return true
  }

  /** 保存：导入 / 编辑两种模式，对齐旧 edit-info-modal.tsx。 */
  const saveInfo = useCallback(async (): Promise<void> => {
    if (!editing) return
    const parsedInterval = parseProfileInterval(draft.interval)
    if (!parsedInterval.ok) {
      showToast('更新间隔不合法')
      return
    }
    const baseItem: Partial<IProfileItem> = {
      name: draft.name,
      ageSecretKey: draft.ageSecretKey || undefined,
      override: draftOverride,
      useProxy: draftUseProxy,
      autoUpdate: draftAutoUpdate,
      allowFixedInterval: draftAutoUpdate ? draftAllowFixedInterval : undefined,
      interval: parsedInterval.value,
      updateTimeout:
        draft.updateTimeout === '' ? undefined : Number(draft.updateTimeout) || undefined
    }

    setSaving(true)
    try {
      if (editing.mode === 'import') {
        await addProfileItemIpc({
          ...baseItem,
          type: draftType,
          url: draftType === 'remote' ? draft.url.trim() : undefined,
          file: draftType === 'local' ? draftFile : undefined
        })
      } else if (editing.id) {
        const oldItem = items.find((i) => i.id === editing.id)
        if (!oldItem) throw new Error('订阅不存在')
        const updated: IProfileItem = {
          ...oldItem,
          ...baseItem,
          url: oldItem.type === 'remote' ? draft.url.trim() : oldItem.url,
          file: oldItem.type === 'local' ? draftFile : oldItem.file
        }
        await updateProfileItemIpc(updated)
        await addProfileUpdater(updated)
        await mihomoHotReloadConfig()
      }
      closeEditor()
      showToast('已保存')
    } catch (e) {
      showToast('保存失败：' + String(e))
    } finally {
      setSaving(false)
    }
  }, [
    editing,
    draft,
    draftType,
    draftFile,
    draftUseProxy,
    draftAutoUpdate,
    draftAllowFixedInterval,
    draftOverride,
    items,
    closeEditor,
    showToast
  ])

  /** 删除订阅：危险操作先确认。 */
  const handleDelete = useCallback(
    async (item: IProfileItem): Promise<void> => {
      if (!window.confirm(`确定要删除订阅「${item.name}」吗？此操作无法撤销。`)) return
      try {
        await removeProfileItem(item.id)
        ipcSend('updateTrayMenu')
        showToast('已删除')
      } catch (e) {
        showToast('删除失败：' + String(e))
      }
    },
    [showToast]
  )

  /** 切换当前订阅。 */
  const handleSelect = useCallback(
    async (item: IProfileItem): Promise<void> => {
      if (item.id === currentId) return
      try {
        await changeCurrentProfile(item.id)
        ipcSend('updateTrayMenu')
        showToast(`已切换到 ${item.name}`)
      } catch (e) {
        showToast('切换失败：' + String(e))
      }
    },
    [currentId, showToast]
  )

  /** 单个更新：远程走 addProfileItem，插件走 updatePluginProfile，本地不显示。 */
  const handleUpdate = useCallback(
    async (item: IProfileItem): Promise<void> => {
      setBusyId(item.id)
      try {
        if (item.type === 'remote') {
          await addProfileItemIpc(item)
        } else if (item.type === 'plugin') {
          if (!item.pluginId) throw new Error('插件订阅缺少 pluginId')
          await updatePluginProfile(item.pluginId, true)
          mutatePluginConfig()
        }
        showToast(`${item.name} 已更新`)
      } catch (e) {
        showToast('更新失败：' + String(e))
      } finally {
        setBusyId(null)
      }
    },
    [mutatePluginConfig, showToast]
  )

  /** 插件登录：旧 plugin-item.tsx 的逻辑。 */
  const handleLoginPlugin = useCallback(
    async (item: IProfileItem): Promise<void> => {
      if (!item.pluginId) return
      setBusyId(item.id)
      try {
        await loginPlugin(item.pluginId)
        showToast('已在系统浏览器打开，请完成登录')
      } catch (e) {
        showToast('登录失败：' + String(e))
      } finally {
        setBusyId(null)
        mutatePluginConfig()
      }
    },
    [mutatePluginConfig, showToast]
  )

  /** 插件列表里的登录 / 删除 / 走代理（直接操作 IPluginItem）。 */
  const loginPluginById = useCallback(
    async (plugin: IPluginItem): Promise<void> => {
      setBusyId(plugin.id)
      try {
        await loginPlugin(plugin.id)
        showToast('已在系统浏览器打开，请完成登录')
      } catch (e) {
        showToast('登录失败：' + String(e))
      } finally {
        setBusyId(null)
        mutatePluginConfig()
      }
    },
    [mutatePluginConfig, showToast]
  )

  const removePluginById = useCallback(
    async (plugin: IPluginItem): Promise<void> => {
      if (!window.confirm(`确认删除该插件「${plugin.name}」及其订阅？`)) return
      try {
        await removePlugin(plugin.id)
        mutatePluginConfig()
        showToast('已删除')
      } catch (e) {
        showToast('删除失败：' + String(e))
      }
    },
    [mutatePluginConfig, showToast]
  )

  const togglePluginProxy = useCallback(
    async (plugin: IPluginItem, current: boolean): Promise<void> => {
      try {
        await patchPluginItem(plugin.id, { useProxy: !current })
        mutatePluginConfig()
      } catch (e) {
        showToast('设置失败：' + String(e))
      }
    },
    [mutatePluginConfig, showToast]
  )

  /** 全部更新：与旧 pages/profiles.tsx 的批量顺序一致。 */
  const handleUpdateAll = useCallback(async (): Promise<void> => {
    setUpdatingAll(true)
    try {
      for (const item of items) {
        if (item.id === currentId) continue
        if (item.type === 'remote') {
          await addProfileItemIpc(item)
        } else if (item.type === 'plugin' && item.pluginId) {
          await updatePluginProfile(item.pluginId, true)
        }
      }
      const currentItem = items.find((item) => item.id === currentId)
      if (currentItem && currentItem.type === 'remote') {
        await addProfileItemIpc(currentItem)
      } else if (currentItem?.type === 'plugin' && currentItem.pluginId) {
        await updatePluginProfile(currentItem.pluginId, true)
      }
      mutatePluginConfig()
      showToast('全部更新完成')
    } catch (e) {
      showToast('更新失败：' + String(e))
    } finally {
      setUpdatingAll(false)
    }
  }, [items, currentId, mutatePluginConfig, showToast])

  /** 上移 / 下移：setProfileConfig 持久化，保留当前订阅引用不变。 */
  const moveItem = useCallback(
    async (index: number, offset: -1 | 1): Promise<void> => {
      const target = index + offset
      if (target < 0 || target >= items.length) return
      const next = [...items]
      const [moved] = next.splice(index, 1)
      next.splice(target, 0, moved)
      try {
        await setProfileConfig({ current: currentId, items: next })
      } catch (e) {
        showToast('排序失败：' + String(e))
      }
    },
    [items, currentId, showToast]
  )

  const copyText = useCallback(
    async (text: string, label: string): Promise<void> => {
      try {
        await navigator.clipboard.writeText(text)
        showToast(`${label}已复制`)
      } catch (e) {
        showToast('复制失败：' + String(e))
      }
    },
    [showToast]
  )

  /** 二维码视图：远程订阅用 qrcode.react 渲染，否则显示链接。 */
  const [qrItem, setQrItem] = useState<IProfileItem | null>(null)

  // 二级视图：二维码
  if (qrItem) {
    return (
      <SubPage title={qrItem.name || '订阅二维码'}>
        <div className="profiles-qr-wrap">
          {qrItem.url ? (
            <div className="profiles-qr">
              <QRCodeSVG value={qrItem.url} size={200} level="M" />
            </div>
          ) : (
            <Empty>该订阅没有链接</Empty>
          )}
          {qrItem.url ? (
            <button className="link-btn" onClick={() => void copyText(qrItem.url ?? '', '链接')}>
              复制链接
            </button>
          ) : null}
          <div className="profiles-qr-url">{qrItem.url ?? ''}</div>
          <button className="mini-btn" onClick={() => setQrItem(null)}>
            返回
          </button>
        </div>
      </SubPage>
    )
  }

  // 二级视图：编辑信息 / 导入
  if (editing) {
    const isImport = editing.mode === 'import'
    const intervalHint = describeProfileInterval(draft.interval)
    return (
      <SubPage
        title={isImport ? '导入订阅' : '编辑订阅信息'}
        action={
          <button
            className="mini-btn primary"
            disabled={saving || selectingFile || !canSave()}
            onClick={() => void saveInfo()}
          >
            {saving ? '保存中…' : isImport ? '导入' : '保存'}
          </button>
        }
      >
        <div className="profiles-back">
          <button className="back" onClick={closeEditor} aria-label="返回">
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
            返回
          </button>
        </div>

        {isImport && (
          <Group title="类型">
            <Cell
              title="订阅类型"
              right={
                <Segmented<'remote' | 'local'>
                  value={draftType}
                  options={[
                    { value: 'remote', label: '远程' },
                    { value: 'local', label: '本地' }
                  ]}
                  onChange={setDraftType}
                />
              }
            />
          </Group>
        )}

        <Group title="基本信息">
          <TextField
            label="名称"
            value={draft.name}
            placeholder="订阅名称"
            onCommit={(v) => patchDraft({ name: v })}
          />
          {isImport && draftType === 'local' && (
            <Cell
              title="配置文件"
              value={draftFile ? draft.name || '已选择文件' : '选择文件'}
              onClick={() => void selectLocalFile()}
            />
          )}
          {(!isImport || draftType === 'remote') && (
            <>
              <TextField
                label="订阅地址"
                value={draft.url}
                placeholder="https://…"
                onCommit={(v) => patchDraft({ url: v })}
              />
              <TextField
                label="授权令牌"
                value={draft.authToken}
                secret
                placeholder="Bearer token 或其他认证头值"
                onCommit={(v) => patchDraft({ authToken: v })}
              />
              <TextField
                label="User Agent"
                value={draft.userAgent}
                placeholder="留空则使用全局 User Agent"
                onCommit={(v) => patchDraft({ userAgent: v })}
              />
            </>
          )}
          <TextField
            label="Age 解密密钥"
            value={draft.ageSecretKey}
            secret
            placeholder="AGE-SECRET-KEY-1…"
            onCommit={(v) => patchDraft({ ageSecretKey: v })}
          />
        </Group>

        {(!isImport || draftType === 'remote') && (
          <Group title="更新">
            <Cell
              title="使用代理更新"
              right={<Switch on={draftUseProxy} onToggle={() => setDraftUseProxy((v) => !v)} />}
            />
            <Cell
              title="自动更新"
              right={<Switch on={draftAutoUpdate} onToggle={() => setDraftAutoUpdate((v) => !v)} />}
            />
            {draftAutoUpdate && (
              <>
                <TextField
                  label="更新间隔"
                  value={draft.interval}
                  placeholder="例如：30 或 0 * * * *"
                  onCommit={(v) => patchDraft({ interval: v })}
                />
                <div className={`profiles-hint ${intervalHint.invalid ? 'invalid' : ''}`}>
                  {intervalHint.text}
                </div>
                <Cell
                  title="固定更新间隔"
                  sub="以订阅返回的 profile-update-interval 为准"
                  right={
                    <Switch
                      on={draftAllowFixedInterval}
                      onToggle={() => setDraftAllowFixedInterval((v) => !v)}
                    />
                  }
                />
              </>
            )}
            <TextField
              label="更新超时时间"
              value={draft.updateTimeout}
              placeholder="以秒为单位，留空使用默认值"
              onCommit={(v) => patchDraft({ updateTimeout: v })}
            />
          </Group>
        )}

        <Group title="覆写">
          {globalOverrides.map((item) => (
            <Cell key={item.id} title={item.name} sub="全局覆写不可选择" value="全局" />
          ))}
          {draftOverride.map((id) => {
            const item = overrideItems.find((t) => t.id === id)
            if (!item || item.global) return null
            return (
              <Cell
                key={id}
                title={item.name}
                right={
                  <button className="link-btn danger" onClick={() => removeOverride(id)}>
                    移除
                  </button>
                }
              />
            )
          })}
          {availableOverrides.map((item) => (
            <Cell
              key={item.id}
              title={item.name}
              right={
                <button className="link-btn" onClick={() => addOverride(item.id)}>
                  添加
                </button>
              }
            />
          ))}
        </Group>
      </SubPage>
    )
  }

  // 主视图：订阅列表
  return (
    <SubPage
      title="订阅管理"
      action={
        items.length > 0 ? (
          <button
            className="mini-btn"
            disabled={updatingAll}
            onClick={() => void handleUpdateAll()}
          >
            {updatingAll ? '更新中…' : '全部更新'}
          </button>
        ) : undefined
      }
    >
      <SearchBox value={search} onChange={setSearch} placeholder="搜索订阅" />

      {items.length === 0 ? (
        <Empty>还没有订阅，点下方「导入订阅」开始。</Empty>
      ) : (
        <Group>
          {filteredItems.map((item, index) => {
            const isCurrent = item.id === currentId
            const summary = subscriptionSummary(item, now)
            const plugin = item.pluginId ? pluginById.get(item.pluginId) : undefined
            const needsLogin = plugin?.status === 'needs-login' || plugin?.status === 'needs-reauth'
            const showPluginLogin = item.type === 'plugin' && item.pluginId && needsLogin
            const busy = busyId === item.id
            return (
              <div key={item.id} className="profile-item">
                <div className="profile-item-head">
                  <button
                    className="profile-item-main"
                    onClick={() => void handleSelect(item)}
                    aria-label={`切换到 ${item.name}`}
                  >
                    <span className="profile-tile" style={{ background: tileColor(item.name) }}>
                      {item.name.slice(0, 1).toUpperCase()}
                    </span>
                    <span className="profile-name">
                      <span className="profile-title-row">
                        <span className="profile-title">{item.name}</span>
                        <span className="profile-tag">{typeLabel(item, isCurrent)}</span>
                      </span>
                      <span className="profile-meta">
                        {summary.updatedText
                          ? summary.updatedText
                          : relativeTime(item.updated, now)}
                        {summary.totalGB > 0 ? ` · ${Math.round(summary.remainGB)} GB 剩余` : ''}
                        {summary.daysLeft === null
                          ? ' · 长期有效'
                          : ` · ${summary.daysLeft} 天后到期`}
                        {itemSummary(item) ? ` · ${itemSummary(item)}` : ''}
                      </span>
                    </span>
                    <span className="profile-check">
                      {isCurrent ? <CheckIcon size={14} /> : null}
                    </span>
                  </button>
                </div>
                <div className="profile-item-actions">
                  {item.type !== 'local' && (
                    <button
                      className="profile-action"
                      disabled={busy || (item.type === 'plugin' && !item.pluginId)}
                      onClick={() => void handleUpdate(item)}
                    >
                      {busy ? '更新中' : '更新'}
                    </button>
                  )}
                  {showPluginLogin && (
                    <button
                      className="profile-action"
                      disabled={busy}
                      onClick={() => void handleLoginPlugin(item)}
                    >
                      登录
                    </button>
                  )}
                  <button className="profile-action" onClick={() => openEdit(item.id)}>
                    编辑信息
                  </button>
                  <button
                    className="profile-action"
                    onClick={() => void openEditor('profile', item.id, item.name)}
                  >
                    编辑文件
                  </button>
                  <button
                    className="profile-action"
                    onClick={() => void openEditor('rule', item.id, item.name)}
                  >
                    编辑规则
                  </button>
                  {item.url ? (
                    <button className="profile-action" onClick={() => setQrItem(item)}>
                      二维码
                    </button>
                  ) : null}
                  {item.url ? (
                    <button
                      className="profile-action"
                      onClick={() => void copyText(item.url ?? '', '链接')}
                    >
                      复制链接
                    </button>
                  ) : null}
                  <button
                    className="profile-action"
                    onClick={() => void openFile('profile', item.id)}
                  >
                    打开文件
                  </button>
                  {index > 0 && (
                    <button className="profile-action" onClick={() => void moveItem(index, -1)}>
                      上移
                    </button>
                  )}
                  {index < items.length - 1 && (
                    <button className="profile-action" onClick={() => void moveItem(index, 1)}>
                      下移
                    </button>
                  )}
                  <button className="profile-action danger" onClick={() => void handleDelete(item)}>
                    删除
                  </button>
                </div>
              </div>
            )
          })}
        </Group>
      )}

      <Group footer="tunnels 与 rules 可直接在「编辑文件」的 YAML 里修改；远程订阅更新后会还原，长期自定义请用覆写。">
        <Cell title="导入订阅" onClick={openImport} />
      </Group>

      {pluginItems.length > 0 && (
        <Group title="插件" footer="插件独立于订阅列表，登录后会自动生成订阅。">
          {pluginItems.map((plugin) => {
            const statusText =
              plugin.status === 'active'
                ? '正常'
                : plugin.status === 'needs-login'
                  ? '待登录'
                  : '需重新登录'
            const useProxy =
              typeof plugin.useProxy === 'boolean'
                ? plugin.useProxy
                : (appConfig?.pluginUseProxy ?? false)
            const pluginBusy = busyId === plugin.id
            return (
              <div key={plugin.id} className="plugin-item">
                <Cell title={plugin.name} sub={plugin.loginUrl} value={statusText} />
                <div className="plugin-item-actions">
                  {(plugin.status === 'needs-login' || plugin.status === 'needs-reauth') && (
                    <button
                      className="profile-action"
                      disabled={pluginBusy}
                      onClick={() => void loginPluginById(plugin)}
                    >
                      {plugin.status === 'needs-login' ? '登录' : '重新登录'}
                    </button>
                  )}
                  <button
                    className="profile-action"
                    disabled={pluginBusy}
                    onClick={() => void removePluginById(plugin)}
                  >
                    删除
                  </button>
                  <button
                    className="profile-action"
                    onClick={() => void togglePluginProxy(plugin, useProxy)}
                  >
                    {useProxy ? '走代理' : '直连'}
                  </button>
                </div>
              </div>
            )
          })}
        </Group>
      )}
    </SubPage>
  )
}

export default ProfilesPage
