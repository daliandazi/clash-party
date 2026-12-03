import { readFileSync, globSync } from 'node:fs'
import { join } from 'node:path'
import { describe, expect, it } from 'vitest'
import { resolveRustRoute, ROUTED_CHANNELS } from './rust-routes'

/**
 * IPC 契约自动化校验：读 Rust 源码（src-tauri/src 下所有 .rs），逐条对照 rust-routes.ts
 * 的路由映射，断言：
 *   1. 每个路由的 command 都存在 `#[tauri::command]` 标注的同名函数；
 *   2. 该 command 已注册进 lib.rs 的 `generate_handler!`；
 *   3. 路由产出的每个 camelCase 参数键（转 snake_case）都对应真实 Rust 参数名；
 *   4. 每个非 Option 的 Rust 参数（除 AppHandle/State/Window/WebviewWindow）都有对应映射键；
 *   5. 渲染层监听的每个事件名都能在 Rust 中找到 `emit`/`notify` 出处（Electron-only 的走 allowlist）。
 *
 * 这类边界 bug（如 setProfileStr 曾把参数名写成 str、而 Rust 侧叫 content）在纯单测里
 * 会被「同时写错」的断言掩盖，因此这里直接读 Rust 源码做交叉校验。
 */

const SRC_TAURI = join(process.cwd(), 'src-tauri', 'src')

/** 遍历 src-tauri/src 下所有 .rs 文件的文本。 */
function readAllRustSources(): string {
  const files = globSync('**/*.rs', { cwd: SRC_TAURI })
  return files.map((f) => readFileSync(join(SRC_TAURI, f), 'utf8')).join('\n')
}

/** camelCase → snake_case（与 Tauri 反序列化键名规则一致）。 */
function camelToSnake(key: string): string {
  return key.replace(/([a-z0-9])([A-Z])/g, '$1_$2').toLowerCase()
}

/** Tauri 自动注入、非前端参数的参数名（保留 Rust 拼写，如 `app`、`window`）。 */
const INJECTED_PARAM_NAMES = new Set(['app', 'window', 'webview_window', 'state'])

interface CommandParam {
  name: string
  isOption: boolean
  isInjected: boolean
}

interface Command {
  name: string
  params: CommandParam[]
  file: string
}

interface ParsedCommands {
  commands: Command[]
  handlerList: Set<string>
  emittedEvents: Set<string>
}

/**
 * 解析 Rust 源码：命令签名、generate_handler! 登记列表、以及所有事件名（app.emit /
 * emit_to / events::notify 里的字符串字面量，以及 mihomo_api 的 event_name() 返回）。
 */
