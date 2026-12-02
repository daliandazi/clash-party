//! Smart 内核覆写配置，语义对照 `src/main/config/smartOverride.ts`（L1 part C）。

use tauri::{AppHandle, Runtime};

use crate::paths::{data_dir, override_path};
const SMART_OVERRIDE_ID: &str = "smart-core-override";

/// Smart 覆写脚本模板（对照 `generateSmartOverrideTemplate`）。
/// `{collectorSize}` / `{useLightGBM}` / `{collectData}` / `{strategy}` 为替换点。
fn smart_override_template(
    use_light_gbm: bool,
    collect_data: bool,
    strategy: &str,
    collector_size: u64,
) -> String {
    // 模板与 TS 完全一致；替换点用唯一占位符避免与 JS 大括号冲突。
    let template = r#"
// 配置会在启用 Smart 内核时自动应用

function main(config) {
  try {
    // 确保配置对象存在
    if (!config || typeof config !== 'object') {
      console.log('[Smart Override] Invalid config object')
      return config
    }

    // 设置 Smart 内核的 profile 配置
    if (!config.profile) {
      config.profile = {}
    }
    config.profile['smart-collector-size'] = @COLLECTOR_SIZE@

    // 确保代理组配置存在
    if (!config['proxy-groups']) {
      config['proxy-groups'] = []
    }

    // 确保代理组是数组
    if (!Array.isArray(config['proxy-groups'])) {
      console.log('[Smart Override] proxy-groups is not an array, converting...')
      config['proxy-groups'] = []
    }

    // 首先检查是否存在 url-test 或 load-balance 代理组
    let hasUrlTestOrLoadBalance = false
    for (let i = 0; i < config['proxy-groups'].length; i++) {
      const group = config['proxy-groups'][i]
      if (group && group.type) {
        const groupType = group.type.toLowerCase()
        if (groupType === 'url-test' || groupType === 'load-balance') {
          hasUrlTestOrLoadBalance = true
          break
        }
      }
    }

    // 如果存在 url-test 或 load-balance 代理组，只进行类型转换
    if (hasUrlTestOrLoadBalance) {
      console.log('[Smart Override] Found url-test or load-balance groups, converting to smart type')

      // 记录需要更新引用的代理组名称映射
      const nameMapping = new Map()

      for (let i = 0; i < config['proxy-groups'].length; i++) {
        const group = config['proxy-groups'][i]
        if (group && group.type) {
          const groupType = group.type.toLowerCase()
          if (groupType === 'url-test' || groupType === 'load-balance') {
            console.log('[Smart Override] Converting group:', group.name, 'from', group.type, 'to smart')

            // 记录原名称和新名称的映射关系
            const originalName = group.name

            // 保留原有配置，只修改 type 和添加 Smart 特有配置
            group.type = 'smart'

            // 为代理组名称添加 (Smart Group) 后缀
            if (group.name && !group.name.includes('(Smart Group)')) {
              group.name = group.name + '(Smart Group)'
              nameMapping.set(originalName, group.name)
            }

            // 添加 Smart 特有配置
            if (!group['policy-priority']) {
              group['policy-priority'] = ''  // policy-priority: <1 means lower priority, >1 means higher priority, the default is 1, pattern support regex and string
            }
            group.uselightgbm = @USE_LIGHT_GBM@
            group.collectdata = @COLLECT_DATA@
            group.strategy = '@STRATEGY@'

            // 移除 url-test 和 load-balance 特有的配置
            if (group.url) delete group.url
            if (group.interval) delete group.interval
            if (group.tolerance) delete group.tolerance
            if (group.lazy) delete group.lazy
            if (group.expected_status) delete group['expected-status']
          }
        }
      }

      // 更新配置文件中其他位置对代理组名称的引用
      if (nameMapping.size > 0) {
        console.log('[Smart Override] Updating references to renamed groups:', Array.from(nameMapping.entries()))

        // 更新代理组中的 proxies 字段引用
        if (config['proxy-groups'] && Array.isArray(config['proxy-groups'])) {
          config['proxy-groups'].forEach(group => {
            if (group && group.proxies && Array.isArray(group.proxies)) {
              group.proxies = group.proxies.map(proxyName => {
                if (nameMapping.has(proxyName)) {
                  console.log('[Smart Override] Updated proxy reference:', proxyName, '→', nameMapping.get(proxyName))
                  return nameMapping.get(proxyName)
                }
                return proxyName
              })
            }
          })
        }

        // 更新规则中的代理组引用
        // 规则参数列表，这些不是策略组名称
        const ruleParamsSet = new Set(['no-resolve', 'force-remote-dns', 'prefer-ipv6'])

        if (config.rules && Array.isArray(config.rules)) {
          config.rules = config.rules.map(rule => {
            if (typeof rule === 'string') {
              // 按逗号分割规则，精确匹配策略组名称位置
              const parts = rule.split(',').map(part => part.trim())

              if (parts.length >= 2) {
                // 找到策略组名称的位置
                let targetIndex = -1

                // MATCH 规则：MATCH，策略组
                if (parts[0] === 'MATCH' && parts.length === 2) {
                  targetIndex = 1
                } else if (parts.length >= 3) {
                  // 其他规则：TYPE,MATCHER，策略组 [,参数...]
                  // 策略组通常在第 3 个位置（索引 2），但需要跳过参数
                  for (let i = 2; i < parts.length; i++) {
                    if (!ruleParamsSet.has(parts[i])) {
                      targetIndex = i
                      break
                    }
                  }
                }

                // 只替换策略组名称位置
                if (targetIndex !== -1 && nameMapping.has(parts[targetIndex])) {
                  const oldName = parts[targetIndex]
                  parts[targetIndex] = nameMapping.get(oldName)
                  console.log('[Smart Override] Updated rule reference:', oldName, '→', nameMapping.get(oldName))
                  return parts.join(',')
                }
              }
              return rule
            } else if (typeof rule === 'object' && rule !== null) {
              // 处理对象格式的规则
              ['target', 'proxy'].forEach(field => {
                if (rule[field] && nameMapping.has(rule[field])) {
                  console.log('[Smart Override] Updated rule object reference:', rule[field], '→', nameMapping.get(rule[field]))
                  rule[field] = nameMapping.get(rule[field])
                }
              })
            }
            return rule
          })
        }

        // 更新其他可能的配置字段引用
        ['mode', 'proxy-mode'].forEach(field => {
          if (config[field] && nameMapping.has(config[field])) {
            console.log('[Smart Override] Updated config field', field + ':', config[field], '→', nameMapping.get(config[field]))
            config[field] = nameMapping.get(config[field])
          }
        })
      }

      console.log('[Smart Override] Conversion completed, skipping other operations')
      return config
    }

    // 如果没有 url-test 或 load-balance 代理组，执行原有逻辑
    console.log('[Smart Override] No url-test or load-balance groups found, executing original logic')

    // 查找现有的 Smart 代理组并更新
    // smartGroupName 记录「实际存在且可被规则引用」的组名：命中已有组时是它自己的名字，
    // 新建时才是 'Smart Group'。规则替换必须用这个名字，否则会指向不存在的组。
    let smartGroupExists = false
    let smartGroupName = ''
    for (let i = 0; i < config['proxy-groups'].length; i++) {
      const group = config['proxy-groups'][i]
      if (group && group.type === 'smart') {
        smartGroupExists = true
        smartGroupName = group.name
        console.log('[Smart Override] Found existing smart group:', group.name)

        if (!group['policy-priority']) {
          group['policy-priority'] = ''  // policy-priority: <1 means lower priority, >1 means higher priority, the default is 1, pattern support regex and string
        }
        group.uselightgbm = @USE_LIGHT_GBM@
        group.collectdata = @COLLECT_DATA@
        group.strategy = '@STRATEGY@'
        break
      }
    }

    // 如果没有 Smart 组且有可用代理，创建示例组
    if (!smartGroupExists && config.proxies && Array.isArray(config.proxies) && config.proxies.length > 0) {
      console.log('[Smart Override] Creating new smart group with', config.proxies.length, 'proxies')

      // 获取所有代理的名称
      const proxyNames = config.proxies
        .filter(proxy => proxy && typeof proxy === 'object' && proxy.name)
        .map(proxy => proxy.name)

      if (proxyNames.length > 0) {
        const smartGroup = {
          name: 'Smart Group',
          type: 'smart',
          'policy-priority': '',  // policy-priority: <1 means lower priority, >1 means higher priority, the default is 1, pattern support regex and string
          uselightgbm: @USE_LIGHT_GBM@,
          collectdata: @COLLECT_DATA@,
          strategy: '@STRATEGY@',
          proxies: proxyNames
        }
        config['proxy-groups'].unshift(smartGroup)
        smartGroupName = 'Smart Group'
        console.log('[Smart Override] Created smart group at first position with proxies:', proxyNames)
      } else {
        console.log('[Smart Override] No valid proxies found, skipping smart group creation')
      }
    } else if (!smartGroupExists) {
      console.log('[Smart Override] No proxies available, skipping smart group creation')
    }

    // 处理规则替换
    // 只有在确实存在可引用的 smart 组时才改写规则。否则（订阅只有 proxy-providers、
    // 没有顶层 proxies，因而没能建组）会把规则目标指向一个不存在的组，内核直接启动失败。
    if (!smartGroupName) {
      console.log('[Smart Override] No usable smart group, skipping rule replacement')
    } else if (config.rules && Array.isArray(config.rules)) {
      console.log('[Smart Override] Processing rules, original count:', config.rules.length)

      // 收集所有代理组名称
      const proxyGroupNames = new Set()
      if (config['proxy-groups'] && Array.isArray(config['proxy-groups'])) {
        config['proxy-groups'].forEach(group => {
          if (group && group.name) {
            proxyGroupNames.add(group.name)
          }
        })
      }

      // 添加常见的内置目标
      const builtinTargets = new Set([
        'DIRECT',
        'REJECT',
        'REJECT-DROP',
        'PASS',
        'COMPATIBLE'
      ])

      // 添加常见的规则参数，不应该替换
      const ruleParams = new Set(['no-resolve', 'force-remote-dns', 'prefer-ipv6'])

      console.log('[Smart Override] Found', proxyGroupNames.size, 'proxy groups:', Array.from(proxyGroupNames))

      let replacedCount = 0
      config.rules = config.rules.map(rule => {
        if (typeof rule === 'string') {
          // 检查是否是复杂规则格式（包含括号的嵌套规则）
          if (rule.includes('((') || rule.includes('))')) {
            console.log('[Smart Override] Skipping complex nested rule:', rule)
            return rule
          }

          // 处理字符串格式的规则
          const parts = rule.split(',').map(part => part.trim())
          if (parts.length >= 2) {
            // 找到代理组名称的位置
            let targetIndex = -1
            let targetValue = ''

            // 处理 MATCH 规则
            if (parts[0] === 'MATCH' && parts.length === 2) {
              targetIndex = 1
              targetValue = parts[1]
            } else if (parts.length >= 3) {
              // 处理其他规则
              for (let i = 2; i < parts.length; i++) {
                const part = parts[i]
                if (!ruleParams.has(part)) {
                  targetIndex = i
                  targetValue = part
                  break
                }
              }
            }

            if (targetIndex !== -1 && targetValue) {
              // 检查是否应该替换
              const shouldReplace = !builtinTargets.has(targetValue) &&
                                   (proxyGroupNames.has(targetValue) ||
                                    !ruleParams.has(targetValue))

              if (shouldReplace) {
                parts[targetIndex] = smartGroupName
                replacedCount++
                console.log('[Smart Override] Replaced rule target:', targetValue, '→', smartGroupName)
                return parts.join(',')
              }
            }
          }
        } else if (typeof rule === 'object' && rule !== null) {
          // 处理对象格式
          let targetField = ''
          let targetValue = ''

          if (rule.target) {
            targetField = 'target'
            targetValue = rule.target
          } else if (rule.proxy) {
            targetField = 'proxy'
            targetValue = rule.proxy
          }

          if (targetField && targetValue) {
            const shouldReplace = !builtinTargets.has(targetValue) &&
                                 (proxyGroupNames.has(targetValue) ||
                                  !ruleParams.has(targetValue))

            if (shouldReplace) {
              rule[targetField] = smartGroupName
              replacedCount++
              console.log('[Smart Override] Replaced rule target:', targetValue, '→', smartGroupName)
            }
          }
        }
        return rule
      })

      console.log('[Smart Override] Rules processed, replaced', replacedCount, 'non-DIRECT rules with', smartGroupName)
    } else {
      console.log('[Smart Override] No rules found or rules is not an array')
    }

    console.log('[Smart Override] Configuration processed successfully')
    return config
  } catch (error) {
    console.error('[Smart Override] Error processing config:', error)
    // 发生错误时返回原始配置，避免破坏整个配置
    return config
  }
}
"#;

    template
        .replace("@COLLECTOR_SIZE@", &collector_size.to_string())
        .replace(
            "@USE_LIGHT_GBM@",
            if use_light_gbm { "true" } else { "false" },
        )
        .replace(
            "@COLLECT_DATA@",
            if collect_data { "true" } else { "false" },
        )
        .replace("@STRATEGY@", strategy)
}

