import React, { memo, useCallback, useEffect, useRef, useState } from 'react'
import { on as ipcOn, removeListener as ipcRemoveListener } from '@renderer/utils/bridge'
import { formatSpeed } from '../logic/format'

/**
 * 上行/下行速率文本：单独订阅 mihomoTraffic（约 1/s），
 * 重渲染只发生在这个小组件里，不影响节点列表。
 */
const TrafficText: React.FC = () => {
  const [speed, setSpeed] = useState<{ up: number; down: number }>({ up: 0, down: 0 })
  const visibleRef = useRef(true)

  const handle = useCallback((_e: unknown, info: IMihomoTrafficInfo) => {
    if (!visibleRef.current) return
    setSpeed({ up: info.up, down: info.down })
  }, [])

  useEffect(() => {
    ipcOn('mihomoTraffic', handle)
    return () => ipcRemoveListener('mihomoTraffic', handle)
  }, [handle])

  useEffect(() => {
    const onVis = (): void => {
      visibleRef.current = !document.hidden
    }
    const onPopoverVis = (_e: unknown, visible: unknown): void => {
      visibleRef.current = visible !== false && !document.hidden
    }
    document.addEventListener('visibilitychange', onVis)
    ipcOn('popoverVisibility', onPopoverVis)
    return () => {
      document.removeEventListener('visibilitychange', onVis)
      ipcRemoveListener('popoverVisibility', onPopoverVis)
    }
  }, [])

  return (
    <div className="mini">
      <span>
        ↑ <b>{formatSpeed(speed.up)}</b>
      </span>
      <span>
        ↓ <b>{formatSpeed(speed.down)}</b>
      </span>
    </div>
  )
}

export default memo(TrafficText)
