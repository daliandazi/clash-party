/**
 * 连接页纯逻辑：把内核连接详情拍平成展示行、按搜索词过滤、按开始时间倒序。
 *
 * 输入 `IMihomoConnectionDetail`（全局类型），输出 `ConnectionRow`，
 * 页面只消费这些纯函数，过滤与排序逻辑可单测。
 */

/** 拍平后的展示行，只保留页面需要展示 / 过滤 / 排序的字段。 */
export interface ConnectionRow {
  id: string
  /** 开始时间（epoch 毫秒），用于倒序。 */
  start: number
  /** 展示用主机：metadata.host，没有则回退到 destinationIP:port。 */
  host: string
  target: string
  /** 进程名。 */
  process: string
  /** 链路的最后一个节点。 */
  chain: string
  /** 命中的规则。 */
  rule: string
  /** 命中规则载荷（做搜索用）。 */
  rulePayload: string
  uploadSpeed: number
  downloadSpeed: number
}

function lastOf(list: string[] | undefined | null): string {
  if (!Array.isArray(list) || list.length === 0) return ''
  return list[list.length - 1] ?? ''
}

function hostOf(meta: IMihomoConnectionDetail['metadata']): string {
  if (meta.host) return meta.host
  const ip = meta.destinationIP || ''
  const port = meta.destinationPort || ''
  return port ? `${ip}:${port}` : ip
}

/** 把一条内核连接详情拍平为展示行。 */
export function toRow(conn: IMihomoConnectionDetail): ConnectionRow {
  return toRowImpl(conn)
}

/**
 * 内核不推每条连接的速率，只有累计 upload/download 字节。与主窗口连接页一致：
 * 速率 = 本次累计 − 上次累计（推送间隔 1 秒）。`prev` 为上一次推送的 id → 累计字节。
 */
export function withSpeeds(
  rows: ConnectionRow[],
  conns: IMihomoConnectionDetail[],
  prev: Map<string, { up: number; down: number }>
): { rows: ConnectionRow[]; totals: Map<string, { up: number; down: number }> } {
  const totals = new Map<string, { up: number; down: number }>()
  for (const c of conns) totals.set(c.id, { up: c.upload ?? 0, down: c.download ?? 0 })
  const out = rows.map((r) => {
    const now = totals.get(r.id)
    const before = prev.get(r.id)
    if (!now || !before) return { ...r, uploadSpeed: 0, downloadSpeed: 0 }
    return {
      ...r,
      uploadSpeed: Math.max(0, now.up - before.up),
      downloadSpeed: Math.max(0, now.down - before.down)
    }
  })
  return { rows: out, totals }
}

function toRowImpl(conn: IMihomoConnectionDetail): ConnectionRow {
  const started = Date.parse(conn.start)
  return {
    id: conn.id,
    start: Number.isFinite(started) ? started : 0,
    host: hostOf(conn.metadata),
    target: conn.metadata.host || conn.metadata.destinationIP || '',
    process: conn.metadata.process || '',
    chain: lastOf(conn.chains),
    rule: conn.rule || '',
    rulePayload: conn.rulePayload || '',
    uploadSpeed: conn.uploadSpeed ?? 0,
    downloadSpeed: conn.downloadSpeed ?? 0
  }
}

/** 把一批连接详情拍平为展示行。 */
export function buildRows(connections: IMihomoConnectionDetail[]): ConnectionRow[] {
  return connections.map(toRow)
}

/**
 * 按 host / 进程 / 规则 / 链路 过滤（大小写不敏感）。
 * 规则检索同时覆盖 `rule` 与 `rulePayload`。
 */
export function filterConnections(rows: ConnectionRow[], query: string): ConnectionRow[] {
  const q = query.trim().toLowerCase()
  if (q === '') return rows
  return rows.filter((r) => {
    if (r.host.toLowerCase().includes(q)) return true
    if (r.process.toLowerCase().includes(q)) return true
    if (r.rule.toLowerCase().includes(q)) return true
    if (r.rulePayload.toLowerCase().includes(q)) return true
    if (r.chain.toLowerCase().includes(q)) return true
    return false
  })
}

/** 按开始时间倒序（新连接在前）。 */
export function sortByStartDesc(rows: ConnectionRow[]): ConnectionRow[] {
  return [...rows].sort((a, b) => b.start - a.start)
}
