/**
 * 编辑器窗口的编辑目标：从 URL hash 解析出要编辑什么，以及怎么读、怎么存。
 * 这里只描述「读写哪个接口、用什么语言高亮」，不含 UI，便于测试。
 */

export type EditorLanguage = 'yaml' | 'javascript' | 'text'

/** 编辑目标的种类。新增种类时只改这里。 */
export type EditorKind =
  | 'profile' // 订阅文件
  | 'override-js' // 覆写脚本
  | 'override-yaml' // 覆写 YAML
  | 'override-log' // 覆写脚本执行日志（只读）
  | 'rule' // 订阅附带的规则片段
  | 'pac' // 系统代理 PAC 脚本
  | 'provider' // 外部资源内容（只读查看）
  | 'runtime' // 当前运行配置（只读查看）

export interface EditorTarget {
  kind: EditorKind
  id: string
  title: string
  /** provider 专用：文件路径、格式、行为、类型。 */
  extra: Record<string, string>
}

const KINDS: readonly EditorKind[] = [
  'profile',
  'override-js',
  'override-yaml',
  'override-log',
  'rule',
  'pac',
  'provider',
  'runtime'
]

/** 解析 `#kind=...&id=...&title=...&path=...`；kind 不认识时返回 null。 */
export function parseTarget(hash: string): EditorTarget | null {
  const params = new URLSearchParams(hash.replace(/^#/, ''))
  const kind = params.get('kind') ?? ''
  if (!(KINDS as readonly string[]).includes(kind)) return null
  const extra: Record<string, string> = {}
  for (const [k, v] of params) {
    if (k !== 'kind' && k !== 'id' && k !== 'title') extra[k] = v
  }
  return {
    kind: kind as EditorKind,
    id: params.get('id') ?? '',
    title: params.get('title') ?? '',
    extra
  }
}

/** 只读目标：provider 内容由内核下载，运行配置由后端生成，改了也会被覆盖。 */
export function isReadOnly(kind: EditorKind): boolean {
  return kind === 'provider' || kind === 'runtime' || kind === 'override-log'
}

export function languageOf(target: EditorTarget): EditorLanguage {
  switch (target.kind) {
    case 'override-js':
    case 'pac':
      return 'javascript'
    case 'override-log':
      return 'text'
    case 'provider': {
      // 与旧版查看器一致：mrs 二进制规则集转成文本后按纯文本显示，其余按 YAML
      const format = target.extra.format
      if (format === 'MrsRule') return 'text'
      if (!format || format === 'YamlRule' || target.extra.vehicle === 'Inline') return 'yaml'
      return 'text'
    }
    default:
      return 'yaml'
  }
}

/** 标题栏副标题：告诉用户保存后会发生什么。 */
export function saveHint(kind: EditorKind): string {
  switch (kind) {
    case 'profile':
      return '保存后，如果是当前订阅会立即重新加载。订阅更新时会被覆盖，长期修改请用覆写。'
    case 'override-js':
    case 'override-yaml':
      return '保存后立即重新加载配置。'
    case 'rule':
      return '保存后，如果是当前订阅会立即重新加载。订阅更新后依然保留。'
    case 'pac':
      return '保存后，PAC 模式下会重新应用系统代理。'
    case 'override-log':
      return '只读：最近一次运行覆写脚本的输出。'
    case 'provider':
      return '只读：内容由内核按订阅下载。'
    case 'runtime':
      return '只读：由订阅、覆写和设置生成。'
  }
}

/** 默认 PAC 脚本（与旧系统代理页一致，%mixed-port% 由后端替换）。 */
export const DEFAULT_PAC_SCRIPT = `
function FindProxyForURL(url, host) {
  return "PROXY 127.0.0.1:%mixed-port%; SOCKS5 127.0.0.1:%mixed-port%; DIRECT;";
}
`

/**
 * 订阅附加规则的空模板。prepend 插到订阅规则最前，append 追加到最后（MATCH 之前），
 * delete 按整行文本删除订阅里已有的规则。格式与旧可视化规则编辑器保存的一致。
 */
export const RULE_TEMPLATE = `# 订阅附加规则：订阅更新后依然保留
# 每行一条，格式与 rules 相同，例如 DOMAIN-SUFFIX,example.com,DIRECT
prepend: []
append: []
delete: []
`
