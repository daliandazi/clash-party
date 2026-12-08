/**
 * 自动切换（后端在 Rust：`src-tauri/src/auto_proxy_switch.rs`）。
 * 这里只放弹窗编辑配置时需要的归一化、校验和状态文案，规则与旧主窗口的面板一致。
 */
import { DEFAULT_DELAY_REGIONS, matchDelayRegion } from '@renderer/utils/delay-order'

// 地区默认值只在 delay-order 里维护一份，这里转出给设置页用
export { DEFAULT_DELAY_REGIONS }

export const DEFAULT_CONFIG: IProxyAutoSwitchConfig = {
  enabled: false,
  targetGroup: '',
  targetGroups: [],
  loadBalanceMode: false,
  loadBalanceGroupName: '自动切换-负载均衡',
  activeIntervalSec: 15,
  standbyIntervalSec: 300,
  switchCooldownSec: 180,
  maxDelayMs: 800,
  failureThreshold: 2,
  closeConnectionsOnSwitch: true,
  delayConcurrency: 4,
  retryTimeoutOnce: true,
  excludePatterns: [],
  regions: DEFAULT_DELAY_REGIONS
}

function clampNumber(value: unknown, fallback: number, min: number, max?: number): number {
  if (typeof value !== 'number' || !Number.isFinite(value)) return fallback
  const clamped = Math.max(Math.floor(value), min)
  return typeof max === 'number' ? Math.min(clamped, max) : clamped
}

/** 关键词输入框：换行或逗号分隔，去空。 */
export function parsePatterns(value: string): string[] {
  return value
    .split(/[\n,，]/)
    .map((item) => item.trim())
    .filter(Boolean)
}

/** 与 Rust 侧一致：`/re/flags` 按正则，写坏了算无效。 */
export function isValidPattern(pattern: string): boolean {
  if (!pattern.startsWith('/') || pattern.lastIndexOf('/') <= 0) return true
  const lastSlash = pattern.lastIndexOf('/')
  try {
    new RegExp(pattern.slice(1, lastSlash), pattern.slice(lastSlash + 1) || 'i')
    return true
  } catch {
    return false
  }
}

/** 把磁盘上的配置补全成完整草稿：缺省字段、非法数字、空地区都按默认值纠正。 */
export function normalizeConfig(config?: Partial<IProxyAutoSwitchConfig>): IProxyAutoSwitchConfig {
  const regions = Array.isArray(config?.regions)
    ? config.regions
        .filter((region): region is IProxyAutoSwitchRegion => Boolean(region))
        .map((region) => ({
          id: String(region.id || '').trim(),
          name: String(region.name || region.id || '').trim(),
          patterns: Array.isArray(region.patterns)
            ? region.patterns.map((p) => String(p).trim()).filter(Boolean)
            : [],
          enabled: region.enabled !== false
        }))
        .filter((region) => region.id && region.name)
    : []
  return {
    ...DEFAULT_CONFIG,
    ...config,
    loadBalanceMode: config?.loadBalanceMode === true,
    loadBalanceGroupName:
      typeof config?.loadBalanceGroupName === 'string' && config.loadBalanceGroupName.trim()
        ? config.loadBalanceGroupName.trim()
        : DEFAULT_CONFIG.loadBalanceGroupName,
    activeIntervalSec: clampNumber(config?.activeIntervalSec, DEFAULT_CONFIG.activeIntervalSec, 5),
    standbyIntervalSec: clampNumber(
      config?.standbyIntervalSec,
      DEFAULT_CONFIG.standbyIntervalSec,
      30
    ),
    switchCooldownSec: clampNumber(config?.switchCooldownSec, DEFAULT_CONFIG.switchCooldownSec, 30),
    maxDelayMs: clampNumber(config?.maxDelayMs, DEFAULT_CONFIG.maxDelayMs, 1),
    failureThreshold: clampNumber(config?.failureThreshold, DEFAULT_CONFIG.failureThreshold, 1),
    closeConnectionsOnSwitch: config?.closeConnectionsOnSwitch !== false,
    delayConcurrency: clampNumber(config?.delayConcurrency, DEFAULT_CONFIG.delayConcurrency, 1, 20),
    retryTimeoutOnce: config?.retryTimeoutOnce !== false,
    excludePatterns: Array.isArray(config?.excludePatterns)
      ? config.excludePatterns.map((p) => String(p).trim()).filter(Boolean)
      : [],
    regions: regions.length > 0 ? regions : DEFAULT_DELAY_REGIONS
  }
}

