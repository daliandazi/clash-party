/**
 * 配置读写失败的统一提示。旧版用 HeroUI toast + i18next，现在只剩托盘弹窗：
 * 通过全局事件交给弹窗的 PopoverToastProvider 显示（没有弹窗时退回 console）。
 */

/** 错误标题（原 i18next 的 common.error.* 中文文案）。 */
export const ERROR_TITLES: Record<string, string> = {
  'common.error.default': '错误',
  'common.error.updateAppConfigFailed': '更新应用配置失败',
  'common.error.updateCoreConfigFailed': '更新内核配置失败',
  'common.error.saveProfileConfigFailed': '保存配置失败',
  'common.error.addProfileFailed': '添加配置失败',
  'common.error.deleteProfileFailed': '删除配置失败',
  'common.error.updateProfileFailed': '更新配置失败',
  'common.error.switchProfileFailed': '切换配置失败',
  'common.error.saveOverrideConfigFailed': '保存覆写配置失败',
  'common.error.addOverrideFailed': '添加覆写失败',
  'common.error.deleteOverrideFailed': '删除覆写失败',
  'common.error.updateOverrideFailed': '更新覆写失败'
}

/** 把错误 key 或直接写的标题转成显示文字。 */
export function errorTitle(keyOrTitle?: string): string {
  if (!keyOrTitle) return ERROR_TITLES['common.error.default']
  return ERROR_TITLES[keyOrTitle] ?? keyOrTitle
}

/** 弹窗监听这个事件显示错误（见 popover/components/toast.tsx）。 */
export const ERROR_EVENT = 'popover:error'

export function formatError(error: unknown, title?: string): string {
  const message = error instanceof Error ? error.message : String(error)
  return `${errorTitle(title)}：${message}`
}

export function showErrorSync(error: unknown, title?: string): void {
  const text = formatError(error, title)
  console.error('[error]', text)
  if (typeof window !== 'undefined') {
    window.dispatchEvent(new CustomEvent(ERROR_EVENT, { detail: text }))
  }
}

export async function showError(error: unknown, title?: string): Promise<void> {
  showErrorSync(error, title)
}
