/**
 * 覆写子页面：覆写列表与新建 / 编辑 / 更新 / 删除。
 *
 * 对照旧主窗口 pages/override.tsx + components/override/{override-item,edit-info-modal,edit-file-modal,exec-log-modal}.tsx：
 * - 列表项显示名称、类型（YAML / JavaScript）、是否全局、更新时间（仅远程）。
 * - 编辑文件 / 查看执行日志（仅 JS）在编辑器窗口里打开（openEditor）。
 * - 编辑信息在页内用 useState 切二级视图（名称、URL、全局开关）。
 * - 更新远程覆写沿用旧代码的 addOverrideItem（同 id 覆盖并重新下载）。
 * - 删除先 window.confirm，再 removeOverrideItem。
 * - 打开文件位置沿用旧代码的 openFile('override', id, ext)。
 * - 新建：YAML / JS 用旧代码的默认内容，导入远程 URL，打开本地文件。
 * - 排序用上移 / 下移代替旧代码的拖拽。
 */
import React, { useCallback, useEffect, useMemo, useState } from 'react'
import useSWR from 'swr'
import {
  addOverrideItem,
  getOverrideConfig,
  getFilePath,
  mihomoHotReloadConfig,
  openEditor,
  openFile,
  openUrl,
  readTextFile,
  removeOverrideItem,
  setOverrideConfig,
  updateOverrideItem
} from '@renderer/utils/ipc'
import { SubPage } from '../nav'
import { Cell, Group, SearchBox, Switch, TextField } from '../components/ui'
import { usePopoverToast } from '../components/toast'
import { overrideImportFromUrl, overrideTypeLabel, overrideUpdatedText } from '../logic/override'
import './overrides.css'

/** 与旧 locales/zh-CN.json 里 override.defaultContent 一致的中文默认内容。 */
const DEFAULT_CONTENT = {
  yaml: '# https://clashparty.org/docs/guide/override/yaml',
  js: '// https://clashparty.org/docs/guide/override/javascript\nfunction main(config) {\n  return config\n}'
}

const DOCS_URL = 'https://clashparty.org/docs/guide/override'
const REPO_URL = 'https://github.com/mihomo-party-org/override-hub'

/** 页内二级视图：列表或编辑某个覆写的信息。 */
type OverridesView = { kind: 'list' } | { kind: 'edit'; id: string }