/// 当前时间戳（毫秒），与 TS `new Date().getTime()` 一致。
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// `createSmartOverride`：写 override 文件并 upsert override item。
pub async fn create_smart_override_impl<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let app_config = crate::config::app::get_app_config_impl(app, false).await?;
    let use_light_gbm = app_config
        .get("smartCoreUseLightGBM")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let collect_data = app_config
        .get("smartCoreCollectData")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let strategy = app_config
        .get("smartCoreStrategy")
        .and_then(|v| v.as_str())
        .unwrap_or("sticky-sessions")
        .to_string();
    let collector_size = app_config
        .get("smartCollectorSize")
        .and_then(|v| v.as_u64())
        .unwrap_or(100);

    let template = smart_override_template(use_light_gbm, collect_data, &strategy, collector_size);

    let dir = data_dir(app)?;
    // 写 override 文件（与 Node setOverride 一致）
    let file = override_path(&dir, SMART_OVERRIDE_ID, "js")?;
    crate::fsutil::atomic_write(&file, template.as_bytes())?;

    // upsert item（对照 createOverride 返回的 newItem + updateOverrideConfig）
    let item = serde_json::json!({
        "id": SMART_OVERRIDE_ID,
        "name": "Smart Core Override",
        "type": "local",
        "ext": "js",
        "global": true,
        "updated": now_ms(),
    });

    let config_path = crate::paths::data_dir_join(&dir, "override.yaml");
    let mut config = crate::config::overrides::get_override_config_impl(app, true).await?;
    let items = config
        .get_mut("items")
        .and_then(|v| v.as_array_mut())
        .ok_or_else(|| "Override config items invalid".to_string())?;
    if let Some(idx) = items
        .iter()
        .position(|i| i.get("id").and_then(|v| v.as_str()) == Some(SMART_OVERRIDE_ID))
    {
        items[idx] = item;
    } else {
        items.push(item);
    }
    crate::config::store_and_write(crate::config::override_store(), &config_path, config).await?;
    Ok(())
}

