/**
 * 开发用 mock bridge：在没有 window.__TAURI__ 时（vite dev / 无头截图 ?mock）注入模拟 IPC，
 * 让 PopoverApp 能独立渲染。
 *
 * 不会在运行期被用户触发：仅在 import.meta.env.DEV 或 URL 带 ?mock 时由 popover.tsx 动态引入。
 */

type ListenHandler<T = unknown> = (event: { event: string; id: number; payload: T }) => void

interface MockListenerEntry {
  channel: string
  handler: ListenHandler
}

const listeners: MockListenerEntry[] = []

function emit(channel: string, payload: unknown): void {
  for (const l of listeners) {
    if (l.channel === channel) {
      l.handler({ event: channel, id: 0, payload: payload as never })
    }
  }
}

// ---------------------------------------------------------------------------
// 模拟数据
// ---------------------------------------------------------------------------

const now = Date.now()

const appConfig: Partial<IAppConfig> = {
  appTheme: 'system',
  sysProxy: { enable: true },
  showTraffic: true,
  proxyAutoSwitch: {
    enabled: true,
    targetGroup: '节点选择',
    targetGroups: ['节点选择'],
    loadBalanceMode: false,
    loadBalanceGroupName: '自动切换-负载均衡',
    activeIntervalSec: 15,
    standbyIntervalSec: 300,
    switchCooldownSec: 180,
    maxDelayMs: 200,
    failureThreshold: 2,
    closeConnectionsOnSwitch: true,
    delayConcurrency: 4,
    retryTimeoutOnce: true,
    excludePatterns: ['香港'],
    regions: [
      { id: 'jp', name: '日本', patterns: ['JP', '日本', 'Japan'], enabled: true },
      { id: 'us', name: '美国', patterns: ['US', '美国', 'United States'], enabled: true },
      { id: 'sg', name: '新加坡', patterns: ['SG', '新加坡'], enabled: true },
      { id: 'hk', name: '香港', patterns: ['HK', '香港'], enabled: false }
    ]
  }
}

// 自动切换的运行状态（?mock 下固定值，截图与开发看版式用）
const autoSwitchState = {
  running: true,
  paused: false,
  checkingActive: false,
  checkingStandby: false,
  currentGroup: '节点选择',
  currentProxy: 'E-日本3',
  currentRegion: '日本',
  consecutiveFailures: { 节点选择: 0 },
  lastDelays: { 'E-日本3': { alive: true, delay: 74 } },
  buckets: [],
  unknownProxies: []
}

const controledMihomoConfig: Partial<IMihomoConfig> = {
  mode: 'rule',
  tun: { enable: false },
  dns: { enable: true, 'enhanced-mode': 'fake-ip' },
  sniffer: { enable: false }
}

const profileConfig: IProfileConfig = {
  current: 'ky',
  items: [
    {
      id: 'ky',
      type: 'remote',
      name: 'ky',
      url: 'https://example.com/sub',
      updated: now - 2 * 3600 * 1000,
      extra: {
        upload: 10 * 1024 * 1024 * 1024,
        download: 15 * 1024 * 1024 * 1024,
        total: 300 * 1024 * 1024 * 1024,
        expire: Math.floor(now / 1000) + 85 * 24 * 3600
      }
    },
    {
      id: 'yt',
      type: 'remote',
      name: '悠兔',
      url: 'https://example.com/sub2',
      updated: now - 13 * 24 * 3600 * 1000,
      extra: {
        upload: 2 * 1024 * 1024 * 1024,
        download: 1 * 1024 * 1024 * 1024,
        total: 150 * 1024 * 1024 * 1024,
        expire: Math.floor(now / 1000) + 13 * 24 * 3600
      }
    }
  ]
}

const nodes = (): { name: string; type: string; delay: number; alive: boolean }[] => [
  { name: 'DIRECT', type: 'Direct', delay: 0, alive: true },
  { name: 'E-香港1', type: 'Shadowsocks', delay: 141, alive: true },
  { name: 'E-香港2', type: 'Shadowsocks', delay: 172, alive: true },
  { name: 'S-香港7', type: 'Shadowsocks', delay: 65, alive: true },
  { name: 'E-日本1', type: 'Shadowsocks', delay: 86, alive: true },
  { name: 'E-日本2', type: 'Shadowsocks', delay: 111, alive: true },
  { name: 'E-日本3', type: 'Shadowsocks', delay: 74, alive: true },
  { name: 'S-日本5', type: 'Shadowsocks', delay: 240, alive: true },
  { name: 'E-美国1', type: 'Shadowsocks', delay: 182, alive: true },
  { name: 'E-新加坡1', type: 'Shadowsocks', delay: 98, alive: true },
  { name: 'E-台湾1', type: 'Shadowsocks', delay: 88, alive: true },
  { name: 'E-韩国1', type: 'Shadowsocks', delay: 77, alive: true },
  { name: '剩余流量 296.6G', type: 'Shadowsocks', delay: 0, alive: false },
  { name: '订阅到期时间 2026-04', type: 'Shadowsocks', delay: 0, alive: false }
]