const OverridesPage: React.FC = () => {
  const showToast = usePopoverToast()

  // 覆写配置只在需要时读一次；所有写入操作完成后主动刷新，与旧 useOverrideConfig 的 mutate 语义一致。
  const { data: overrideConfig, mutate: mutateOverrideConfig } = useSWR('getOverrideConfig', () =>
    getOverrideConfig()
  )

  const [view, setView] = useState<OverridesView>({ kind: 'list' })
  const [filter, setFilter] = useState('')
  const [importUrl, setImportUrl] = useState('')
  const [importing, setImporting] = useState(false)
  const [busyId, setBusyId] = useState<string | null>(null)

  const items = useMemo(() => overrideConfig?.items ?? [], [overrideConfig])

  // 编辑信息二级视图：item 从列表里取，避免两份状态分叉
  const editingItem = useMemo(() => {
    if (view.kind !== 'edit') return undefined
    return items.find((item) => item.id === view.id)
  }, [items, view])

  // 点击列表项进入编辑信息视图时清空搜索，避免编辑视图里出现列表残留
  const openEditInfo = useCallback((id: string): void => {
    setView({ kind: 'edit', id })
  }, [])

  const backToList = useCallback((): void => {
    setView({ kind: 'list' })
  }, [])

  const refresh = useCallback(async (): Promise<void> => {
    await mutateOverrideConfig()
  }, [mutateOverrideConfig])

  const withRefresh = useCallback(
    async (action: () => Promise<void>): Promise<void> => {
      await action()
      await refresh()
    },
    [refresh]
  )

  const handleImportUrl = useCallback(async (): Promise<void> => {
    const url = importUrl.trim()
    if (!url) return
    const parsed = overrideImportFromUrl(url)
    if (!parsed) {
      showToast('导入失败：URL 无效')
      return
    }
    setImporting(true)
    try {
      await withRefresh(() =>
        addOverrideItem({
          name: parsed.name,
          type: 'remote',
          url,
          ext: parsed.ext
        })
      )
      setImportUrl('')
      showToast('已导入远程覆写')
    } catch (e) {
      showToast('导入失败：' + String(e))
    } finally {
      setImporting(false)
    }
  }, [importUrl, showToast, withRefresh])

  const handleNew = useCallback(
    async (ext: 'yaml' | 'js'): Promise<void> => {
      try {
        await withRefresh(() =>
          addOverrideItem({
            name: ext === 'yaml' ? '新建 YAML' : '新建 JS',
            type: 'local',
            file: DEFAULT_CONTENT[ext],
            ext
          })
        )
        showToast('已新建覆写')
      } catch (e) {
        showToast('新建失败：' + String(e))
      }
    },
    [showToast, withRefresh]
  )

  const handleOpenFile = useCallback(async (): Promise<void> => {
    try {
      const files = await getFilePath(['js', 'yaml'])
      if (files?.length) {
        const content = await readTextFile(files[0])
        const fileName = files[0].split('/').pop()?.split('\\').pop()
        await withRefresh(() =>
          addOverrideItem({
            name: fileName,
            type: 'local',
            file: content,
            ext: fileName?.endsWith('.js') ? 'js' : 'yaml'
          })
        )
        showToast('已导入本地覆写')
      }
    } catch (e) {
      showToast('打开文件失败：' + String(e))
    }
  }, [showToast, withRefresh])

  const handleEditFile = useCallback((item: IOverrideItem): void => {
    void openEditor(item.ext === 'js' ? 'override-js' : 'override-yaml', item.id, item.name)
  }, [])

  const handleOpenLog = useCallback((item: IOverrideItem): void => {
    void openEditor('override-log', item.id, item.name)
  }, [])

  const handleOpenLocation = useCallback((item: IOverrideItem): void => {
    void openFile('override', item.id, item.ext)
  }, [])

  const handleUpdateRemote = useCallback(
    async (item: IOverrideItem): Promise<void> => {
      setBusyId(item.id)
      try {
        // 照旧代码：addOverrideItem 在 id 相同时覆盖并重新下载远端内容
        await withRefresh(() => addOverrideItem(item))
        await mihomoHotReloadConfig()
        showToast('远程覆写已更新')
      } catch (e) {
        showToast('更新失败：' + String(e))
      } finally {
        setBusyId(null)
      }
    },
    [showToast, withRefresh]
  )

  const handleDelete = useCallback(
    async (item: IOverrideItem): Promise<void> => {
      if (!window.confirm(`确定删除「${item.name}」吗？`)) return
      try {
        await withRefresh(() => removeOverrideItem(item.id))
        showToast('已删除')
      } catch (e) {
        showToast('删除失败：' + String(e))
      }
    },
    [showToast, withRefresh]
  )

  const handleMove = useCallback(
    async (index: number, offset: -1 | 1): Promise<void> => {
      const nextIndex = index + offset
      if (nextIndex < 0 || nextIndex >= items.length) return
      const next = [...items]
      const [moved] = next.splice(index, 1)
      next.splice(nextIndex, 0, moved)
      try {
        await withRefresh(() => setOverrideConfig({ items: next }))
      } catch (e) {
        showToast('排序失败：' + String(e))
      }
    },
    [items, showToast, withRefresh]
  )

  // 保存编辑信息（对照 edit-info-modal：仅名称 / URL / 全局开关）
  const saveEditInfo = useCallback(
    async (next: IOverrideItem): Promise<void> => {
      try {
        await withRefresh(() => updateOverrideItem(next))
        await mihomoHotReloadConfig()
        backToList()
        showToast('已保存')
      } catch (e) {
        showToast('保存失败：' + String(e))
      }
    },
    [backToList, showToast, withRefresh]
  )

  const filteredItems = useMemo(() => {
    const keyword = filter.trim().toLowerCase()
    if (!keyword) return items
    return items.filter((item) => item.name.toLowerCase().includes(keyword))
  }, [filter, items])

  return (
    <SubPage
      title="覆写"
      action={
        <a
          className="mini-btn"
          href={DOCS_URL}
          target="_blank"
          rel="noreferrer"
          onClick={(e) => e.stopPropagation()}
        >
          文档
        </a>
      }
    >
      {view.kind === 'edit' && editingItem ? (
        <EditInfoView item={editingItem} onBack={backToList} onSave={saveEditInfo} />
      ) : (
        <>
          <Group title="导入远程 URL">
            <div className="override-add">
              <input
                className="search"
                placeholder="输入覆写 URL"
                value={importUrl}
                onChange={(e) => setImportUrl(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') void handleImportUrl()
                }}
              />
              <div className="override-add-actions">
                <button
                  onClick={() => void handleImportUrl()}
                  disabled={importing || !importUrl.trim()}
                >
                  {importing ? '导入中…' : '导入'}
                </button>
                <button onClick={() => void handleOpenFile()}>打开本地文件</button>
              </div>
            </div>
          </Group>

          <Group title="新建">
            <div className="override-new-actions">
              <button onClick={() => void handleNew('yaml')}>新建 YAML</button>
              <button onClick={() => void handleNew('js')}>新建 JS</button>
            </div>
          </Group>

          <Group title="覆写列表">
            <SearchBox value={filter} onChange={setFilter} placeholder="搜索覆写" />
            {filteredItems.length === 0 ? (
              <div className="empty">{items.length === 0 ? '还没有覆写' : '没有匹配的覆写'}</div>
            ) : (
              filteredItems.map((item) => {
                const index = items.indexOf(item)
                return (
                  <OverrideRow
                    key={item.id}
                    item={item}
                    index={index}
                    count={items.length}
                    busy={busyId === item.id}
                    onEditInfo={() => openEditInfo(item.id)}
                    onEditFile={() => handleEditFile(item)}
                    onOpenLog={() => handleOpenLog(item)}
                    onOpenLocation={() => handleOpenLocation(item)}
                    onUpdate={() => void handleUpdateRemote(item)}
                    onDelete={() => void handleDelete(item)}
                    onMove={(offset) => void handleMove(index, offset)}
                  />
                )
              })
            )}
          </Group>

          <Group footer="覆写仓库收集了社区维护的常用覆写文件。">
            <Cell title="使用文档" onClick={() => void openUrl(DOCS_URL)} />
            <Cell title="覆写仓库" onClick={() => void openUrl(REPO_URL)} />
          </Group>
        </>
      )}
    </SubPage>
  )
}

