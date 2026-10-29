import { Button, Tooltip } from '@heroui/react'
import { toast } from '@renderer/components/base/toast'
import { calcTraffic } from '@renderer/utils/calc'
import { mihomoVersion, restartCore } from '@renderer/utils/ipc'
import React, { useEffect, useState } from 'react'
import { IoMdRefresh } from 'react-icons/io'
import { useSortable } from '@dnd-kit/sortable'
import { CSS } from '@dnd-kit/utilities'
import { useLocation, useNavigate } from 'react-router-dom'
import PubSub from 'pubsub-js'
import useSWR from 'swr'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { LuCpu } from 'react-icons/lu'
import { useTranslation } from 'react-i18next'
import { on as ipcOn, removeListener as ipcRemoveListener } from '../../utils/bridge'

interface Props {
  iconOnly?: boolean
}

const MihomoCoreCard: React.FC<Props> = (props) => {
  const { appConfig } = useAppConfig()
  const { iconOnly } = props
  const { mihomoCoreCardStatus = 'col-span-2', disableAnimations = false } = appConfig || {}
  const { data: version, mutate } = useSWR('mihomoVersion', mihomoVersion)
  const location = useLocation()
  const navigate = useNavigate()
  const match = location.pathname.includes('/mihomo')
  const {
    attributes,
    listeners,
    setNodeRef,
    transform: tf,
    transition,
    isDragging
  } = useSortable({
    id: 'mihomo'
  })
  const transform = tf ? { x: tf.x, y: tf.y, scaleX: 1, scaleY: 1 } : null
  const [mem, setMem] = useState(0)
  const [restarting, setRestarting] = useState(false)
  const { t } = useTranslation()

  useEffect(() => {
    const token = PubSub.subscribe('mihomo-core-changed', () => {
      mutate()
    })
    const onMemory = (_e: unknown, ...args: unknown[]): void => {
      const info = args[0] as IMihomoMemoryInfo
      setMem(info.inuse)
    }
    ipcOn('mihomoMemory', onMemory)
    return (): void => {
      PubSub.unsubscribe(token)
      ipcRemoveListener('mihomoMemory', onMemory)
    }
  }, [mutate])

  if (iconOnly) {
    return (
      <div className={`${mihomoCoreCardStatus} flex justify-center`}>
        <Tooltip content={t('sider.cards.core')} placement="right">
          <Button
            size="sm"
            isIconOnly
            color={match ? 'primary' : 'default'}
            variant={match ? 'solid' : 'light'}
            onPress={() => {
              navigate('/mihomo')
            }}
          >
            <LuCpu className="text-large" />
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
      <LuCpu className="sider-icon" />
      <div className="sider-label-stack">
        <div className="primary">{t('sider.cards.core')}</div>
        <div className="secondary">
          {version?.version ?? '-'} · {calcTraffic(mem)}
        </div>
      </div>
      <div
        className="sider-item-actions app-nodrag"
        onClick={(e) => e.stopPropagation()}
        onPointerDown={(e) => e.stopPropagation()}
      >
        <Button
          isIconOnly
          size="sm"
          variant="light"
          color="default"
          title={t('mihomo.restart')}
          disabled={restarting}
          onPress={async () => {
            setRestarting(true)
            try {
              await restartCore()
            } catch (e) {
              toast.error(String(e))
            } finally {
              mutate()
              setRestarting(false)
            }
          }}
        >
          {/* 不再叠 text-foreground/70：容器 .sider-item-actions 已经统一管压暗，
              两层透明度相乘会让图标在未悬停时几乎消失 */}
          <IoMdRefresh className={`text-medium ${restarting ? 'animate-spin' : ''}`} />
        </Button>
      </div>
    </div>
  )
}

export default MihomoCoreCard
