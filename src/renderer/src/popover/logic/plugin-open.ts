/**
 * 弹窗里的 .cpx 文件打开订阅：复用 utils/plugin-file-open.ts 的单例 pending 队列，
 * 不复制监听逻辑，避免和主窗口抢事件。主代理在弹窗内调用 usePluginFileOpen(onOpen)，
 * 一旦系统用「双击 .cpx」拉起 App，后端通过 openPluginFile 事件下发文件后，这里触发回调。
 */
import { useEffect, useRef } from 'react'
import {
  hasPendingPluginFile,
  subscribePluginFile,
  takePendingPluginFile
} from '@renderer/utils/plugin-file-open'

export interface PluginFileOpenResult {
  name: string
  fileBytesB64: string
}

/**
 * 订阅 .cpx 文件打开事件。
 * 挂载时先消费一次可能已在队列里的 pending 文件（App 启动即双击文件），
 * 之后每次收到 openPluginFile 事件就取出文件并回调 onOpen。
 */
export function usePluginFileOpen(onOpen: (file: PluginFileOpenResult) => void): void {
  const onOpenRef = useRef(onOpen)
  onOpenRef.current = onOpen

  useEffect(() => {
    const drain = (): void => {
      const payload = takePendingPluginFile()
      if (payload) {
        onOpenRef.current({ name: payload.name, fileBytesB64: payload.fileBytesB64 })
      }
    }

    // 组件挂载时消费启动阶段已排队的文件（和旧 App.tsx 的 hasPendingPluginFile 一致）
    if (hasPendingPluginFile()) drain()
    return subscribePluginFile(drain)
  }, [])
}
