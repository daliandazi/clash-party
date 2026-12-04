/**
 * TUN（虚拟网卡）开关：首页和设置页共用，与侧栏 TUN 开关同一流程。
 * 开启前先确认内核权限（macOS 自动申请授权，Windows 提示以管理员重启），
 * 没权限时开 TUN 内核会启动失败。
 */
import { useCallback, useState } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { useControledMihomoConfig } from '@renderer/hooks/use-controled-mihomo-config'
import {
  checkAutoRun,
  checkMihomoCorePermissions,
  enableAutoRun,
  restartAsAdmin,
  showErrorDialog,
  showTunPermissionDialog,
  updateTrayIconImmediate
} from '@renderer/utils/ipc'
import { invoke as ipcInvoke, send as ipcSend } from '@renderer/utils/bridge'
import { platform } from '@renderer/utils/init'

export function usePopoverTun(): {
  tunEnabled: boolean
  busy: boolean
  toggleTun: () => Promise<void>
} {
  const { appConfig } = useAppConfig()
  const { controledMihomoConfig, patchControledMihomoConfig } = useControledMihomoConfig()
  const sysProxyEnabled = appConfig?.sysProxy?.enable ?? false
  const tunEnabled = controledMihomoConfig?.tun?.enable ?? false
  const [busy, setBusy] = useState(false)

  const toggleTun = useCallback(async () => {
    if (busy) return
    const enable = !tunEnabled
    setBusy(true)
    updateTrayIconImmediate(sysProxyEnabled, enable)
    try {
      if (enable) {
        const hasPermissions = await checkMihomoCorePermissions().catch(() => true)
        if (!hasPermissions) {
          if (platform === 'win32') {
            if (await showTunPermissionDialog()) await restartAsAdmin()
            updateTrayIconImmediate(sysProxyEnabled, false)
            return
          }
          try {
            await ipcInvoke('requestTunPermissions')
          } catch (e) {
            await showErrorDialog('虚拟网卡授权失败', String(e))
            updateTrayIconImmediate(sysProxyEnabled, false)
            return
          }
        }
        await patchControledMihomoConfig({ tun: { enable }, dns: { enable: true } })
        if (await checkAutoRun().catch(() => false)) await enableAutoRun()
      } else {
        await patchControledMihomoConfig({ tun: { enable } })
      }
      ipcSend('updateFloatingWindow')
      ipcSend('updateTrayMenu')
    } catch (e) {
      console.error('[popover] tun failed', e)
      updateTrayIconImmediate(sysProxyEnabled, tunEnabled)
    } finally {
      setBusy(false)
    }
  }, [busy, tunEnabled, sysProxyEnabled, patchControledMihomoConfig])

  return { tunEnabled, busy, toggleTun }
}
