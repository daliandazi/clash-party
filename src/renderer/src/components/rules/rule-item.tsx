import React, { useState, useEffect, useCallback } from 'react'
import { mihomoRulesDisable } from '@renderer/utils/ipc'
import { useTranslation } from 'react-i18next'
import BorderSwitch from '@renderer/components/base/border-switch'

interface RuleItemProps extends IMihomoRulesDetail {
  index: number
}

const RuleItem: React.FC<RuleItemProps> = (props) => {
  const { t } = useTranslation()
  const { type, payload, proxy, index: listIndex, extra } = props
  const ruleIndex = props.index ?? listIndex

  const [isEnabled, setIsEnabled] = useState(!extra?.disabled)

  useEffect(() => {
    setIsEnabled(!extra?.disabled)
  }, [extra?.disabled])

  const handleToggle = useCallback(
    async (v: boolean): Promise<void> => {
      setIsEnabled(v)
      try {
        await mihomoRulesDisable({ [ruleIndex]: !v })
      } catch (error) {
        console.error('Failed to toggle rule:', error)
        setIsEnabled(!v)
      }
    },
    [ruleIndex]
  )

  const formatRelativeTime = (timestamp: string): string => {
    const time = new Date(timestamp).getTime()
    if (time === 0) return t('rules.hitAt.never')
    const now = Date.now()
    const diff = Math.floor((now - time) / 1000)
    if (diff < 60) return t('rules.hitAt.seconds')
    if (diff < 3600) return t('rules.hitAt.minutes', { count: Math.floor(diff / 60) })
    if (diff < 86400) return t('rules.hitAt.hours', { count: Math.floor(diff / 3600) })
    return t('rules.hitAt.days', { count: Math.floor(diff / 86400) })
  }

  return (
    <div className={`rule-row ${!isEnabled ? 'rule-row--disabled' : ''}`}>
      <span className="rule-payload" title={payload}>
        {payload}
      </span>
      <span className="mac-tag">{type}</span>
      <span className="mac-tag">{proxy}</span>

      {extra &&
        (() => {
          const total = extra.hitCount + extra.missCount
          const rate = total > 0 ? (extra.hitCount / total) * 100 : 0
          return (
            <>
              <div className="rule-meta">
                <span>{formatRelativeTime(extra.hitAt || extra.missAt)}</span>
                <span>
                  {extra.hitCount}/{total}
                </span>
                <span className="mac-tag mac-tag--primary">{rate.toFixed(1)}%</span>
              </div>
              <BorderSwitch
                isSelected={isEnabled}
                onValueChange={handleToggle}
                aria-label="Toggle rule"
              />
            </>
          )
        })()}
    </div>
  )
}

export default RuleItem
