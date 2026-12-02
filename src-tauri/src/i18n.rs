//! 托盘菜单/快捷键的文案翻译。
//!
//! 编译期 `include_str!` 5 个前端 locale 文件，解析为扁平 `HashMap<String, String>`；
//! 查找顺序与 i18next 一致：先查当前语言，再回退 `en-US`，都没有就返回 key。

use std::collections::HashMap;
use std::sync::OnceLock;

type LocaleMap = HashMap<&'static str, HashMap<String, String>>;

const EN_US: &str = include_str!("../../src/renderer/src/locales/en-US.json");
const ZH_CN: &str = include_str!("../../src/renderer/src/locales/zh-CN.json");
const ZH_TW: &str = include_str!("../../src/renderer/src/locales/zh-TW.json");
const RU_RU: &str = include_str!("../../src/renderer/src/locales/ru-RU.json");
const FA_IR: &str = include_str!("../../src/renderer/src/locales/fa-IR.json");

/// 把嵌套的 i18next JSON 拍平成 `{"嵌套键": "值"}`，与前端 `t('a.b.c')` 用点号寻址一致。
fn flatten(prefix: &str, value: &serde_json::Value, out: &mut HashMap<String, String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                let key = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten(&key, v, out);
            }
        }
        serde_json::Value::String(s) => {
            out.insert(prefix.to_string(), s.clone());
        }
        // i18next 里非字符串值（数组/对象）不参与 t() 查找，跳过
        _ => {}
    }
}

fn locale_map(json: &'static str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let value: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    flatten("", &value, &mut out);
    out
}

fn locales() -> &'static LocaleMap {
    static LOCALES: OnceLock<LocaleMap> = OnceLock::new();
    LOCALES.get_or_init(|| {
        let mut m = LocaleMap::new();
        m.insert("en-US", locale_map(EN_US));
        m.insert("zh-CN", locale_map(ZH_CN));
        m.insert("zh-TW", locale_map(ZH_TW));
        m.insert("ru-RU", locale_map(RU_RU));
        m.insert("fa-IR", locale_map(FA_IR));
        m
    })
}

/// 先查 `lang`，再回退 `en-US`，都没有则返回 key。
pub fn t(lang: &str, key: &str) -> String {
    let locales = locales();
    if let Some(map) = locales.get(lang)
        && let Some(v) = map.get(key)
    {
        return v.clone();
    }
    if lang != "en-US"
        && let Some(map) = locales.get("en-US")
        && let Some(v) = map.get(key)
    {
        return v.clone();
    }
    key.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_up_flat_keys_per_language() {
        assert_eq!(t("zh-CN", "tray.showWindow"), "显示窗口");
        assert_eq!(t("en-US", "tray.showWindow"), "Show Window");
    }

    #[test]
    fn falls_back_to_english_then_key() {
        // fa-IR 缺少部分设置键，回退 en-US
        assert_eq!(
            t("fa-IR", "settings.triggerMainWindowBehavior"),
            "Tray Window Trigger Behavior"
        );
        // 完全不存在的 key 返回 key 本身
        assert_eq!(t("zh-CN", "does.not.exist"), "does.not.exist");
    }

    #[test]
    fn unknown_language_falls_back_to_english() {
        assert_eq!(t("xx-XX", "tray.showWindow"), "Show Window");
    }
}
