import React from 'react'
import { Switch, SwitchProps } from '@heroui/react'

interface BorderSwitchProps extends Omit<SwitchProps, 'isSelected'> {
  isShowBorder?: boolean
  isSelected?: boolean
}

const BorderSwitch: React.FC<BorderSwitchProps> = (props) => {
  const { isShowBorder: _isShowBorder, isSelected = false, classNames, ...switchProps } = props

  return (
    <Switch
      classNames={{
        // mac-switch-* 是自己挂的钩子。HeroUI 的 Switch 不输出任何 data-slot
        // 属性，CSS 里想定位轨道/拨钮只能靠这个。
        wrapper: 'mac-switch-track h-[18px] min-w-[30px]',
        thumb: 'mac-switch-thumb w-[14px] h-[14px]',
        ...classNames
      }}
      size="sm"
      isSelected={isSelected}
      {...switchProps}
    />
  )
}

export default BorderSwitch
