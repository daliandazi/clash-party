import React, { useCallback, useState } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { patchAppConfig as patchAppConfigIpc, registerShortcut } from '@renderer/utils/ipc'
import { send as ipcSend } from '@renderer/utils/bridge'
import { platform } from '@renderer/utils/init'
import { usePopoverToast } from '../components/toast'
import { Cell, Group } from '../components/ui'
import { SubPage } from '../nav'
import { keyEventToAccelerator } from '../logic/shortcut'
import './shortcuts.css'

/** 弹窗保留的快捷键项；悬浮窗 / 显示窗口 / 轻量模式三项随旧功能一起删除。 */
const SHORTCUT_ITEMS: { action: ShortcutAction; label: string }[] = [
  { action: 'triggerSysProxyShortcut', label: '切换系统代理' },
  { action: 'triggerTunShortcut', label: '切换虚拟网卡' },
  { action: 'ruleModeShortcut', label: '切换规则模式' },
  { action: 'globalModeShortcut', label: '切换全局模式' },
  { action: 'directModeShortcut', label: '切换直连模式' },
  { action: 'restartAppShortcut', label: '重启应用' },
  { action: 'copyEnvShortcut', label: '复制命令行命令' }
]

type ShortcutAction =
  | 'triggerSysProxyShortcut'
  | 'triggerTunShortcut'
  | 'ruleModeShortcut'
  | 'globalModeShortcut'
  | 'directModeShortcut'
  | 'restartAppShortcut'
  | 'copyEnvShortcut'

/** 当前正在录制快捷键的行；录制中会捕获下一次按键组合。 */
const ShortcutCell: React.FC<{
  action: ShortcutAction
  label: string
  value: string
  recording: boolean
  onStartRecording: (action: ShortcutAction) => void
  onRecorded: (action: ShortcutAction, next: string) => void
  onClear: (action: ShortcutAction) => void
  onCancel: () => void
}> = ({ action, label, value, recording, onStartRecording, onRecorded, onClear, onCancel }) => {
  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent): void => {
      if (e.key === 'Escape') {
        e.preventDefault()
        onCancel()
        return
      }
      // 录制中按 Backspace 直接清除，与旧设置页行为一致
      if (e.key === 'Backspace') {
        e.preventDefault()
        onClear(action)
        return
      }
      const next = keyEventToAccelerator(e, platform)
      // 空串表示未识别；这里统一忽略，等待下一次有效组合键
      if (next !== '') {
        e.preventDefault()
        onRecorded(action, next)
      }
    },
    [action, onCancel, onClear, onRecorded]
  )

  if (recording) {
    return (
      <button
        type="button"
        className="shortcut-rec"
        autoFocus
        onClick={(e) => e.stopPropagation()}
        onKeyDown={handleKeyDown}
      >
        <span className="shortcut-dot" />
        按下组合键
      </button>
    )
  }

  return (
    <Cell
      title={label}
      right={
        <>
          <span className="v">{value || '未设置'}</span>
          {value ? (
            <button
              className="link-btn danger"
              onClick={(e) => {
                e.stopPropagation()
                onClear(action)
              }}
            >
              清除
            </button>
          ) : null}
        </>
      }
      onClick={() => onStartRecording(action)}
    />
  )
}

const ShortcutsPage: React.FC = () => {
  const { appConfig, mutateAppConfig } = useAppConfig()
  const showToast = usePopoverToast()
  const [recordingAction, setRecordingAction] = useState<ShortcutAction | null>(null)

  const valueOf = useCallback(
    (action: ShortcutAction): string => (appConfig?.[action] as string | undefined) ?? '',
    [appConfig]
  )

  const startRecording = useCallback((action: ShortcutAction): void => {
    setRecordingAction(action)
  }, [])

  const cancelRecording = useCallback((): void => {
    setRecordingAction(null)
  }, [])

  const applyShortcut = useCallback(
    async (action: ShortcutAction, next: string): Promise<void> => {
      const oldShortcut = valueOf(action)
      if (next === oldShortcut) {
        setRecordingAction(null)
        return
      }
      try {
        const ok = await registerShortcut(oldShortcut, next, action)
        if (!ok) {
          showToast('快捷键注册失败')
          setRecordingAction(null)
          return
        }
        await patchAppConfigIpc({ [action]: next })
        ipcSend('updateTrayMenu')
        showToast('已保存')
      } catch (e) {
        showToast('快捷键注册失败：' + String(e))
      } finally {
        setRecordingAction(null)
        mutateAppConfig()
      }
    },
    [mutateAppConfig, showToast, valueOf]
  )

  const clearShortcut = useCallback(
    async (action: ShortcutAction): Promise<void> => {
      const oldShortcut = valueOf(action)
      try {
        await registerShortcut(oldShortcut, '', action)
        await patchAppConfigIpc({ [action]: '' })
        ipcSend('updateTrayMenu')
        showToast('已清除')
      } catch (e) {
        showToast('清除失败：' + String(e))
      } finally {
        mutateAppConfig()
      }
    },
    [mutateAppConfig, showToast, valueOf]
  )

  return (
    <SubPage title="快捷键">
      <Group footer="点击某一行后按下组合键，按 Esc 取消录制。">
        {SHORTCUT_ITEMS.map((item) => (
          <ShortcutCell
            key={item.action}
            action={item.action}
            label={item.label}
            value={valueOf(item.action)}
            recording={recordingAction === item.action}
            onStartRecording={startRecording}
            onRecorded={(action, next) => void applyShortcut(action, next)}
            onClear={(action) => void clearShortcut(action)}
            onCancel={cancelRecording}
          />
        ))}
      </Group>
    </SubPage>
  )
}

export default ShortcutsPage
