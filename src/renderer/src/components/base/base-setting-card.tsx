import React, { useState } from 'react'
import { Accordion, AccordionItem } from '@heroui/react'
import { IoIosArrowBack } from 'react-icons/io'

interface Props {
  title?: string
  children?: React.ReactNode
  className?: string
}

const SettingCard: React.FC<Props> = ({ title, children, className = '' }) => {
  const [isOpen, setIsOpen] = useState(false)

  if (!title) {
    return <div className={`setting-card ${className}`}>{children}</div>
  }

  return (
    <Accordion
      isCompact
      className={`setting-card setting-card--accordion ${className}`}
      onSelectionChange={(keys) => {
        setIsOpen(keys instanceof Set ? keys.size > 0 : false)
      }}
    >
      <AccordionItem
        hideIndicator
        keepContentMounted
        textValue={title}
        classNames={{
          trigger: 'setting-card-trigger',
          content: 'setting-card-content'
        }}
        title={
          <div className="flex items-center justify-between w-full">
            <span className="text-medium font-semibold">{title}</span>
            <IoIosArrowBack
              className={`text-base text-foreground-500 transition-transform duration-200 ${
                isOpen ? '-rotate-90' : ''
              }`}
            />
          </div>
        }
      >
        {children}
      </AccordionItem>
    </Accordion>
  )
}

export default SettingCard