/** 实际生效的目标策略组：`targetGroups` 优先，兼容只有单值的旧配置。 */
export function effectiveTargetGroups(
  config: Partial<IProxyAutoSwitchConfig>,
  groups: string[]
): string[] {
  if (config.targetGroups && config.targetGroups.length > 0) return config.targetGroups
  if (config.targetGroup) return [config.targetGroup]
  return groups[0] ? [groups[0]] : []
}

/** 所有填写有误的关键词（地区名 + 关键词），保存按钮据此禁用。 */
export function invalidPatterns(config: IProxyAutoSwitchConfig): string[] {
  return [
    ...config.regions.flatMap((region) =>
      region.patterns
        .filter((pattern) => !isValidPattern(pattern))
        .map((pattern) => `${region.name}: ${pattern}`)
    ),
    ...config.excludePatterns
      .filter((pattern) => !isValidPattern(pattern))
      .map((pattern) => `排除: ${pattern}`)
  ]
}

export type SwitchStatus = 'running' | 'paused' | 'off'

/** 运行状态：配置关掉就是关闭；后端 paused 优先于 running。 */
export function switchStatus(
  state: IProxyAutoSwitchState | undefined,
  enabled: boolean | undefined
): SwitchStatus {
  if (!enabled) return 'off'
  if (state?.paused) return 'paused'
  return state?.running ? 'running' : 'off'
}

export const STATUS_LABEL: Record<SwitchStatus, string> = {
  running: '运行中',
  paused: '已暂停',
  off: '已关闭'
}

export const RECOVERY_LABEL: Record<ProxyAutoSwitchRecoveryAction, string> = {
  'resume-check-ok': '探测恢复后自动继续',
  'resume-core-restart': '内核重启后自动继续'
}

/** 当前节点的最近一次测速结果。 */
export function currentDelay(state?: IProxyAutoSwitchState): string | undefined {
  const proxy = state?.currentProxy
  if (!proxy) return undefined
  const entry = state.lastDelays?.[proxy]
  if (!entry) return undefined
  return entry.alive ? `${entry.delay}ms` : '超时'
}

/** 预览：按当前地区规则把目标组的节点分到各地区，返回每个地区的节点名。 */
export function previewRegions(
  proxyNames: string[],
  config: IProxyAutoSwitchConfig
): { id: string; name: string; proxies: string[] }[] {
  const buckets = config.regions
    .filter((region) => region.enabled)
    .map((region) => ({ id: region.id, name: region.name, proxies: [] as string[] }))
  const byId = new Map(buckets.map((bucket) => [bucket.id, bucket]))
  for (const name of proxyNames) {
    if (config.excludePatterns.some((p) => matchDelayRegion(name, [{ ...patternRegion(p) }]))) {
      continue
    }
    const region = matchDelayRegion(name, config.regions)
    if (region) byId.get(region.id)?.proxies.push(name)
  }
  return buckets
}

function patternRegion(pattern: string): IProxyAutoSwitchRegion {
  return { id: 'exclude', name: '排除', patterns: [pattern], enabled: true }
}

let regionSeq = 0

/** 新地区的 id：稳定唯一即可，不参与排序。 */
export function nextRegionId(): string {
  regionSeq += 1
  return `region-${Date.now()}-${regionSeq}`
}
