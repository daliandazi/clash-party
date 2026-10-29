import { Button, Progress, Tooltip } from '@heroui/react'
import { useProfileConfig } from '@renderer/hooks/use-profile-config'
import { useLocation, useNavigate } from 'react-router-dom'
import { calcTraffic, calcPercent } from '@renderer/utils/calc'
import { CgLoadbarDoc } from 'react-icons/cg'
import { IoMdRefresh } from 'react-icons/io'
import relativeTime from 'dayjs/plugin/relativeTime'
import { useSortable } from '@dnd-kit/sortable'
import { CSS } from '@dnd-kit/utilities'
import 'dayjs/locale/zh-cn'
import dayjs from '@renderer/utils/dayjs'
import React, { lazy, Suspense, useState } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { TiFolder } from 'react-icons/ti'
import { useTranslation } from 'react-i18next'

const ConfigViewer = lazy(() => import('./config-viewer'))

dayjs.extend(relativeTime)
dayjs.locale('zh-cn')

interface Props {
  iconOnly?: boolean
}

const ProfileCard: React.FC<Props> = (props) => {
  const { t } = useTranslation()
  const { appConfig } = useAppConfig()
  const { iconOnly } = props
  const { profileCardStatus = 'col-span-2', disableAnimations = false } = appConfig || {}
  const location = useLocation()
  const navigate = useNavigate()
  const match = location.pathname.includes('/profiles')
  const [updating, setUpdating] = useState(false)
  const [showRuntimeConfig, setShowRuntimeConfig] = useState(false)
  const { profileConfig, addProfileItem } = useProfileConfig()
  const { current, items } = profileConfig ?? {}
  const {
    attributes,
    listeners,
    setNodeRef,
    transform: tf,
    transition,
    isDragging
  } = useSortable({
    id: 'profile'
  })
  const transform = tf ? { x: tf.x, y: tf.y, scaleX: 1, scaleY: 1 } : null
  const info = items?.find((item) => item && item.id === current) ?? {
    id: 'default',
    type: 'local',
    name: t('sider.cards.emptyProfile')
  }

  const extra = info?.extra
  const trafficPercent = calcPercent(extra?.upload, extra?.download, extra?.total)

  if (iconOnly) {
    return (
      <div className={`${profileCardStatus} flex justify-center`}>
        <Tooltip content={t('sider.cards.profiles')} placement="right">
          <Button
            size="sm"
            isIconOnly
            color={match ? 'primary' : 'default'}
            variant={match ? 'solid' : 'light'}
            onPress={() => {
              navigate('/profiles')
            }}
          >
            <TiFolder className="text-large" />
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
      className={`${isDragging ? 'sider-item--dragging' : ''} ${disableAnimations ? 'sider-item--no-anim' : ''}`}
    >
      {showRuntimeConfig && (
        <Suspense fallback={null}>
          <ConfigViewer onClose={() => setShowRuntimeConfig(false)} />
        </Suspense>
      )}
      <div className={`sider-item ${match ? 'sider-item--active' : ''}`}>
        <TiFolder className="sider-icon" />
        <div className="sider-label-stack">
          <div className="primary">{info?.name}</div>
          {info.type === 'remote' && extra && (
            <div className="secondary">
              {calcTraffic((extra.upload ?? 0) + (extra.download ?? 0))}/
              {calcTraffic(extra.total ?? 0)}
            </div>
          )}
        </div>
        <div
          className="sider-item-actions app-nodrag"
          onClick={(e) => e.stopPropagation()}
          onPointerDown={(e) => e.stopPropagation()}
        >
          <Button
            isIconOnly
            size="sm"
            title={t('sider.cards.viewRuntimeConfig')}
            variant="light"
            color="default"
            onPress={() => setShowRuntimeConfig(true)}
          >
            <CgLoadbarDoc className="text-medium" />
          </Button>
          {info.type === 'remote' && (
            <Tooltip placement="top" delay={1000} content={dayjs(info.updated).fromNow()}>
              <Button
                isIconOnly
                size="sm"
                disabled={updating}
                variant="light"
                color="default"
                onPress={async () => {
                  setUpdating(true)
                  await addProfileItem(info)
                  setUpdating(false)
                }}
              >
                <IoMdRefresh className="text-medium" />
              </Button>
            </Tooltip>
          )}
        </div>
      </div>
      {/* 流量计量条。原先 indicator 用 bg-foreground，暗色下是 #F5F5F7——
          一条通栏白线，比行标题还亮，而它只是个辅助读数。而且它挂在
          .sider-item 外面，永远不在蓝色选中底上，原来那个 match 分支
          （bg-primary-foreground，白色）从来没有成立过。
          现在：有轨道的细计量条，默认中性灰，只在快用完时才变色。 */}
      {info.type === 'remote' && extra?.total ? (
        <Progress
          className="w-full px-2 pt-0.5 pb-1.5"
          aria-label={t('sider.cards.trafficUsage')}
          classNames={{
            track: 'h-[3px] bg-foreground/10',
            indicator: trafficPercent >= 90 ? 'bg-danger/70' : 'bg-foreground/35'
          }}
          value={trafficPercent}
        />
      ) : null}
    </div>
  )
}

export default ProfileCard
