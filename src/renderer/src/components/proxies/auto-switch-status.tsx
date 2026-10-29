/* eslint-disable react/prop-types */
import { Button } from '@heroui/react'
import { useTranslation } from 'react-i18next'
import { MdOutlineSpeed } from 'react-icons/md'

interface AutoSwitchStatusProps {
  state?: IProxyAutoSwitchState
  enabled?: boolean
  onOpenSettings: () => void
  onRunCheck: () => void
  isChecking?: boolean
}

function formatDelay(state?: IProxyAutoSwitchState): string | undefined {
  const currentProxy = state?.currentProxy
  if (!currentProxy) return undefined
  const entry = state?.lastDelays[currentProxy]
  if (!entry) return undefined
  return entry.alive ? `${entry.delay}ms` : 'Timeout'
}

function hasMultipleGroups(state?: IProxyAutoSwitchState): boolean {
  return (state?.groupStates?.length ?? 0) > 1
}

function recoveryActionKey(action: ProxyAutoSwitchRecoveryAction): string {
  return `proxies.autoSwitch.recovery.${action}`
}

const AutoSwitchStatus: React.FC<AutoSwitchStatusProps> = (props) => {
  const { state, enabled, onOpenSettings, onRunCheck, isChecking = false } = props
  const { t } = useTranslation()
  const delay = formatDelay(state)
  const running = enabled && state?.running && !state.paused
  const paused = enabled && state?.paused

  return (
    <div className="auto-switch-bar">
      <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-3 gap-y-1">
        {/* 状态文字本身就是设置入口：这行字是用户唯一关心的「现在是什么状态」，
            想改配置的动机也来自它。右侧再放一个「自动切换」按钮只是重复。 */}
        <button
          type="button"
          title={t('proxies.autoSwitch.title')}
          onClick={onOpenSettings}
          className={`auto-switch-status-dot app-nodrag ${running ? 'auto-switch-status-dot--running' : paused ? 'auto-switch-status-dot--paused' : ''}`}
        >
          {running
            ? t('proxies.autoSwitch.running')
            : paused
              ? t('proxies.autoSwitch.paused')
              : t('proxies.autoSwitch.disabled')}
        </button>
        {hasMultipleGroups(state) ? (
          <>
            {state?.groupStates?.map((gs) => (
              <span key={gs.group} className="max-w-48 truncate text-tiny text-foreground/50">
                [{gs.group}] {gs.currentProxy ?? '-'}
                {gs.lastDelay ? ` (${gs.lastDelay})` : ''}
                {gs.lastError ? ` ⚠ ${gs.lastError}` : ''}
              </span>
            ))}
          </>
        ) : (
          <>
            {state?.currentGroup ? (
              <span className="text-tiny text-foreground/50">
                {t('proxies.autoSwitch.group')}: {state.currentGroup}
              </span>
            ) : null}
            {state?.currentProxy ? (
              <span className="max-w-48 truncate text-tiny text-foreground/50">
                {t('proxies.autoSwitch.current')}: {state.currentProxy}
              </span>
            ) : null}
            {state?.currentRegion ? (
              <span className="text-tiny text-foreground/50">
                {t('proxies.autoSwitch.region')}: {state.currentRegion}
              </span>
            ) : null}
            {delay ? (
              <span className="text-tiny text-foreground/50">
                {t('proxies.autoSwitch.lastDelay')}: {delay}
              </span>
            ) : null}
          </>
        )}
        {state?.excludedProxies?.length ? (
          <span className="text-tiny text-foreground/50">
            {t('proxies.autoSwitch.excluded')}: {state.excludedProxies.length}
          </span>
        ) : null}
        {state?.lastRecoveryAction ? (
          <span className="text-tiny text-foreground/50">
            {t('proxies.autoSwitch.lastRecovery')}: {t(recoveryActionKey(state.lastRecoveryAction))}
          </span>
        ) : null}
        {state?.lastError ? (
          <span className="text-tiny text-warning">{state.lastError}</span>
        ) : null}
      </div>
      {/* 立即检测原先是实心主色胶囊，是整页最亮的元素——而它只是个诊断动作。
          降级成图标按钮；设置入口合并到左侧那行状态文字上，不再重复出现
          两个「自动切换」。 */}
      <div className="flex shrink-0 items-center">
        <Button
          size="sm"
          isIconOnly
          variant="light"
          className="app-nodrag h-6 w-6 min-w-0"
          title={t('proxies.autoSwitch.runNow')}
          isLoading={isChecking || state?.checkingActive || state?.checkingStandby}
          onPress={onRunCheck}
        >
          <MdOutlineSpeed className="text-medium text-foreground-400" />
        </Button>
      </div>
    </div>
  )
}

export default AutoSwitchStatus
