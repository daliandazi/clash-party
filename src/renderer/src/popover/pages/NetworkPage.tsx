/**
 * 网络子页面：IP 信息卡 + 延迟监控列表。
 *
 * 对照旧主窗口 pages/network.tsx：
 * - IP 卡：provider 可切换（写入 appConfig.networkIPProvider）、可刷新、复制 IP、隐藏 IP。
 * - 延迟监控：默认 3 个目标 + 自定义目标（存 appConfig.networkLatencyTargets），
 *   支持添加/删除自定义目标与重新测速，显示进度条与平均延迟。
 * - 网络拓扑图（network-topology）刻意不做：它依赖 d3 / HeroUI / 主题系统，
 *   在 360×620 的托盘弹窗里没有可读的展示空间，因此不提供。
 */
import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import {
  fetchIPInfo,
  measureLatency,
  patchAppConfig as patchAppConfigIpc
} from '@renderer/utils/ipc'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import { SubPage } from '../nav'
import { Cell, Group, Segmented } from '../components/ui'
import { usePopoverToast } from '../components/toast'
import {
  IP_ENDPOINTS,
  IP_PROVIDERS,
  parseProvider,
  type IPInfo,
  type IPProvider
} from '../logic/ip-info'
import {
  mergeLatencyTargets,
  normalizeLatencyUrl,
  toCustomLatencyTargets,
  type LatencyTarget
} from '../logic/latency'
import './network.css'

type LatencyStatus = 'idle' | 'pending' | 'success' | 'error'

interface LatencyResult {
  latency: number | null
  status: LatencyStatus
}

function latencyLevel(latency: number | null): string {
  if (latency === null) return ''
  if (latency < 100) return 'good'
  if (latency < 300) return 'mid'
  return 'bad'
}

function latencyText(res: LatencyResult | undefined, testing: boolean): string {
  if (!res || res.status === 'idle') return '-'
  if (res.status === 'pending') return testing ? '测速中' : '等待中'
  if (res.status === 'success' && res.latency !== null) return `${res.latency} ms`
  return '超时'
}

