import React from 'react'

interface Props {
  title: React.ReactNode
  actions?: React.ReactNode
  children?: React.ReactNode
  divider?: boolean
}

const SettingItem: React.FC<Props> = (props) => {
  const { title, actions, children, divider = false } = props

  return (
    <>
      <div className="setting-row select-text">
        <div className="setting-row-label">
          <h4 className="text-medium truncate">{title}</h4>
          {actions}
        </div>
        <div className="setting-row-control">{children}</div>
      </div>
      {divider && <div className="setting-row-divider" />}
    </>
  )
}

export default SettingItem
