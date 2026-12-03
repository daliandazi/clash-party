import React, { useEffect } from 'react'
import { on as ipcOn, removeListener as ipcRemoveListener } from '@renderer/utils/bridge'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'

/**
 * 托盘弹窗（T1 骨架）：先验证窗口位置、失焦收起和原生玻璃，完整界面在后续任务实现。
 */
const PopoverApp: React.FC = () => {
  const { controledMihomoConfig } = useControledMihomoConfig()
  const mode = controledMihomoConfig?.mode ?? 'rule'

  // 弹窗隐藏时暂停所有动画
  useEffect(() => {
    const handler = (_e: unknown, visible: unknown): void => {
      document.documentElement.classList.toggle('paused', visible === false)
    }
    ipcOn('popoverVisibility', handler)
    return () => ipcRemoveListener('popoverVisibility', handler)
  }, [])

  return (
    <div className="pv-root">
      <div className="pv-placeholder">
        <div className="pv-title">Clash Party</div>
        <div className="pv-sub">
          {{ rule: '规则', global: '全局', direct: '直连' }[mode] ?? mode}模式
        </div>
        <div className="pv-note">托盘弹窗骨架 · 界面开发中</div>
      </div>
    </div>
  )
}

export default PopoverApp