const NetworkPage: React.FC = () => {
  const { appConfig, mutateAppConfig } = useAppConfig()
  const showToast = usePopoverToast()

  const provider: IPProvider = appConfig?.networkIPProvider ?? 'ip.sb'
  const fetchIdRef = useRef(0)
  const [ipInfo, setIpInfo] = useState<IPInfo | null>(null)
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [hidden, setHidden] = useState(false)
  const [copied, setCopied] = useState(false)

  const targets = useMemo(
    () => mergeLatencyTargets(appConfig?.networkLatencyTargets),
    [appConfig?.networkLatencyTargets]
  )
  const [latencyResults, setLatencyResults] = useState<Record<string, LatencyResult>>({})
  const [testing, setTesting] = useState(false)
  const [adding, setAdding] = useState(false)
  const [customName, setCustomName] = useState('')
  const [customUrl, setCustomUrl] = useState('')
  const [customNameError, setCustomNameError] = useState(false)
  const [customUrlError, setCustomUrlError] = useState(false)

  const fetchIP = useCallback(
    async (p?: IPProvider): Promise<void> => {
      const target = p ?? provider
      const current = ++fetchIdRef.current
      setLoading(true)
      setError(null)
      try {
        const data = await fetchIPInfo(IP_ENDPOINTS[target])
        if (current !== fetchIdRef.current) return
        if (!data || typeof data !== 'object') throw new Error('获取 IP 信息失败')
        setIpInfo(parseProvider(target, data as Record<string, unknown>))
      } catch (e) {
        if (current !== fetchIdRef.current) return
        setError(e instanceof Error ? e.message : '获取 IP 信息失败')
        setIpInfo(null)
      } finally {
        if (current === fetchIdRef.current) setLoading(false)
      }
    },
    [provider]
  )

  useEffect(() => {
    void fetchIP()
    // 仅首挂载时拉取一次，provider 切换走 changeProvider 显式刷新
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  const changeProvider = useCallback(
    async (next: IPProvider): Promise<void> => {
      if (next === provider) return
      try {
        await patchAppConfigIpc({ networkIPProvider: next })
        mutateAppConfig()
        void fetchIP(next)
      } catch (e) {
        showToast('切换数据来源失败：' + String(e))
      }
    },
    [provider, mutateAppConfig, fetchIP, showToast]
  )

  const copyIP = useCallback(async () => {
    if (!ipInfo?.ip) return
    await navigator.clipboard.writeText(ipInfo.ip)
    setCopied(true)
    setTimeout(() => setCopied(false), 2000)
  }, [ipInfo?.ip])

  const runAllLatencies = useCallback(async (list: LatencyTarget[]): Promise<void> => {
    setTesting(true)
    setLatencyResults(
      Object.fromEntries(list.map((t) => [t.url, { latency: null, status: 'pending' }]))
    )
    await Promise.all(
      list.map(async (t) => {
        try {
          const raw = await measureLatency(t.url)
          // 后端返回毫秒数，超时 / 失败为 null
          const latency = typeof raw === 'number' && Number.isFinite(raw) ? raw : null
          setLatencyResults((prev) => ({
            ...prev,
            [t.url]: { latency, status: latency !== null ? 'success' : 'error' }
          }))
        } catch {
          setLatencyResults((prev) => ({
            ...prev,
            [t.url]: { latency: null, status: 'error' }
          }))
        }
      })
    )
    setTesting(false)
  }, [])

  // 首次挂载、目标集合变化（新增/删除）时自动测速
  useEffect(() => {
    if (targets.length === 0) return
    void runAllLatencies(targets)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [targets.map((t) => t.url).join('|')])

  const averageLatency = useMemo(() => {
    const successes = targets
      .map((t) => latencyResults[t.url])
      .filter(
        (r): r is LatencyResult & { latency: number } =>
          r?.status === 'success' && r.latency !== null
      )
    if (successes.length === 0) return null
    return Math.round(successes.reduce((acc, r) => acc + r.latency, 0) / successes.length)
  }, [targets, latencyResults])

  const addTarget = useCallback(async (): Promise<void> => {
    const name = customName.trim()
    const url = normalizeLatencyUrl(customUrl)
    setCustomNameError(!name)
    setCustomUrlError(!url)
    if (!name || !url) return

    const next = [...toCustomLatencyTargets(targets, url), { name, url }]
    try {
      await patchAppConfigIpc({ networkLatencyTargets: next })
      mutateAppConfig()
      setAdding(false)
      setCustomName('')
      setCustomUrl('')
    } catch (e) {
      showToast('添加失败：' + String(e))
    }
  }, [customName, customUrl, targets, mutateAppConfig, showToast])

  const removeTarget = useCallback(
    async (url: string): Promise<void> => {
      try {
        await patchAppConfigIpc({ networkLatencyTargets: toCustomLatencyTargets(targets, url) })
        mutateAppConfig()
        setLatencyResults((prev) => {
          const next = { ...prev }
          delete next[url]
          return next
        })
      } catch (e) {
        showToast('删除失败：' + String(e))
      }
    },
    [targets, mutateAppConfig, showToast]
  )

  const refreshTargets = useCallback(() => {
    void runAllLatencies(targets)
  }, [runAllLatencies, targets])

  const countryLine = [ipInfo?.country, ipInfo?.city, ipInfo?.region].filter(Boolean).join(' ')

  return (
    <SubPage
      title="网络"
      action={<button onClick={refreshTargets}>{testing ? '测速中' : '重新测速'}</button>}
    >
      <Group title="当前 IP">
        <div className="network-ip">
          <div className="network-ip-head">
            <Segmented<IPProvider>
              value={provider}
              options={IP_PROVIDERS}
              onChange={(v) => void changeProvider(v)}
            />
            <button className="link-btn" onClick={() => void fetchIP()}>
              {loading ? '加载中' : '刷新'}
            </button>
          </div>
          {error && <div className="network-error">{error}</div>}
          {ipInfo && (
            <div className="network-ip-body">
              <div className="network-ip-value">
                <span className="mono">{hidden ? '••••••••••••••' : ipInfo.ip}</span>
                <button className="link-btn" onClick={() => setHidden((h) => !h)}>
                  {hidden ? '显示' : '隐藏'}
                </button>
                <button className="link-btn" onClick={() => void copyIP()}>
                  {copied ? '已复制' : '复制'}
                </button>
              </div>
              <div className="network-ip-rows">
                {ipInfo.country && <Cell title="位置" value={countryLine || ipInfo.country} />}
                {ipInfo.asn != null && <Cell title="ASN" value={`AS${ipInfo.asn}`} />}
                {ipInfo.org && <Cell title="组织" value={ipInfo.org} />}
                {ipInfo.isp && <Cell title="ISP" value={ipInfo.isp} />}
                {ipInfo.timezone && <Cell title="时区" value={ipInfo.timezone} />}
                {ipInfo.latitude != null && ipInfo.longitude != null && (
                  <Cell
                    title="坐标"
                    value={`${ipInfo.latitude.toFixed(4)}, ${ipInfo.longitude.toFixed(4)}`}
                  />
                )}
                {ipInfo.isProxy !== undefined || ipInfo.isVPN !== undefined ? (
                  <Cell
                    title="代理检测"
                    value={
                      ipInfo.isProxy || ipInfo.isVPN
                        ? `${ipInfo.isProxy ? 'Proxy ' : ''}${ipInfo.isVPN ? 'VPN' : ''}`
                        : '纯净'
                    }
                  />
                ) : null}
              </div>
            </div>
          )}
          {!loading && !error && !ipInfo && <div className="empty">暂无数据</div>}
        </div>
      </Group>

      <Group title="延迟监控">
        {averageLatency !== null && (
          <div className="network-avg">
            平均延迟 <b>{averageLatency} ms</b>
          </div>
        )}
        <div className="network-latency-list">
          {targets.map((target) => {
            const res = latencyResults[target.url]
            const level = latencyLevel(res?.latency ?? null)
            return (
              <div className="network-latency-row" key={target.url}>
                <span className="network-latency-name" title={target.url}>
                  {target.name}
                </span>
                <div className="network-bar">
                  <div
                    className={`network-bar-fill ${level}`}
                    style={{
                      width:
                        res?.status === 'success' && res.latency !== null
                          ? `${Math.min((res.latency / 500) * 100, 100)}%`
                          : '0%'
                    }}
                  />
                </div>
                <span className={`network-latency-value ${level}`}>
                  {latencyText(res, testing)}
                </span>
                {target.custom ? (
                  <button
                    className="mini-icon danger"
                    onClick={() => void removeTarget(target.url)}
                    aria-label="删除"
                  >
                    ×
                  </button>
                ) : (
                  <span className="network-latency-spacer" />
                )}
              </div>
            )
          })}
        </div>
        {adding ? (
          <div className="network-add-form">
            <input
              className="txt"
              value={customName}
              placeholder="名称"
              onChange={(e) => {
                setCustomName(e.target.value)
                setCustomNameError(false)
              }}
              onKeyDown={(e) => {
                if (e.key === 'Enter') void addTarget()
              }}
            />
            <input
              className="txt"
              value={customUrl}
              placeholder="域名或 URL"
              onChange={(e) => {
                setCustomUrl(e.target.value)
                setCustomUrlError(false)
              }}
              onKeyDown={(e) => {
                if (e.key === 'Enter') void addTarget()
              }}
            />
            <button className="link-btn" onClick={() => void addTarget()}>
              保存
            </button>
            <button
              className="link-btn danger"
              onClick={() => {
                setAdding(false)
                setCustomName('')
                setCustomUrl('')
                setCustomNameError(false)
                setCustomUrlError(false)
              }}
            >
              取消
            </button>
          </div>
        ) : (
          <button className="note-btn" onClick={() => setAdding(true)}>
            添加目标
          </button>
        )}
        {(customNameError || customUrlError) && (
          <div className="network-form-error">
            {customNameError ? '请输入名称' : '请输入有效的 HTTP/HTTPS 地址'}
          </div>
        )}
      </Group>
    </SubPage>
  )
}

export default NetworkPage