function parseRustSources(src: string): ParsedCommands {
  const commands: Command[] = []
  // 用 @tauri::command 标注锚点，向后读函数签名（跨行，直到 `{` 或 `;`）。
  const commandRe = /#\[tauri::command\]\s*\n\s*pub\s+(?:async\s+)?fn\s+([a-z0-9_]+)\s*/g
  let m: RegExpExecArray | null
  while ((m = commandRe.exec(src)) !== null) {
    const name = m[1]
    // 从 attr 后读到 fn 签名结束（首个 `{` 之后是 body；找到 `->` 前的参数列表）。
    // 简单可靠：从 fn 名后读直到匹配参数括号闭合。
    const afterName = commandRe.lastIndex
    // fn name 之后是泛型 `<R: Runtime>` 与参数 `(…)`，读到一个平衡的 `(`。
    let i = afterName
    // 找参数列表起始 `(`
    while (i < src.length && src[i] !== '(') i++
    if (i >= src.length) continue
    // 平衡括号（忽略字符串/字符字面量里的括号；命令参数基本无嵌套括号，简单计数即可）
    let depth = 0
    let end = i
    for (let j = i; j < src.length; j++) {
      const c = src[j]
      if (c === '(') depth++
      else if (c === ')') {
        depth--
        if (depth === 0) {
          end = j
          break
        }
      }
    }
    const paramsText = src.slice(i + 1, end)
    const params: CommandParam[] = []
    if (paramsText.trim() !== '') {
      for (const part of splitTopLevel(paramsText)) {
        const trimmed = part.trim()
        // 找第一个顶层冒号（参数名与类型的边界；泛型/路径里的 :: 不是边界）。
        let colonIdx = -1
        let depth = 0
        for (let k = 0; k < trimmed.length; k++) {
          const c = trimmed[k]
          if (c === '<') depth++
          else if (c === '>') depth--
          else if (c === ':' && depth === 0) {
            if (trimmed[k + 1] !== ':') {
              colonIdx = k
              break
            }
          }
        }
        if (colonIdx < 0) continue
        const name = trimmed.slice(0, colonIdx).trim()
        const ty = trimmed.slice(colonIdx + 1).trim()
        if (!name) continue
        const isInjected =
          /AppHandle|State\s*<|WebviewWindow|Window\s*</.test(ty) || INJECTED_PARAM_NAMES.has(name)
        params.push({ name, isOption: /Option\s*</.test(ty), isInjected })
      }
    }
    commands.push({ name, params, file: '' })
  }

  // generate_handler! 列表里的登记项（`module::fn` 或裸 `fn`）。
  const handlerList = new Set<string>()
  const handlerRe = /generate_handler!\[([\s\S]*?)\]/g
  let hm: RegExpExecArray | null
  while ((hm = handlerRe.exec(src)) !== null) {
    for (const item of hm[1].split(',')) {
      const t = item.trim()
      if (!t) continue
      // 取路径最后一段（fn 名）
      const last = t.split('::').pop() ?? ''
      if (last) handlerList.add(last)
    }
  }

  // 事件名：app.emit / emit_to 的字符串字面量、events::notify / notify_to 的字面量、
  // 以及 mihomo_api 的 event_name() 返回的四种 stream 事件。
  const emittedEvents = new Set<string>()
  // app.emit("event", payload) 与 app.emit_to(label, "event", payload)：第一个字符串字面量。
  const emitRe = /\.\s*emit(?:_to)?\s*\([^)]*?["']([A-Za-z0-9_.]+)["']/g
  let em: RegExpExecArray | null
  while ((em = emitRe.exec(src)) !== null) {
    emittedEvents.add(em[1])
  }
  // events::notify(app, "event") / notify_to(&app, label, "event")：字符串字面量参数。
  const notifyRe = /(?:events?|crate::events)::notify(?:_to)?\s*\([^)]*?["']([A-Za-z0-9_.]+)["']/g
  let nm: RegExpExecArray | null
  while ((nm = notifyRe.exec(src)) !== null) {
    emittedEvents.add(nm[1])
  }
  // mihomo_api 的 event_name()（固定四个）。
  for (const ev of ['mihomoTraffic', 'mihomoMemory', 'mihomoLogs', 'mihomoConnections']) {
    if (src.includes(`"${ev}"`)) emittedEvents.add(ev)
  }
  // mihomo_api 的 event_name()（固定四个）
  for (const ev of ['mihomoTraffic', 'mihomoMemory', 'mihomoLogs', 'mihomoConnections']) {
    if (src.includes(`"${ev}"`)) emittedEvents.add(ev)
  }

  return { commands, handlerList, emittedEvents }
}

/** 按顶层逗号切分参数列表（不切分泛型 `<…>` 里的逗号）。 */
function splitTopLevel(s: string): string[] {
  const parts: string[] = []
  let depth = 0
  let cur = ''
  for (const c of s) {
    if (c === '<') depth++
    else if (c === '>') depth--
    if (c === ',' && depth === 0) {
      parts.push(cur)
      cur = ''
    } else {
      cur += c
    }
  }
  if (cur.trim()) parts.push(cur)
  return parts
}

/** 渲染层监听的 channel → 原因（子集由 create-config-context / ipcOn 静态指定）。 */
const RENDERER_LISTENED_EVENTS: Record<string, string> = {
  appConfigUpdated: 'use-app-config',
  controledMihomoConfigUpdated: 'use-controled-mihomo-config',
  profileConfigUpdated: 'use-profile-config',
  pluginConfigUpdated: 'use-plugin-config',
  overrideConfigUpdated:
    'use-override-config（Electron/Tauri 都不发，dead listener，仅显式 mutate 刷新）',
  groupsUpdated: 'use-groups',
  rulesUpdated: 'use-rules',
  autoProxySwitchUpdated: 'proxies.tsx',
  mihomoTraffic: 'FloatingApp / conn-card',
  mihomoMemory: 'mihomo-core-card',
  mihomoLogs: 'logs.tsx',
  mihomoConnections: 'network-topology / connections / use-traffic-logger',
  delayBatchProgress: 'popover 批量测速进度（T2）',
  popoverNavigate: 'App.tsx（托盘弹窗跨窗口跳转）',
  openPluginFile: 'plugin-file-open',
  updateDownloadProgress: 'updater-modal',
  languageChanged: 'i18n.ts / dayjs.ts'
}

/** Electron-only/前端自产事件：渲染层监听但 Rust 不发，这里显式豁免并写明原因。 */
const EVENT_EMIT_ALLOWLIST: Record<string, string> = {
  // i18n 前端库自己发 `languageChanged`，渲染层再 invoke changeLanguage，后端无此事件。
  languageChanged: 'i18n 前端库自产（i18n.on），非后端事件',
  // Electron/Tauri 都从未 emit，dead listener；刷新走各 override 动作的 finally mutate()。
  overrideConfigUpdated: '无后端 emit（Electron/Tauri 均无），渲染层靠 mutate 刷新'
}

describe('IPC 契约（renderer 路由 ↔ Rust 命令/事件）', () => {
  const src = readAllRustSources()
  const { commands, handlerList, emittedEvents } = parseRustSources(src)

  const commandsByName = new Map(commands.map((c) => [c.name, c]))

  // 渲染层静态监听的完整事件集合（含 allowlist 里的 key）。
  const listenedEvents = Object.keys(RENDERER_LISTENED_EVENTS)

  it('每个 rust-routes 路由的 command 都是 #[tauri::command]，且已注册进 generate_handler!', () => {
    const missing: string[] = []
    for (const channel of ROUTED_CHANNELS) {
      const route = resolveRustRoute(channel, [])
      if (!route) continue
      const cmd = commandsByName.get(route.command)
      if (!cmd) {
        missing.push(`${channel} → command ${route.command} 无 #[tauri::command]`)
        continue
      }
      if (!handlerList.has(route.command)) {
        missing.push(`${channel} → command ${route.command} 未注册进 generate_handler!`)
      }
    }
    expect(missing).toEqual([])
  })

  it('每个路由参数键（camel→snake）都对应真实 Rust 参数名；非 Option 参数都有映射；无多余/缺漏', () => {
    const problems: string[] = []
    for (const channel of ROUTED_CHANNELS) {
      // 用 6 个 undefined 触发 mapper，取其产出的参数键（键名不依赖传入值）。
      const route = resolveRustRoute(channel, [
        undefined,
        undefined,
        undefined,
        undefined,
        undefined,
        undefined
      ])
      if (!route) continue
      const cmd = commandsByName.get(route.command)
      if (!cmd) continue

      const mappedKeys = new Set(Object.keys(route.args).map(camelToSnake))

      const rustParams = cmd.params.filter((p) => !p.isInjected)

      for (const p of rustParams) {
        if (!p.isOption && !mappedKeys.has(p.name)) {
          problems.push(
            `${channel} → ${route.command}：Rust 必填参数 ${p.name} 无对应 camelCase 映射键`
          )
        }
      }
      // 反向：路由映射键在 Rust 里必须有同名参数（含 Option/必填/注入参数）。
      const rustParamNames = new Set(cmd.params.map((p) => p.name))
      for (const key of mappedKeys) {
        if (!rustParamNames.has(key)) {
          problems.push(`${channel} → ${route.command}：映射键 ${key} 在 Rust 无对应参数`)
        }
      }
    }
    expect(problems).toEqual([])
  })

  it('渲染层监听的每个事件名都能在 Rust 中找到 emit/notify 出处（Electron-only 走 allowlist）', () => {
    const missing: string[] = []
    for (const event of listenedEvents) {
      if (event in EVENT_EMIT_ALLOWLIST) continue
      if (!emittedEvents.has(event)) {
        missing.push(`${event} 未被 Rust emit`)
      }
    }
    expect(missing).toEqual([])
  })
})
