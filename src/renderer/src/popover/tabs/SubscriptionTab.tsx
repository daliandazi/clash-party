import React, { memo, useCallback, useMemo, useState } from 'react'
import { useProfileConfig } from '@renderer/hooks/use-profile-config'
import { navigateMainWindow } from '@renderer/utils/ipc'
import { subscriptionSummary, subscriptionTone } from '../logic/subscription'
import { EditIcon, OverrideIcon, UpdateIcon, CheckIcon } from '../components/icons'
import { usePopoverToast } from '../components/toast'

/** 订阅缩略字的颜色（按名字哈希到一个稳定色板）。 */
const TILE_COLORS = ['#5e5ce6', '#ff9f0a', '#30d158', '#ff375f', '#0a84ff', '#bf5af2', '#ac8e68']

function tileColor(name: string): string {
  let h = 0
  for (let i = 0; i < name.length; i++) h = (h * 31 + name.charCodeAt(i)) >>> 0
  return TILE_COLORS[h % TILE_COLORS.length]
}

const SubscriptionTab: React.FC = () => {
  const { profileConfig, addProfileItem, updateProfileItem, changeCurrentProfile } =
    useProfileConfig()
  const showToast = usePopoverToast()
  const [updating, setUpdating] = useState(false)
  const [addOpen, setAddOpen] = useState(false)
  const [url, setUrl] = useState('')

  const items = profileConfig?.items ?? []
  const currentId = profileConfig?.current
  const current = items.find((i) => i.id === currentId) ?? items[0]

  const summary = useMemo(
    () => (current ? subscriptionSummary(current, Date.now()) : null),
    [current]
  )

  const ringTone = summary ? subscriptionTone(summary.remainRatio, summary.daysLeft ?? 30) : 'good'
  const ringColor = {
    good: 'var(--accent)',
    mid: 'var(--orange)',
    bad: 'var(--red)'
  }[ringTone]

  // 圆环周长 = 2πr = 2π*52
  const RING_C = 2 * Math.PI * 52
  const dashOffset = summary ? RING_C * (1 - summary.remainRatio) : RING_C

  const handleUpdate = useCallback(async () => {
    if (!current || updating) return
    setUpdating(true)
    try {
      if (current.type === 'remote') {
        await addProfileItem(current)
      } else if (current.type === 'plugin' && current.pluginId) {
        await updateProfileItem(current)
      }
      showToast(`${current.name} 已更新`)
    } catch (e) {
      showToast(`更新失败：${String(e)}`)
    } finally {
      setUpdating(false)
    }
  }, [current, updating, addProfileItem, updateProfileItem, showToast])

  const handleSubmitUrl = useCallback(async () => {
    const trimmed = url.trim()
    if (!trimmed) return
    try {
      await addProfileItem({
        name: trimmed.split('/').pop() || '订阅',
        type: 'remote',
        url: trimmed
      })
      setUrl('')
      setAddOpen(false)
      showToast('已添加订阅')
    } catch (e) {
      showToast(`添加失败：${String(e)}`)
    }
  }, [url, addProfileItem, showToast])

  const openEditor = useCallback((route: string) => {
    void navigateMainWindow(route)
  }, [])

  const summaryMeta = summary
    ? `${summary.daysLeft === null ? '长期有效' : `${summary.daysLeft} 天后到期`} · ${summary.updatedText}更新`
    : ''

  return (
    <>
      <div className="sub-hero">
        <div className="ring-wrap">
          <svg className="ring-lg" viewBox="0 0 120 120">
            <circle cx="60" cy="60" r="52" className="track" />
            <circle
              cx="60"
              cy="60"
              r="52"
              className="prog"
              style={{ stroke: ringColor, strokeDashoffset: dashOffset }}
            />
          </svg>
          <div className="ring-center">
            <div className="rv">
              {summary ? Math.round(summary.remainGB) : '—'}
              <small>GB</small>
            </div>
            <div className="rk">
              {summary ? `剩余 · 共 ${Math.round(summary.totalGB)} GB` : '无数据'}
            </div>
          </div>
        </div>
        <div className="sub-name">{current?.name ?? ''}</div>
        <div className="sub-meta">{summaryMeta}</div>
        <div className="sub-actions">
          <button className="act-btn" onClick={handleUpdate}>
            <span className={`act-ico ${updating ? 'spinning' : ''}`}>
              <UpdateIcon />
            </span>
            更新
          </button>
          <button className="act-btn" onClick={() => openEditor('/profiles')}>
            <span className="act-ico">
              <EditIcon />
            </span>
            编辑
          </button>
          <button className="act-btn" onClick={() => openEditor('/override')}>
            <span className="act-ico">
              <OverrideIcon />
            </span>
            覆写
          </button>
        </div>
      </div>

      <div className="group-title">全部订阅</div>
      <div className="card">
        {items.map((item) => {
          const isCurrent = item.id === currentId
          const s = subscriptionSummary(item, Date.now())
          return (
            <div
              key={item.id}
              className="sub-row"
              onClick={() => {
                if (!isCurrent) {
                  void changeCurrentProfile(item.id)
                  showToast(`已切换到 ${item.name}`)
                }
              }}
            >
              <span className="sub-tile" style={{ background: tileColor(item.name) }}>
                {item.name.slice(0, 1).toUpperCase()}
              </span>
              <div className="sr-info">
                <div className="sr-t">{item.name}</div>
                <div className="sr-d">
                  {s.totalGB > 0 ? `${Math.round(s.remainGB)} GB 剩余 · ` : ''}
                  <span className={s.daysLeft !== null && s.daysLeft <= 14 ? 'warn' : ''}>
                    {s.daysLeft === null ? '长期有效' : `${s.daysLeft} 天后到期`}
                  </span>
                  {s.updatedText ? ` · ${s.updatedText}` : ''}
                </div>
              </div>
              <span className="chk">{isCurrent ? <CheckIcon size={14} /> : null}</span>
            </div>
          )
        })}
        <div className="sub-row add-row" onClick={() => setAddOpen(!addOpen)}>
          <span className="sub-tile">
            <svg
              viewBox="0 0 24 24"
              width="16"
              height="16"
              fill="none"
              stroke="currentColor"
              strokeWidth={2.4}
              strokeLinecap="round"
            >
              <path d="M12 5v14M5 12h14" />
            </svg>
          </span>
          <div className="sr-info">
            <div className="sr-t">添加订阅</div>
            <div className="sr-d">粘贴链接或导入配置文件</div>
          </div>
        </div>
      </div>

      {addOpen && (
        <div className="add-form">
          <input
            autoFocus
            placeholder="https://…"
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            onKeyUp={(e) => {
              if (e.key === 'Enter') void handleSubmitUrl()
            }}
          />
          <div className="acts">
            <button onClick={() => setAddOpen(false)}>取消</button>
            <button onClick={handleSubmitUrl}>添加</button>
          </div>
        </div>
      )}
    </>
  )
}

export default memo(SubscriptionTab)
