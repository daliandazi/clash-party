import { Button, Tooltip } from '@heroui/react'
import { toast } from '@renderer/components/base/toast'
import BorderSwitch from '@renderer/components/base/border-switch'
import { LuServer } from 'react-icons/lu'
import { useLocation, useNavigate } from 'react-router-dom'
import { mihomoHotReloadConfig } from '@renderer/utils/ipc'
import { useSortable } from '@dnd-kit/sortable'
import { CSS } from '@dnd-kit/utilities'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import React from 'react'
import { useTranslation } from 'react-i18next'
import { DEFAULT_CONTROL_DNS } from '../../../../shared/appConfig'

interface Props {
  iconOnly?: boolean
}
const DNSCard: React.FC<Props> = (props) => {
  const { t } = useTranslation()
  const { appConfig, patchAppConfig } = useAppConfig()
  const { iconOnly } = props
  const {
    dnsCardStatus = 'col-span-1',
    controlDns = DEFAULT_CONTROL_DNS,
    disableAnimations = false
  } = appConfig || {}
  const location = useLocation()
  const navigate = useNavigate()
  const match = location.pathname.includes('/dns')
  const {
    attributes,
    listeners,
    setNodeRef,
    transform: tf,
    transition,
    isDragging
  } = useSortable({
    id: 'dns'
  })
  const transform = tf ? { x: tf.x, y: tf.y, scaleX: 1, scaleY: 1 } : null
  const onChange = async (controlDns: boolean): Promise<void> => {
    try {
      await patchAppConfig({ controlDns })
      await mihomoHotReloadConfig()
    } catch (e) {
      toast.error(String(e))
    }
  }

  if (iconOnly) {
    return (
      <div className={`${dnsCardStatus} flex justify-center`}>
        <Tooltip content={t('sider.cards.dns')} placement="right">
          <Button
            size="sm"
            isIconOnly
            color={match ? 'primary' : 'default'}
            variant={match ? 'solid' : 'light'}
            onPress={() => {
              navigate('/dns')
            }}
          >
            <LuServer className="text-large" />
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
      <LuServer className="sider-icon" />
      <span className="sider-label">{t('sider.cards.dns')}</span>
      <div
        className="app-nodrag shrink-0"
        onClick={(e) => e.stopPropagation()}
        onPointerDown={(e) => e.stopPropagation()}
      >
        <BorderSwitch isSelected={controlDns} onValueChange={onChange} />
      </div>
    </div>
  )
}

export default DNSCard
