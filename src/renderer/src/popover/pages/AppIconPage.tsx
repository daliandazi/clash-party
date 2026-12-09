/**
 * 图标：选一只猫头鹰当 Dock 图标，点一下立即生效（菜单栏托盘用单独的黑白猫头鹰）。
 * 图标都内置在 App 里（Rust `owl_icons`），这里只拿预览图和切换。
 * App 本体（访达 / 启动台）的图标在打包时固定为默认的「斗鸡眼」，不随这里变。
 */
import React, { useCallback, useEffect, useState } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { listAppIcons, setAppIcon } from '@renderer/utils/ipc'
import { SubPage } from '../nav'
import { usePopoverToast } from '../components/toast'
import './appicon.css'

type AppIcon = Awaited<ReturnType<typeof listAppIcons>>[number]

const DEFAULT_ICON = 'silly-1'
const GROUPS: { id: AppIcon['group']; title: string }[] = [
  { id: 'silly', title: '傻' },
  { id: 'cool', title: '酷' }
]

const AppIconPage: React.FC = () => {
  const { appConfig, mutateAppConfig } = useAppConfig()
  const showToast = usePopoverToast()
  const [icons, setIcons] = useState<AppIcon[]>([])
  const [pending, setPending] = useState<string | null>(null)
  const current = pending ?? appConfig?.appIcon ?? DEFAULT_ICON

  useEffect(() => {
    let alive = true
    listAppIcons()
      .then((list) => alive && setIcons(list))
      .catch((e) => showToast('读取图标失败：' + String(e)))
    return () => {
      alive = false
    }
  }, [showToast])

  const choose = useCallback(
    async (id: string) => {
      if (id === current) return
      setPending(id)
      try {
        await setAppIcon(id)
        await mutateAppConfig()
      } catch (e) {
        showToast('切换图标失败：' + String(e))
      } finally {
        setPending(null)
      }
    },
    [current, mutateAppConfig, showToast]
  )

  return (
    <SubPage title="图标">
      {GROUPS.map((g) => (
        <React.Fragment key={g.id}>
          <div className="group-title">{g.title}</div>
          <div className="card appicon-grid">
            {icons
              .filter((i) => i.group === g.id)
              .map((i) => (
                <button
                  key={i.id}
                  className={'appicon-item' + (i.id === current ? ' selected' : '')}
                  onClick={() => void choose(i.id)}
                  aria-pressed={i.id === current}
                  title={i.name}
                >
                  <img src={i.image} alt={i.name} draggable={false} />
                  <span>{i.name}</span>
                </button>
              ))}
          </div>
        </React.Fragment>
      ))}
      <div className="group-foot">
        这里选的是 Dock 图标，点一下立即更换。访达和启动台里的 App
        图标固定为「斗鸡眼」。菜单栏图标是单独的黑白猫头鹰，按连接状态换表情。
      </div>
    </SubPage>
  )
}

export default AppIconPage