const groups = (): unknown[] => [
  {
    name: 'GLOBAL',
    type: 'Selector',
    now: 'E-日本1',
    hidden: false,
    all: nodes()
  },
  {
    name: '节点选择',
    type: 'Selector',
    now: '自动选择',
    hidden: false,
    all: [
      { name: '自动选择', type: 'URLTest', now: 'E-日本1', delay: 0, alive: true },
      { name: 'E-香港1', type: 'Shadowsocks', delay: 141, alive: true },
      { name: 'S-香港7', type: 'Shadowsocks', delay: 65, alive: true },
      { name: 'E-日本1', type: 'Shadowsocks', delay: 86, alive: true },
      { name: 'E-日本2', type: 'Shadowsocks', delay: 111, alive: true },
      { name: 'E-日本3', type: 'Shadowsocks', delay: 74, alive: true },
      { name: 'S-日本5', type: 'Shadowsocks', delay: 240, alive: true },
      { name: 'E-美国1', type: 'Shadowsocks', delay: 182, alive: true },
      { name: 'E-新加坡1', type: 'Shadowsocks', delay: 98, alive: true },
      { name: '剩余流量 296.6G', type: 'Shadowsocks', delay: 0, alive: false }
    ]
  }
]

function historyOf(name: string): { time: string; delay: number }[] {
  const base = nodes().find((n) => n.name === name)?.delay ?? 80
  return Array.from({ length: 20 }, (_, i) => ({
    time: new Date(now - (20 - i) * 3000).toISOString(),
    delay: base > 0 ? base + Math.round((Math.random() - 0.5) * 40) : 0
  }))
}

// ---------------------------------------------------------------------------
// invoke 后端
// ---------------------------------------------------------------------------

async function mockInvoke<T>(command: string, args?: unknown): Promise<T> {
  const a = (args ?? {}) as Record<string, unknown>
  switch (command) {
    case 'get_app_config':
      return structuredClone(appConfig) as T
    case 'patch_app_config':
      Object.assign(appConfig, a.patch as object)
      return undefined as T
    case 'get_controled_mihomo_config':
      return structuredClone(controledMihomoConfig) as T
    case 'patch_controled_mihomo_config':
      Object.assign(controledMihomoConfig, a.patch as object)
      return undefined as T
    case 'get_profile_config':
      return structuredClone(profileConfig) as T
    case 'get_current_profile_item':
      return structuredClone(profileConfig.items.find((i) => i.id === profileConfig.current)) as T
    case 'add_profile_item': {
      const item = a.item as IProfileItem
      profileConfig.items.push(item)
      return undefined as T
    }
    case 'change_current_profile':
      profileConfig.current = a.id as string
      return undefined as T
    case 'mihomo_groups_compact_cmd':
      return structuredClone(groups()) as T
    case 'get_override_config':
      return {
        items: [
          { id: 'ov-1', name: '去广告规则', type: 'local', ext: 'yaml', global: true },
          {
            id: 'ov-2',
            name: '分流脚本',
            type: 'remote',
            ext: 'js',
            url: 'https://example.com/a.js',
            updated: now - 3600 * 1000
          }
        ]
      } as T
    case 'fetch_ip_info_cmd':
      return {
        ip: '203.0.113.8',
        country: 'Japan',
        country_code: 'JP',
        city: 'Tokyo',
        organization: 'Example ISP',
        asn: 64500,
        timezone: 'Asia/Tokyo'
      } as T
    case 'measure_latency_cmd':
      return (60 + Math.round(Math.random() * 80)) as T
    case 'list_app_icons':
      return MOCK_ICONS as T
    case 'set_app_icon':
      return undefined as T
    case 'get_plugin_config':
      return { items: [] } as T
    case 'get_auto_proxy_switch_state_cmd':
      return structuredClone(autoSwitchState) as T
    case 'restart_auto_proxy_switch_cmd':
      return structuredClone(autoSwitchState) as T
    case 'run_auto_proxy_switch_check_cmd':
      return structuredClone(autoSwitchState) as T
    case 'mihomo_group_delay_batch_cmd': {
      // 模拟逐个出结果：每 400ms 推一个节点的延迟
      const names = ((a.names as string[]) ?? []).slice()
      const all: Record<string, number> = {}
      for (let i = 0; i < names.length; i++) {
        await new Promise((r) => setTimeout(r, 400))
        const d = nodes().find((n) => n.name === names[i])?.delay ?? 0
        all[names[i]] = d
        emit('delayBatchProgress', {
          group: a.group,
          results: { [names[i]]: d },
          done: i === names.length - 1
        })
      }
      return all as T
    }
    case 'get_delay_history':
      return Object.fromEntries(((a.names as string[]) ?? []).map((n) => [n, historyOf(n)])) as T
    case 'core_uptime_secs_cmd':
      return 8008 as T
    case 'get_version':
      return '2.0.2' as T
    case 'mihomo_version_cmd':
      return { version: 'v1.19.15 smart', meta: true } as T
    case 'check_auto_run_cmd':
      return true as T
    case 'set_stream_subscription':
      return undefined as T
    case 'trigger_sys_proxy_checked':
      appConfig.sysProxy = { ...(appConfig.sysProxy ?? {}), enable: a.enable as boolean }
      return undefined as T
    case 'mihomo_change_proxy_cmd':
      return undefined as T
    case 'quit_app':
    case 'restart_core_cmd':
    case 'show_main_window':
    case 'mihomo_hot_reload_config_cmd':
    case 'patch_mihomo_config_cmd':
    case 'mihomo_close_all_connections_cmd':
    case 'update_tray_icon':
      return undefined as T
    default:
      return undefined as T
  }
}

