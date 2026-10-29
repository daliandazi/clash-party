import React from 'react'

const LogItem: React.FC<IMihomoLogInfo & { index: number }> = (props) => {
  const { type, payload, time } = props
  return (
    <div className="log-row">
      <span className={`log-type log-type--${type}`}>{type}</span>
      <span className="log-time">{time}</span>
      <span className="log-payload">{payload}</span>
    </div>
  )
}

export default React.memo(LogItem)
