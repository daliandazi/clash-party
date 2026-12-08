/**
 * 编辑器窗口读写：按目标调用对应后端接口。重新加载配置由后端负责
 * （setProfileStr / setRuleStr 写完会热重载，覆写需要前端触发一次热重载，与旧版一致）。
 */
import { dump, load } from 'js-yaml'
import {
  convertMrsRuleset,
  getAppConfig,
  getFileStr,
  getOverride,
  getProfileConfig,
  getProfileStr,
  getRuleStr,
  getRuntimeConfig,
  getRuntimeConfigStr,
  mihomoHotReloadConfig,
  patchAppConfig,
  setOverride,
  setProfileStr,
  setRuleStr,
  triggerSysProxy
} from '@renderer/utils/ipc'
import { DEFAULT_PAC_SCRIPT, RULE_TEMPLATE, type EditorTarget } from './targets'

export async function loadContent(target: EditorTarget): Promise<string> {
  switch (target.kind) {
    case 'profile':
      return getProfileStr(target.id)
    case 'override-js':
      return getOverride(target.id, 'js')
    case 'override-yaml':
      return getOverride(target.id, 'yaml')
    case 'override-log':
      return getOverride(target.id, 'log')
    case 'rule':
      // 没改过规则的订阅还没有规则文件：给一份带说明的空模板（与旧可视化编辑器保存的格式一致）
      return getRuleStr(target.id).catch(() => RULE_TEMPLATE)
    case 'pac': {
      const config = await getAppConfig()
      return config.sysProxy?.pacScript || DEFAULT_PAC_SCRIPT
    }
    case 'runtime':
      return getRuntimeConfigStr()
    case 'provider':
      return loadProvider(target)
  }
}

/** 外部资源内容，规则与旧版查看器一致：mrs 先转文本，内联集合从运行配置里取出 payload。 */
async function loadProvider(target: EditorTarget): Promise<string> {
  const { path = '', format, behavior, vehicle, providerType = 'rule-providers' } = target.extra
  const name = target.id
  if (format === 'MrsRule') {
    let ruleBehavior = behavior || 'domain'
    if (!behavior) {
      try {
        const runtime = await getRuntimeConfig()
        ruleBehavior = runtime['rule-providers']?.[name]?.behavior || 'domain'
      } catch {
        ruleBehavior = 'domain'
      }
    }
    return convertMrsRuleset(path, ruleBehavior)
  }
  const raw = await getFileStr(vehicle === 'Inline' ? 'config.yaml' : path)
  if (vehicle !== 'Inline') return raw
  try {
    const parsed = load(raw) as Record<string, Record<string, { payload: unknown }>>
    const payload = parsed[providerType]?.[name]?.payload
    return dump(providerType === 'proxy-providers' ? { proxies: payload } : { rules: payload })
  } catch {
    return raw
  }
}

export async function saveContent(target: EditorTarget, content: string): Promise<void> {
  switch (target.kind) {
    case 'profile':
      await setProfileStr(target.id, content)
      return
    case 'override-js':
      await setOverride(target.id, 'js', content)
      await mihomoHotReloadConfig()
      return
    case 'override-yaml':
      await setOverride(target.id, 'yaml', content)
      await mihomoHotReloadConfig()
      return
    case 'rule': {
      await setRuleStr(target.id, content)
      // 后端只写文件；当前订阅需要热重载才生效（与旧规则编辑器一致）
      const profiles = await getProfileConfig()
      if (profiles.current === target.id) await mihomoHotReloadConfig()
      return
    }
    case 'pac': {
      await patchAppConfig({ sysProxy: { pacScript: content } } as Partial<IAppConfig>)
      // PAC 模式且系统代理开着：重新应用，新脚本才生效（与旧系统代理页保存逻辑一致）
      const config = await getAppConfig()
      if (config.sysProxy?.enable && config.sysProxy.mode === 'auto') {
        await triggerSysProxy(true)
      }
      return
    }
    case 'provider':
    case 'runtime':
    case 'override-log':
      throw new Error('只读内容不能保存')
  }
}