function mockListen<T>(
  channel: string,
  handler: (event: { event: string; id: number; payload: T }) => void
): Promise<() => void> {
  const entry: MockListenerEntry = { channel, handler: handler as ListenHandler }
  listeners.push(entry)
  return Promise.resolve(() => {
    const idx = listeners.indexOf(entry)
    if (idx >= 0) listeners.splice(idx, 1)
  })
}

/** 准备模拟 bridge（需在渲染前调用）。 */
const MOCK_ICON_NAMES: [string, 'cool' | 'silly', string][] = [
  ['silly-1', 'silly', '斗鸡眼'],
  ['silly-2', 'silly', '大小眼'],
  ['silly-3', 'silly', '震惊'],
  ['silly-4', 'silly', '歪头'],
  ['silly-5', 'silly', '睡懵'],
  ['silly-6', 'silly', '吐舌'],
  ['cool-1', 'cool', '墨镜'],
  ['cool-2', 'cool', '飞行镜'],
  ['cool-3', 'cool', '发光面罩'],
  ['cool-4', 'cool', '白眼'],
  ['cool-5', 'cool', '耳机'],
  ['cool-6', 'cool', '忍者']
]
const MOCK_ICONS = MOCK_ICON_NAMES.map(([id, group, name]) => ({
  id,
  group,
  name,
  image: `/mock-icons/${id}.png`
}))

export function setupMockBridge(): void {
  if (window.__TAURI__) return
  window.__TAURI__ = {
    core: {
      invoke: mockInvoke
    },
    event: {
      listen: mockListen
    },
    window: {
      getCurrentWindow: () => ({
        startDragging: () => Promise.resolve(),
        toggleMaximize: () => Promise.resolve(),
        setTheme: () => Promise.resolve()
      })
    }
  }
  // ?clicktest：渲染后自动点一次「测速」（截测速进度用）
  if (new URLSearchParams(window.location.search).has('clicktest')) {
    window.setTimeout(() => {
      document.querySelector<HTMLButtonElement>('.sec-head .pill-btn')?.click()
    }, 600)
  }
  // 周期性模拟流量，驱动 ↑↓ 速率文本
  let up = 0
  let down = 0
  // 连接 / 日志流（子页面截图用）
  let tick = 0
  const hosts = ['www.google.com', 'api.github.com', 'chatgpt.com', 'slack.com', 'cn.bing.com']
  window.setInterval(() => {
    tick++
    emit('mihomoConnections', {
      downloadTotal: 0,
      uploadTotal: 0,
      memory: 0,
      connections: hosts.map((host, i) => ({
        id: `c${i}`,
        start: new Date(now - i * 60000).toISOString(),
        upload: tick * 1000 * (i + 1),
        download: tick * 8000 * (i + 1),
        chains: [i === 4 ? 'DIRECT' : 'E-日本1', '节点选择'],
        rule: i === 4 ? 'GeoIP' : 'Match',
        rulePayload: i === 4 ? 'cn' : '',
        metadata: {
          host,
          destinationIP: '1.2.3.4',
          destinationPort: '443',
          process: ['Google Chrome', 'Code', 'ChatGPT', 'Slack', 'Edge'][i]
        }
      }))
    })
    emit('mihomoLogs', {
      type: tick % 7 === 0 ? 'warning' : 'info',
      payload: `[TCP] 127.0.0.1:${50000 + tick} --> ${hosts[tick % hosts.length]}:443 match Match using 节点选择[E-日本1]`,
      time: new Date().toISOString()
    })
  }, 300)
  window.setInterval(() => {
    up += Math.round((Math.random() - 0.5) * 4096)
    down += Math.round((Math.random() - 0.5) * 8192)
    emit('mihomoTraffic', {
      up: Math.max(1024, up),
      down: Math.max(2048, down)
    })
  }, 1000)
}
