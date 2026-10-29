import { Button } from '@heroui/react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { platform } from '@renderer/utils/init'
import { isAlwaysOnTop, setAlwaysOnTop } from '@renderer/utils/ipc'
import React, { forwardRef, useEffect, useImperativeHandle, useRef, useState } from 'react'
import { RiPushpin2Fill, RiPushpin2Line } from 'react-icons/ri'
import { useTranslation } from 'react-i18next'

interface Props {
  title?: React.ReactNode
  header?: React.ReactNode
  children?: React.ReactNode
  contentClassName?: string
}
let saveOnTop = false

const BasePage = forwardRef<HTMLDivElement, Props>((props, ref) => {
  const { t } = useTranslation()
  const { appConfig } = useAppConfig()
  const { useWindowFrame = false } = appConfig || {}
  const [overlayWidth, setOverlayWidth] = React.useState(0)
  const [onTop, setOnTop] = useState(saveOnTop)

  const updateAlwaysOnTop = async (): Promise<void> => {
    setOnTop(await isAlwaysOnTop())
    saveOnTop = await isAlwaysOnTop()
  }

  useEffect(() => {
    if (platform !== 'darwin' && !useWindowFrame) {
      try {
        // @ts-ignore windowControlsOverlay
        const windowControlsOverlay = window.navigator.windowControlsOverlay
        setOverlayWidth(window.innerWidth - windowControlsOverlay.getTitlebarAreaRect().width)
      } catch {
        // ignore
      }
    }
  }, [useWindowFrame])

  const contentRef = useRef<HTMLDivElement>(null)
  useImperativeHandle(ref, () => {
    return contentRef.current as HTMLDivElement
  })

  return (
    <div ref={contentRef} className="w-full h-full">
      <div className="page-toolbar app-drag">
        <div className="page-toolbar-title">{props.title}</div>
        <div style={{ marginRight: overlayWidth }} className="page-toolbar-actions">
          {props.header}
          <Button
            size="sm"
            className="app-nodrag"
            isIconOnly
            title={t('common.pinWindow')}
            variant="light"
            color={onTop ? 'primary' : 'default'}
            onPress={async () => {
              await setAlwaysOnTop(!onTop)
              await updateAlwaysOnTop()
            }}
            startContent={
              onTop ? (
                <RiPushpin2Fill className="text-base" />
              ) : (
                <RiPushpin2Line className="text-base" />
              )
            }
          />
        </div>
      </div>
      <div className={`page-content custom-scrollbar ${props.contentClassName ?? ''}`}>
        {props.children}
      </div>
    </div>
  )
})

BasePage.displayName = 'BasePage'
export default BasePage