/// `removeSmartOverride`：存在则删除。
pub async fn remove_smart_override_impl<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let existing =
        crate::config::overrides::get_override_item_impl(app, SMART_OVERRIDE_ID.to_string())
            .await?;
    if existing.is_some() {
        crate::config::overrides::remove_override_item_impl(app, SMART_OVERRIDE_ID.to_string())
            .await?;
    }
    Ok(())
}

/// `manageSmartOverride`：按配置启用/删除。
pub async fn manage_smart_override_impl<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let app_config = crate::config::app::get_app_config_impl(app, false).await?;
    let enable_smart_core = app_config
        .get("enableSmartCore")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let enable_smart_override = app_config
        .get("enableSmartOverride")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let core = app_config
        .get("core")
        .and_then(|v| v.as_str())
        .unwrap_or("mihomo");

    if enable_smart_core && enable_smart_override && core == "mihomo-smart" {
        create_smart_override_impl(app).await
    } else {
        remove_smart_override_impl(app).await
    }
}

/// `isSmartOverrideExists`：检查覆写是否存在。
pub async fn is_smart_override_exists_impl<R: Runtime>(app: &AppHandle<R>) -> Result<bool, String> {
    let item = crate::config::overrides::get_override_item_impl(app, SMART_OVERRIDE_ID.to_string())
        .await?;
    Ok(item.is_some())
}

/// `generateSmartOverrideTemplate` 纯函数（供测试与外部引用）。
#[allow(dead_code)]
pub fn generate_smart_override_template(
    use_light_gbm: bool,
    collect_data: bool,
    strategy: &str,
    collector_size: u64,
) -> String {
    smart_override_template(use_light_gbm, collect_data, strategy, collector_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_interpolates_values() {
        let t = generate_smart_override_template(true, false, "sticky-sessions", 42);
        assert!(
            t.contains("config.profile['smart-collector-size'] = 42"),
            "{t}"
        );
        assert!(t.contains("group.uselightgbm = true"), "{t}");
        assert!(t.contains("group.collectdata = false"), "{t}");
        assert!(t.contains("group.strategy = 'sticky-sessions'"), "{t}");
        assert!(!t.contains("@COLLECTOR_SIZE@"), "{t}");
        assert!(!t.contains("@USE_LIGHT_GBM@"), "{t}");
        assert!(!t.contains("@COLLECT_DATA@"), "{t}");
        assert!(!t.contains("@STRATEGY@"), "{t}");
    }
}
