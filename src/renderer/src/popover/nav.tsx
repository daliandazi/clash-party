/**
 * 弹窗子页面导航：设置 tab 里点入口 → 子页面从右侧滑入，左上角「‹」返回。
 * 只有一层栈（设置 → 子页面），子页面卸载时其订阅（连接 / 日志流等）随之释放。
 */
import React, { createContext, useCallback, useContext, useMemo, useState } from 'react'

export type SubPageId =
  | 'connections'
  | 'logs'
  | 'traffic'
  | 'network'
  | 'proxies'
  | 'autoswitch'
  | 'rules'
  | 'profiles'
  | 'overrides'
  | 'resources'
  | 'plugins'
  | 'general'
  | 'shortcuts'
  | 'backup'
  | 'mihomo'
  | 'sysproxy'
  | 'tun'
  | 'dns'
  | 'sniffer'
  | 'appicon'
  | 'routing'

interface NavValue {
  page: SubPageId | null
  push: (page: SubPageId) => void
  pop: () => void
}

const NavContext = createContext<NavValue>({ page: null, push: () => {}, pop: () => {} })

export const PopoverNavProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
  const [page, setPage] = useState<SubPageId | null>(null)
  const push = useCallback((p: SubPageId) => setPage(p), [])
  const pop = useCallback(() => setPage(null), [])
  const value = useMemo(() => ({ page, push, pop }), [page, push, pop])
  return <NavContext.Provider value={value}>{children}</NavContext.Provider>
}

export function usePopoverNav(): NavValue {
  return useContext(NavContext)
}

/**
 * 子页面骨架：顶部返回栏 + 自己滚动的内容区（底部留出 tab 栏高度）。
 * `action` 放在右上角（如「全部关闭」）。`fullWindowRoute` 给出时显示「在窗口中打开」。
 */
export const SubPage: React.FC<{
  title: string
  action?: React.ReactNode
  children: React.ReactNode
  /** 内容区不自带滚动（列表自己做虚拟滚动时用）。 */
  noScroll?: boolean
}> = ({ title, action, children, noScroll }) => {
  const { pop } = usePopoverNav()
  return (
    <div className="subpage">
      <div className="sub-head">
        <button className="back" onClick={pop} aria-label="返回">
          <svg viewBox="0 0 24 24" width="20" height="20">
            <path
              d="M15 5l-7 7 7 7"
              fill="none"
              stroke="currentColor"
              strokeWidth="2.2"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          </svg>
          返回
        </button>
        <div className="sub-title">{title}</div>
        <div className="sub-action">{action}</div>
      </div>
      <div className={noScroll ? 'sub-body fixed' : 'sub-body'}>{children}</div>
    </div>
  )
}
