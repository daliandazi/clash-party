/**
 * 备份与同步子页面：WebDAV 备份 / 本地备份 / Gist 同步。
 * 对应旧主窗口的 webdav-config、webdav-restore-modal、local-backup-config
 * 以及 mihomo-config 里的 Gist 同步段落。这里直接写中文，不使用 HeroUI 与 react-i18next。
 */
import React, { useCallback, useState } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import {
  exportGistAgeSecretKey,
  exportLocalBackup,
  generateGistAgeKeyPair,
  getGistUrl,
  importLocalBackup,
  listWebdavBackups,
  patchAppConfig as patchAppConfigIpc,
  reinitWebdavBackupScheduler,
  relaunchApp,
  restartCore,
  webdavBackup,
  webdavDelete,
  webdavRestore
} from '@renderer/utils/ipc'
import { send as ipcSend } from '@renderer/utils/bridge'
import { isValidCron } from 'cron-validator'
import { SubPage } from '../nav'
import { Cell, Group, NumberField, Switch, TextField } from '../components/ui'
import { usePopoverToast } from '../components/toast'

/** Age 接收方公钥输入：加密关闭时禁用，和旧设置页行为一致。 */
const RecipientField: React.FC<{
  value: string
  disabled: boolean
  onCommit: (v: string) => void
}> = ({ value, disabled, onCommit }) => {
  const [draft, setDraft] = React.useState(value)
  React.useEffect(() => setDraft(value), [value])
  return (
    <label className="field" style={disabled ? { opacity: 0.4 } : undefined}>
      <span className="lb">Age 接收方公钥</span>
      <input
        className="txt"
        value={draft}
        placeholder="age1..."
        spellCheck={false}
        disabled={disabled}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => {
          if (!disabled && draft !== value) onCommit(draft)
        }}
        onKeyDown={(e) => {
          if (e.key === 'Enter') (e.target as HTMLInputElement).blur()
        }}
      />
    </label>
  )
}

