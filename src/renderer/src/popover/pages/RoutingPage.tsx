import { useEffect, useState } from 'react'
import { useAppConfig } from '@renderer/hooks/use-app-config'
import {
  getControledMihomoConfig,
  patchAppConfig,
  mihomoHotReloadConfig,
  triggerSysProxy
} from '@renderer/utils/ipc'
import { SubPage } from '../nav'
import { applyRouting } from '../logic/routing'
import './routing.css'

const labels = { bypass: '绕过 App', direct: '直连', proxy: '走代理', off: '已停用' }
const notes = {
  bypass: '系统 DNS · 尽量不进内核。开启 TUN 时域名仍可能进内核直连。',
  direct: '由内核处理解析，不经过代理节点。',
  proxy: '由内核交给策略组，实际出口取决于组内选择。',
  off: '不再附加这条内置规则。'
}
const modes = Object.keys(labels) as RoutingMode[]
type List = Record<string, RoutingMode>
type Preview = {
  observed?: { rule: string; chain: string[]; ip: string }
  targets: string[]
  hit: string | null
  group: string | null
  builtins: string[]
  mode: string
}
const empty: List = {}
async function preview(data: List, text: string, inspect = false): Promise<Preview> {
  if (!window.__TAURI__) throw Error('请在应用内查询')
  return window.__TAURI__.core.invoke('routing_preview', {
    data,
    text,
    inspect
  }) as Promise<Preview>
}
export default function RoutingPage(): React.JSX.Element {
  const { appConfig, mutateAppConfig } = useAppConfig()
  const data = appConfig?.sysProxy?.routing ?? empty
  const [text, setText] = useState(() => sessionStorage.getItem('routingTarget') ?? '')
  const [info, setInfo] = useState<Preview>()
  const [error, setError] = useState('')
  const [busy, setBusy] = useState(false)
  const [legacy, setLegacy] = useState<string[]>([])
  useEffect(() => {
    sessionStorage.removeItem('routingTarget')
    void getControledMihomoConfig()
      .then((c) => setLegacy(c.tun?.['route-exclude-address'] ?? []))
      .catch((e) => setError(String(e)))
  }, [])
  useEffect(() => {
    let live = true
    const timer = setTimeout(() => {
      preview(data, text, true)
        .then((p) => {
          if (live) {
            setInfo(p)
          }
        })
        .catch((e) => {
          if (live) {
            setError(String(e))
            setInfo((old) => old && { ...old, targets: [], hit: null })
          }
        })
    }, 180)
    return () => {
      live = false
      clearTimeout(timer)
    }
  }, [data, text])
  const rows: List = {
    ...Object.fromEntries((info?.builtins ?? []).map((k) => [k, 'bypass' as const])),
    ...data
  }
  const targets = info?.targets ?? []
  function edit(t: string): void {
    setText(t)
    setError('')
    setInfo((old) => old && { ...old, targets: [], hit: null })
  }
  async function save(mode: RoutingMode): Promise<void> {
    if (!appConfig || busy || !targets.length) return
    setBusy(true)
    setError('')
    try {
      const next = { ...data }
      for (const key of targets) next[key] = mode
      const result = await preview(next, text)
      if (mode === 'proxy' && !result.group) throw Error('当前订阅没有可用的代理选择组')
      const enable = appConfig.sysProxy?.enable ?? false
      await applyRouting(
        {
          ...Object.fromEntries((info?.builtins ?? []).map((k) => [k, 'bypass' as const])),
          ...data
        },
        next,
        (routing) => patchAppConfig({ sysProxy: { enable, routing } }),
        mihomoHotReloadConfig,
        enable ? () => triggerSysProxy(true) : undefined
      )
      edit('')
    } catch (e) {
      setError(String(e))
    } finally {
      mutateAppConfig()
      setBusy(false)
    }
  }
  const old = [...new Set([...(appConfig?.sysProxy?.bypass ?? []), ...legacy])].filter(
    (t) => !rows[t]
  )
  return (
    <SubPage title="分流">
      <div className="routing">
        <textarea
          disabled={busy}
          value={text}
          onChange={(e) => edit(e.target.value)}
          placeholder={'查询或添加域名、IP、网段，每行一个\n例如 example.com，含所有子域名'}
        />
        {error && <p role="alert">{error}</p>}
        {targets.length > 0 && (
          <div className="card route-editor">
            <strong>
              {targets.length > 1
                ? `批量设置 ${targets.length} 项`
                : info?.hit
                  ? `名单预计：${labels[rows[info.hit]]} · ${info.hit}`
                  : '未命中名单，按原有配置处理'}
            </strong>
            {targets.length === 1 && (
              <p>
                {info?.hit ? notes[rows[info.hit]] : ''}
                <br />
                {info?.observed
                  ? `当前连接：${info.observed.rule} · ${info.observed.chain?.join(' → ')} ${info.observed.ip || ''}`
                  : '未查到活动连接，无法确认实际出口'}
              </p>
            )}
            <p>
              {info?.mode && info.mode !== 'rule' ? '当前非规则模式，内核分流可能不生效。' : ''}
              以下操作会替换同名规则。
            </p>
            {modes.map((m) =>
              m === 'off' &&
              (targets.length !== 1 || !rows[targets[0]] || rows[targets[0]] === 'off') ? null : (
                <button key={m} disabled={busy || !appConfig} onClick={() => void save(m)}>
                  {m === 'off'
                    ? info?.builtins.includes(targets[0])
                      ? '停用内置规则'
                      : '删除规则'
                    : labels[m]}
                  {m === 'proxy' && ` · ${info?.group ?? '无可用组'}`}
                </button>
              )
            )}
            <button disabled={busy} onClick={() => edit('')}>
              取消
            </button>
          </div>
        )}
        {modes.map((m) => {
          const items = Object.keys(rows).filter(
            (k) => rows[k] === m && (m !== 'off' || info?.builtins.includes(k))
          )
          if (!items.length && m === 'off') return null
          return (
            <section key={m}>
              <strong>
                {labels[m]} · {items.length}
              </strong>
              <p>{notes[m]}</p>
              <div className="card">
                {items.map((k) => (
                  <button
                    key={k}
                    disabled={busy}
                    onClick={(e) => {
                      edit(k)
                      e.currentTarget.closest('.sub-body')?.scrollTo(0, 0)
                    }}
                  >
                    {k}
                    <small>
                      {info?.builtins.includes(k)
                        ? '内置'
                        : k.includes('/')
                          ? '网段'
                          : k.includes(':') || /^[\d.]+$/.test(k)
                            ? 'IP'
                            : '含子域名'}{' '}
                      ›
                    </small>
                  </button>
                ))}
              </div>
            </section>
          )
        })}
        {old.length > 0 && (
          <details>
            <summary>从系统绕过和 TUN 排除列表复制</summary>
            <p>不删除原配置。通配符、特殊地址请先检查，复制为域名会包含所有子域名。</p>
            <button
              disabled={busy}
              onClick={(e) => {
                edit(old.join('\n'))
                e.currentTarget.closest('.sub-body')?.scrollTo(0, 0)
              }}
            >
              复制到输入框，检查后保存
            </button>
          </details>
        )}
      </div>
    </SubPage>
  )
}
