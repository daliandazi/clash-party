import { mihomoUnfixedProxy } from '@renderer/utils/ipc'
import React, { useMemo, useState, useCallback } from 'react'
import { FaMapPin } from 'react-icons/fa6'
import { useTranslation } from 'react-i18next'
import { KeyedMutator } from 'swr'

interface Props {
  mutateProxies: KeyedMutator<IMihomoMixedGroup[]>
  onProxyDelay: (proxy: IMihomoProxy | IMihomoGroup, url?: string) => Promise<IMihomoDelay>
  proxyDisplayMode: 'simple' | 'full'
  proxy: IMihomoProxy | IMihomoGroup
  group: IMihomoMixedGroup
  onSelect: (group: string, proxy: string) => void
  selected: boolean
  isGroupTesting?: boolean
}

function delayColor(delay: number): 'primary' | 'success' | 'warning' | 'danger' {
  if (delay === -1) return 'primary'
  if (delay === 0) return 'danger'
  if (delay < 500) return 'success'
  if (delay < 1500) return 'warning'
  return 'danger'
}

const ProxyItemBase: React.FC<Props> = (props) => {
  const { t } = useTranslation()
  const {
    mutateProxies,
    proxyDisplayMode,
    group,
    proxy,
    selected,
    onSelect,
    onProxyDelay,
    isGroupTesting = false
  } = props

  const delay = useMemo(() => {
    if (proxy.history.length > 0) {
      return proxy.history[proxy.history.length - 1].delay
    }
    return -1
  }, [proxy.history])

  const [loading, setLoading] = useState(false)

  const isLoading = loading || isGroupTesting

  const delayText = useMemo(() => {
    if (delay === -1) return t('proxies.delay.test')
    if (delay === 0) return t('proxies.delay.timeout')
    return delay.toString()
  }, [delay, t])

  const onDelay = useCallback((): void => {
    setLoading(true)
    onProxyDelay(proxy, group.testUrl).finally(() => {
      mutateProxies()
      setLoading(false)
    })
  }, [proxy, group.testUrl, onProxyDelay, mutateProxies])

  const fixed = useMemo(() => group.fixed && group.fixed === proxy.name, [group.fixed, proxy.name])

  return (
    <div
      role="button"
      tabIndex={0}
      onClick={() => onSelect(group.name, proxy.name)}
      onKeyDown={(e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault()
          onSelect(group.name, proxy.name)
        }
      }}
      className={`proxy-node-item ${proxyDisplayMode === 'full' ? 'proxy-node-item--full' : ''} ${
        fixed ? 'proxy-node-item--fixed' : selected ? 'proxy-node-item--selected' : ''
      }`}
    >
      {/* 第一行：名字（左） + pin图标 + 延迟按钮（右），所有模式都有 */}
      <div className="flex items-start gap-1 min-w-0 w-full">
        <span
          title={proxy.name}
          className="flag-emoji flex-1 min-w-0 line-clamp-2 text-xs leading-snug break-all"
        >
          {proxy.name}
        </span>
        {fixed && (
          <button
            title={t('proxies.unpin')}
            onClick={async (e) => {
              e.stopPropagation()
              await mihomoUnfixedProxy(group.name)
              mutateProxies()
            }}
            className="shrink-0 text-warning opacity-70 hover:opacity-100 p-0 leading-none"
          >
            <FaMapPin className="text-[0.625rem]" />
          </button>
        )}
        <button
          title={proxy.type}
          onClick={(e) => {
            e.stopPropagation()
            onDelay()
          }}
          disabled={isLoading}
          className={`proxy-delay proxy-delay--${delayColor(delay)} shrink-0`}
        >
          {isLoading ? '…' : delayText}
        </button>
      </div>
      {/* 第二行：协议 tags，仅 full 模式显示，不换行 */}
      {proxyDisplayMode === 'full' && (
        <div className="flex items-center gap-0.5 mt-0.5 overflow-hidden">
          <span className="proxy-tag shrink-0">{proxy.type}</span>
          {(['tfo', 'udp', 'xudp', 'mptcp', 'smux'] as const).map(
            (protocol) =>
              proxy[protocol as keyof IMihomoProxy] && (
                <span key={protocol} className="proxy-tag shrink-0">
                  {protocol}
                </span>
              )
          )}
        </div>
      )}
    </div>
  )
}

const ProxyItem = React.memo(ProxyItemBase, (prevProps, nextProps) => {
  // 必要时重新渲染
  return (
    prevProps.proxy.name === nextProps.proxy.name &&
    prevProps.proxy.history === nextProps.proxy.history &&
    prevProps.selected === nextProps.selected &&
    prevProps.proxyDisplayMode === nextProps.proxyDisplayMode &&
    prevProps.group.fixed === nextProps.group.fixed &&
    prevProps.isGroupTesting === nextProps.isGroupTesting
  )
})

ProxyItem.displayName = 'ProxyItem'

export default ProxyItem