const BackupPage: React.FC = () => {
  const { appConfig, mutateAppConfig } = useAppConfig()
  const showToast = usePopoverToast()

  // WebDAV 配置（缺省值对齐旧设置页）
  const webdavUrl = appConfig?.webdavUrl ?? ''
  const webdavDir = appConfig?.webdavDir ?? 'clash-party'
  const webdavUsername = appConfig?.webdavUsername ?? ''
  const webdavPassword = appConfig?.webdavPassword ?? ''
  const webdavMaxBackups = appConfig?.webdavMaxBackups ?? 0
  const webdavBackupCron = appConfig?.webdavBackupCron ?? ''
  const webdavIgnoreCert = appConfig?.webdavIgnoreCert ?? false

  // Gist 配置
  const githubToken = appConfig?.githubToken ?? ''
  const gistAgeEncrypt = appConfig?.gistAgeEncrypt ?? false
  const gistAgeRecipient = appConfig?.gistAgeRecipient ?? ''
  const gistAgeSecretKey = appConfig?.gistAgeSecretKey ?? ''

  const [backuping, setBackuping] = useState(false)
  const [restoreListOpen, setRestoreListOpen] = useState(false)
  const [restoringList, setRestoringList] = useState(false)
  const [restoringName, setRestoringName] = useState<string | null>(null)
  const [filenames, setFilenames] = useState<string[]>([])
  const [importing, setImporting] = useState(false)
  const [exporting, setExporting] = useState(false)
  const [generatingKey, setGeneratingKey] = useState(false)
  const [exportingKey, setExportingKey] = useState(false)

  // 统一写 appConfig：失败提示，成功后刷新 SWR 缓存
  const patchAppConfig = useCallback(
    async (patch: Partial<IAppConfig>): Promise<void> => {
      try {
        await patchAppConfigIpc(patch)
      } catch (e) {
        showToast('设置失败：' + String(e))
      } finally {
        mutateAppConfig()
      }
    },
    [mutateAppConfig, showToast]
  )

  const commitWebdav = useCallback(
    (patch: Partial<IAppConfig>): void => {
      void patchAppConfig(patch)
    },
    [patchAppConfig]
  )

  // 定时备份 cron：空值表示关闭；校验通过后写配置并立即重建调度器
  const commitWebdavCron = useCallback(
    async (cron: string): Promise<void> => {
      if (cron && !isValidCron(cron)) {
        showToast('Cron 表达式无效')
        return
      }
      try {
        await patchAppConfigIpc({ webdavBackupCron: cron })
        await reinitWebdavBackupScheduler()
        showToast('已保存')
      } catch (e) {
        showToast('设置失败：' + String(e))
      } finally {
        mutateAppConfig()
      }
    },
    [mutateAppConfig, showToast]
  )

  const toggleIgnoreCert = useCallback(() => {
    void patchAppConfig({ webdavIgnoreCert: !webdavIgnoreCert })
  }, [webdavIgnoreCert, patchAppConfig])

  const handleBackup = useCallback(async (): Promise<void> => {
    setBackuping(true)
    try {
      await webdavBackup()
      showToast('备份完成')
    } catch (e) {
      showToast('备份失败：' + String(e))
    } finally {
      setBackuping(false)
    }
  }, [showToast])

  const handleOpenRestoreList = useCallback(async (): Promise<void> => {
    setRestoreListOpen(true)
    setRestoringList(true)
    try {
      const names = await listWebdavBackups()
      setFilenames([...names].sort().reverse())
    } catch (e) {
      showToast('获取备份列表失败：' + String(e))
    } finally {
      setRestoringList(false)
    }
  }, [showToast])

  const handleRestore = useCallback(
    async (filename: string): Promise<void> => {
      if (!window.confirm(`确定要从 WebDAV 恢复「${filename}」吗？当前配置将被覆盖。`)) return
      setRestoringName(filename)
      try {
        await webdavRestore(filename)
        await relaunchApp()
      } catch (e) {
        showToast('恢复失败：' + String(e))
        setRestoringName(null)
      }
    },
    [showToast]
  )

  const handleDelete = useCallback(
    async (filename: string): Promise<void> => {
      try {
        await webdavDelete(filename)
        setFilenames((prev) => prev.filter((name) => name !== filename))
      } catch (e) {
        showToast('删除失败：' + String(e))
      }
    },
    [showToast]
  )

  const handleExport = useCallback(async (): Promise<void> => {
    setExporting(true)
    try {
      const success = await exportLocalBackup()
      if (success) showToast('导出成功')
    } catch (e) {
      showToast('导出失败：' + String(e))
    } finally {
      setExporting(false)
    }
  }, [showToast])

  const handleImport = useCallback(async (): Promise<void> => {
    if (!window.confirm('导入本地备份将会覆盖当前所有配置，确定要继续吗？')) return
    setImporting(true)
    try {
      const success = await importLocalBackup()
      if (success) {
        // 照旧代码：导入后广播配置更新并重启内核，让新配置立即生效
        ipcSend('updateAppConfig')
        ipcSend('updateTrayMenu')
        ipcSend('appConfigUpdated')
        ipcSend('controledMihomoConfigUpdated')
        ipcSend('profileConfigUpdated')
        try {
          await restartCore()
        } catch (error) {
          console.error('导入备份后重启内核失败：', error)
        }
        showToast('导入成功')
      }
    } catch (e) {
      showToast('导入失败：' + String(e))
    } finally {
      setImporting(false)
    }
  }, [showToast])

  const handleCopyGistUrl = useCallback(async (): Promise<void> => {
    try {
      const url = await getGistUrl()
      if (url !== '') {
        await navigator.clipboard.writeText(`${url}/raw/clash-party.yaml`)
        showToast('Gist URL 已复制')
      }
    } catch (e) {
      showToast('复制失败：' + String(e))
    }
  }, [showToast])

  const toggleGistAgeEncrypt = useCallback(() => {
    void patchAppConfig({ gistAgeEncrypt: !gistAgeEncrypt })
  }, [gistAgeEncrypt, patchAppConfig])

  const commitGistRecipient = useCallback(
    (recipient: string): void => {
      void patchAppConfig({ gistAgeRecipient: recipient })
    },
    [patchAppConfig]
  )

  const handleGenerateGistAgeKeyPair = useCallback(async (): Promise<void> => {
    if (
      gistAgeSecretKey &&
      !window.confirm(
        '生成新的 Gist Age 密钥对会替换已保存的私钥。如仍需当前私钥，请先导出。继续？'
      )
    )
      return
    setGeneratingKey(true)
    try {
      const { secretKey, recipient } = await generateGistAgeKeyPair()
      await patchAppConfig({
        gistAgeEncrypt: true,
        gistAgeRecipient: recipient,
        gistAgeSecretKey: secretKey
      })
      showToast('密钥对已生成')
    } catch (e) {
      showToast('生成失败：' + String(e))
    } finally {
      setGeneratingKey(false)
    }
  }, [gistAgeSecretKey, patchAppConfig, showToast])

  const handleExportGistAgeSecretKey = useCallback(async (): Promise<void> => {
    if (!gistAgeSecretKey) {
      showToast('请先生成私钥')
      return
    }
    setExportingKey(true)
    try {
      const exported = await exportGistAgeSecretKey()
      if (exported) showToast('私钥已导出')
    } catch (e) {
      showToast('导出失败：' + String(e))
    } finally {
      setExportingKey(false)
    }
  }, [gistAgeSecretKey, showToast])

  const handleCopyGistAgeSecretKey = useCallback(async (): Promise<void> => {
    if (!gistAgeSecretKey) {
      showToast('请先生成私钥')
      return
    }
    await navigator.clipboard.writeText(gistAgeSecretKey)
    showToast('私钥已复制')
  }, [gistAgeSecretKey, showToast])

  return (
    <SubPage title="备份与同步">
      <Group title="WebDAV 备份">
        <TextField
          label="地址"
          value={webdavUrl}
          placeholder="https://dav.example.com"
          onCommit={(v) => commitWebdav({ webdavUrl: v })}
        />
        <TextField
          label="目录"
          value={webdavDir}
          placeholder="clash-party"
          onCommit={(v) => commitWebdav({ webdavDir: v })}
        />
        <TextField
          label="用户名"
          value={webdavUsername}
          onCommit={(v) => commitWebdav({ webdavUsername: v })}
        />
        <TextField
          label="密码"
          value={webdavPassword}
          secret
          onCommit={(v) => commitWebdav({ webdavPassword: v })}
        />
        <NumberField
          label="最多保留份数"
          value={webdavMaxBackups}
          unit="份"
          min={0}
          onCommit={(v) => commitWebdav({ webdavMaxBackups: v })}
        />
        <Cell
          title="忽略证书验证"
          right={<Switch on={webdavIgnoreCert} onToggle={toggleIgnoreCert} />}
        />
        <TextField
          label="定时备份"
          value={webdavBackupCron}
          placeholder="0 3 * * *"
          onCommit={(v) => void commitWebdavCron(v)}
        />
      </Group>
      <div className="group-foot">最多保留份数为 0 表示不限制；定时备份使用 Cron 表达式。</div>

      <Group title="WebDAV 操作">
        <Cell
          title="立即备份"
          value={backuping ? '备份中…' : undefined}
          onClick={() => void handleBackup()}
        />
        <Cell
          title="从 WebDAV 恢复"
          value={restoreListOpen ? (restoringList ? '读取中…' : undefined) : undefined}
          onClick={() => void handleOpenRestoreList()}
        />
      </Group>

      {restoreListOpen && (
        <Group title="WebDAV 备份列表">
          {filenames.length === 0 ? (
            <div className="empty">{restoringList ? '读取中…' : '还没有备份'}</div>
          ) : (
            filenames.map((filename) => (
              <div key={filename} className="cell static">
                <span className="t">{filename}</span>
                <button
                  className="link-btn"
                  disabled={restoringName !== null}
                  onClick={() => void handleRestore(filename)}
                >
                  {restoringName === filename ? '恢复中…' : '恢复'}
                </button>
                <button
                  className="link-btn danger"
                  disabled={restoringName !== null}
                  onClick={() => void handleDelete(filename)}
                >
                  ✕
                </button>
              </div>
            ))
          )}
        </Group>
      )}

      <Group title="本地备份">
        <Cell
          title="导出本地备份"
          value={exporting ? '导出中…' : undefined}
          onClick={() => void handleExport()}
        />
        <Cell
          title="导入本地备份"
          value={importing ? '导入中…' : undefined}
          onClick={() => void handleImport()}
        />
      </Group>

      <Group
        title="Gist 同步"
        footer="把运行时配置同步到 Gist；开启 Age 加密后，客户端需要导出的私钥解密。"
      >
        <TextField
          label="GitHub Token"
          value={githubToken}
          secret
          onCommit={(v) => void patchAppConfig({ githubToken: v })}
        />
        <Cell title="复制 Gist URL" onClick={() => void handleCopyGistUrl()} />
        <Cell
          title="Age 加密"
          right={<Switch on={gistAgeEncrypt} onToggle={toggleGistAgeEncrypt} />}
        />
        <RecipientField
          value={gistAgeRecipient}
          disabled={!gistAgeEncrypt}
          onCommit={commitGistRecipient}
        />
        <Cell
          title="生成密钥对"
          value={generatingKey ? '生成中…' : undefined}
          onClick={() => void handleGenerateGistAgeKeyPair()}
        />
        <Cell
          title="导出私钥"
          value={exportingKey ? '导出中…' : undefined}
          onClick={() => void handleExportGistAgeSecretKey()}
        />
        <Cell title="复制私钥" onClick={() => void handleCopyGistAgeSecretKey()} />
      </Group>
    </SubPage>
  )
}

export default BackupPage
