import { Button, Tooltip } from '@heroui/react'
import BorderSwitch from '@renderer/components/base/border-switch'
import { mihomoProxyProviders } from '@renderer/utils/ipc'
import { useLocation, useNavigate } from 'react-router-dom'
import { calcTraffic } from '@renderer/utils/calc'
import { useSortable } from '@dnd-kit/sortable'
import { CSS } from '@dnd-kit/utilities'
import React, { useMemo } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { MdOutlineDataUsage } from 'react-icons/md'
import { useTranslation } from 'react-i18next'
import useSWR from 'swr'
import { DEFAULT_ENABLE_TRAFFIC_LOGGER } from '../../../../shared/appConfig'

interface Props {
  iconOnly?: boolean
}

const UsageCard: React.FC<Props> = (props) => {
  const { iconOnly } = props
  const { t } = useTranslation()
  const { appConfig, patchAppConfig } = useAppConfig()
  const {
    usageCardStatus = 'col-span-1',
    disableAnimations = false,
    enableTrafficLogger = DEFAULT_ENABLE_TRAFFIC_LOGGER
  } = appConfig || {}
  const location = useLocation()
  const navigate = useNavigate()
  const match = location.pathname.includes('/traffic')

  const { data } = useSWR('mihomoProxyProviders', mihomoProxyProviders)

  const providers = useMemo(() => {
    if (!data?.providers) return []
    return Object.values(data.providers).filter(
      (p) => p.vehicleType !== 'Compatible' && p.subscriptionInfo && p.subscriptionInfo.Total > 0
    )
  }, [data])

  const {
    attributes,
    listeners,
    setNodeRef,
    transform: tf,
    transition,
    isDragging
  } = useSortable({ id: 'usage' })

  const transform = tf ? { x: tf.x, y: tf.y, scaleX: 1, scaleY: 1 } : null
  const loggerSwitch = (
    <div
      className="app-nodrag flex items-center"
      onClick={(e) => e.stopPropagation()}
      onPointerDown={(e) => e.stopPropagation()}
    >
      <Tooltip content={t('settings.enableTrafficLogger')} placement="top">
        <BorderSwitch
          aria-label={t('settings.enableTrafficLogger')}
          isSelected={enableTrafficLogger}
          onValueChange={(v) => patchAppConfig({ enableTrafficLogger: v })}
        />
      </Tooltip>
    </div>
  )

  if (iconOnly) {
    return (
      <div className={`${usageCardStatus} flex justify-center`}>
        <Tooltip content={t('sider.cards.traffic')} placement="right">
          <Button
            size="sm"
            isIconOnly
            color={match ? 'primary' : 'default'}
            variant={match ? 'solid' : 'light'}
            onPress={() => navigate('/traffic')}
          >
            <MdOutlineDataUsage className="text-large" />
          </Button>
        </Tooltip>
      </div>
    )
  }

  return (
    <div
      ref={setNodeRef}
      {...attributes}
      {...listeners}
      style={{
        position: 'relative',
        transform: CSS.Transform.toString(transform),
        transition,
        zIndex: isDragging ? 'calc(infinity)' : undefined
      }}
      className={`sider-item ${match ? 'sider-item--active' : ''} ${isDragging ? 'sider-item--dragging' : ''} ${disableAnimations ? 'sider-item--no-anim' : ''}`}
    >
      <MdOutlineDataUsage className="sider-icon" />
      <div className="sider-label-stack">
        <div className="primary">{t('sider.cards.traffic')}</div>
        {providers.length > 0 && (
          <div className="secondary">
            {providers
              .map((p) => {
                const { Upload = 0, Download = 0, Total = 0 } = p.subscriptionInfo ?? {}
                return `${calcTraffic(Upload + Download)}/${calcTraffic(Total)}`
              })
              .join(' · ')}
          </div>
        )}
      </div>
      <div
        className="app-nodrag shrink-0"
        onClick={(e) => e.stopPropagation()}
        onPointerDown={(e) => e.stopPropagation()}
      >
        {loggerSwitch}
      </div>
    </div>
  )
}

export default UsageCard
