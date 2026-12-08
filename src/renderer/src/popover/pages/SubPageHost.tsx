/**
 * 按 id 挂载子页面。每个页面一个文件、懒加载，互不依赖；
 * 页面卸载时（返回 / 切 tab / 弹窗重建）它的流订阅随之释放。
 */
import React, { Suspense, lazy } from 'react'
import type { SubPageId } from '../nav'

const PAGES: Record<SubPageId, React.LazyExoticComponent<React.FC>> = {
  connections: lazy(() => import('./ConnectionsPage')),
  logs: lazy(() => import('./LogsPage')),
  proxies: lazy(() => import('./ProxiesPage')),
  autoswitch: lazy(() => import('./AutoSwitchPage')),
  general: lazy(() => import('./GeneralPage')),
  mihomo: lazy(() => import('./MihomoPage')),
  dns: lazy(() => import('./DnsPage')),
  sniffer: lazy(() => import('./SnifferPage'))
}

const SubPageHost: React.FC<{ page: SubPageId }> = ({ page }) => {
  const Page = PAGES[page]
  if (!Page) return null
  return (
    <Suspense fallback={<div className="subpage" />}>
      <Page />
    </Suspense>
  )
}

export default SubPageHost