/** 单个覆写行：列表项信息 + 上移 / 下移 + 行内操作按钮。 */
const OverrideRow: React.FC<{
  item: IOverrideItem
  index: number
  count: number
  busy: boolean
  onEditInfo: () => void
  onEditFile: () => void
  onOpenLog: () => void
  onOpenLocation: () => void
  onUpdate: () => void
  onDelete: () => void
  onMove: (offset: -1 | 1) => void
}> = ({
  item,
  index,
  count,
  busy,
  onEditInfo,
  onEditFile,
  onOpenLog,
  onOpenLocation,
  onUpdate,
  onDelete,
  onMove
}) => {
  const updated = overrideUpdatedText(item.updated, Date.now())
  return (
    <div className="override-item">
      <Cell
        title={item.name}
        sub={`${overrideTypeLabel(item.ext)}${item.global ? ' · 全局' : ''}${
          item.type === 'remote' && updated ? ` · ${updated}` : ''
        }`}
        onClick={onEditInfo}
      />
      <div className="override-item-controls">
        <button
          className="mini-icon"
          disabled={index === 0}
          onClick={() => onMove(-1)}
          aria-label="上移"
        >
          ↑
        </button>
        <button
          className="mini-icon"
          disabled={index === count - 1}
          onClick={() => onMove(1)}
          aria-label="下移"
        >
          ↓
        </button>
        <button className="link-btn" onClick={onEditFile}>
          编辑文件
        </button>
        {item.ext === 'js' && (
          <button className="link-btn" onClick={onOpenLog}>
            日志
          </button>
        )}
        {item.type === 'remote' && (
          <button className="link-btn" disabled={busy} onClick={onUpdate}>
            {busy ? '更新中…' : '更新'}
          </button>
        )}
        <button className="link-btn" onClick={onOpenLocation}>
          位置
        </button>
        <button className="link-btn danger" onClick={onDelete}>
          删除
        </button>
      </div>
    </div>
  )
}

/** 编辑信息二级视图：顶部返回按钮 + 名称 / URL / 全局开关。 */
const EditInfoView: React.FC<{
  item: IOverrideItem
  onBack: () => void
  onSave: (item: IOverrideItem) => void
}> = ({ item, onBack, onSave }) => {
  const [values, setValues] = useState<IOverrideItem>(item)

  useEffect(() => {
    setValues(item)
  }, [item])

  return (
    <>
      <div className="override-edit-back">
        <button className="back" onClick={onBack}>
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
          覆写
        </button>
      </div>

      <Group title="编辑信息">
        <TextField
          label="名称"
          value={values.name}
          onCommit={(v) => setValues({ ...values, name: v })}
        />
        {values.type === 'remote' && (
          <TextField
            label="地址"
            value={values.url ?? ''}
            onCommit={(v) => setValues({ ...values, url: v })}
          />
        )}
        <Cell
          title="全局启用"
          right={
            <Switch
              on={Boolean(values.global)}
              onToggle={() => setValues({ ...values, global: !values.global })}
            />
          }
        />
      </Group>
      <button className="override-save" onClick={() => onSave(values)}>
        保存
      </button>
    </>
  )
}

export default OverridesPage
