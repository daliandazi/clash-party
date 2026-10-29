import { calcTraffic } from '@renderer/utils/calc'
import dayjs from '@renderer/utils/dayjs'
import React, { memo, useCallback, useEffect, useMemo, useState } from 'react'
import { CgClose, CgTrash } from 'react-icons/cg'

interface Props {
  index: number
  info: IMihomoConnectionDetail
  displayIcon?: boolean
  iconUrl: string
  displayName?: string
  selected: IMihomoConnectionDetail | undefined
  setSelected: React.Dispatch<React.SetStateAction<IMihomoConnectionDetail | undefined>>
  setIsDetailModalOpen: React.Dispatch<React.SetStateAction<boolean>>
  close: (id: string) => void
}

const ConnectionItemComponent: React.FC<Props> = ({
  info,
  displayIcon,
  iconUrl,
  displayName,
  close,
  setSelected,
  setIsDetailModalOpen
}) => {
  const fallbackProcessName = useMemo(
    () => info.metadata.process?.replace(/\.exe$/, '') || info.metadata.sourceIP,
    [info.metadata.process, info.metadata.sourceIP]
  )
  const processName = displayName || fallbackProcessName

  const destination = useMemo(
    () =>
      info.metadata.host ||
      info.metadata.sniffHost ||
      info.metadata.destinationIP ||
      info.metadata.remoteDestination,
    [
      info.metadata.host,
      info.metadata.sniffHost,
      info.metadata.destinationIP,
      info.metadata.remoteDestination
    ]
  )

  const [timeAgo, setTimeAgo] = useState(() => dayjs(info.start).fromNow())

  useEffect(() => {
    const timer = setInterval(() => {
      setTimeAgo(dayjs(info.start).fromNow())
    }, 60000)
    return () => clearInterval(timer)
  }, [info.start])

  const uploadTraffic = useMemo(() => calcTraffic(info.upload), [info.upload])
  const downloadTraffic = useMemo(() => calcTraffic(info.download), [info.download])

  const handleClick = useCallback(() => {
    setSelected(info)
    setIsDetailModalOpen(true)
  }, [info, setSelected, setIsDetailModalOpen])

  const handleClose = useCallback(
    (e: React.MouseEvent) => {
      e.stopPropagation()
      close(info.id)
    },
    [close, info.id]
  )

  return (
    <div
      className="conn-row"
      role="button"
      tabIndex={0}
      onClick={handleClick}
      onKeyDown={(e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault()
          handleClick()
        }
      }}
    >
      <span className={`conn-dot ${info.isActive ? 'conn-dot--active' : 'conn-dot--closed'}`} />
      {displayIcon && iconUrl && <img className="conn-icon" src={iconUrl} alt="" />}
      <div className="conn-info">
        <div className="conn-title">
          {processName} → {destination}
        </div>
        <div className="conn-subtitle">
          <span className="mac-tag">
            {info.metadata.type}({info.metadata.network.toUpperCase()})
          </span>
          <span className="mac-tag flag-emoji">{info.chains[0]}</span>
          <span className="mac-tag">{timeAgo}</span>
        </div>
      </div>
      <div className="conn-traffic">
        <div>↑ {uploadTraffic}</div>
        <div>↓ {downloadTraffic}</div>
      </div>
      <button className="conn-close-btn" onClick={handleClose} title="Close">
        {info.isActive ? <CgClose className="text-sm" /> : <CgTrash className="text-sm" />}
      </button>
    </div>
  )
}

const ConnectionItem = memo(ConnectionItemComponent, (prevProps, nextProps) => {
  return (
    prevProps.info.id === nextProps.info.id &&
    prevProps.info.upload === nextProps.info.upload &&
    prevProps.info.download === nextProps.info.download &&
    prevProps.info.uploadSpeed === nextProps.info.uploadSpeed &&
    prevProps.info.downloadSpeed === nextProps.info.downloadSpeed &&
    prevProps.info.isActive === nextProps.info.isActive &&
    prevProps.iconUrl === nextProps.iconUrl &&
    prevProps.displayIcon === nextProps.displayIcon &&
    prevProps.displayName === nextProps.displayName &&
    prevProps.selected?.id === nextProps.selected?.id
  )
})

export default ConnectionItem
