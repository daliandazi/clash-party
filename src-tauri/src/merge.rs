//! `deepMerge`，语义逐条对照 `src/main/utils/merge.ts`。
//!
//! 关键规则：
//! - `key!`：整体替换（不深合并）。
//! - `+key`：数组前置拼接（isOverride 时）。
//! - `key+`：数组后置拼接（isOverride 时）。
//! - `<key>`：key 被 `<>` 包裹时去掉包裹（`<key>` 与 `key` 等价，仅用于转义）。
//! - 普通对象键深合并；普通数组/标量整体替换。

use serde_json::Value;

fn is_object(item: &Value) -> bool {
    item.is_object()
}

fn trim_wrap(key: &str) -> &str {
    if let Some(stripped) = key.strip_prefix('<')
        && let Some(inner) = stripped.strip_suffix('>')
    {
        inner
    } else {
        key
    }
}

/// 就地修改 `target`，等价于 TS 的 `deepMerge(target, other, isOverride)`。
pub fn deep_merge(target: &mut Value, other: &Value, is_override: bool) {
    let Value::Object(other_map) = other else {
        return;
    };
    // 先把键按 TS 的 `for in` 顺序处理：这里直接用 map 的迭代顺序（BTreeMap 时按字典序）。
    // serde_json 默认 preserve_order 关闭时是 BTreeMap，键会按字典序；TS 是插入序。
    // deepMerge 的结果不依赖顺序（除数组 +key 拼接外的合并都是幂等的键级操作），
    // 数组拼接在 `+key` 时是 `other ++ target`，也不跨兄弟键依赖，故顺序无关紧要。
    for (key, value) in other_map {
        if is_object(value) {
            if let Some(stripped) = key.strip_suffix('!') {
                let k = trim_wrap(stripped).to_string();
                target[k] = value.clone();
            } else {
                let k = trim_wrap(key).to_string();
                if !target.get(&k).map(|v| v.is_object()).unwrap_or(false) {
                    target[&k] = Value::Object(serde_json::Map::new());
                }
                deep_merge(&mut target[&k], value, is_override);
            }
        } else if value.is_array() {
            if is_override && key.starts_with('+') {
                let k = trim_wrap(&key[1..]).to_string();
                if !target.get(&k).map(|v| v.is_array()).unwrap_or(false) {
                    target[&k] = Value::Array(Vec::new());
                }
                let merged: Vec<Value> = value
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .chain(target[&k].as_array().cloned().unwrap_or_default())
                    .collect();
                target[&k] = Value::Array(merged);
            } else if is_override && key.ends_with('+') {
                let k = trim_wrap(&key[..key.len() - 1]).to_string();
                if !target.get(&k).map(|v| v.is_array()).unwrap_or(false) {
                    target[&k] = Value::Array(Vec::new());
                }
                let merged: Vec<Value> = target[&k]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
                    .into_iter()
                    .chain(value.as_array().cloned().unwrap_or_default())
                    .collect();
                target[&k] = Value::Array(merged);
            } else {
                let k = trim_wrap(key).to_string();
                target[&k] = value.clone();
            }
        } else {
            target[key.clone()] = value.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merges_objects_recursively() {
        let mut t = json!({"a": {"x": 1, "y": 2}});
        deep_merge(&mut t, &json!({"a": {"y": 3, "z": 4}}), false);
        assert_eq!(t, json!({"a": {"x": 1, "y": 3, "z": 4}}));
    }

    #[test]
    fn scalar_keys_overwrite() {
        let mut t = json!({"a": 1, "b": "x"});
        deep_merge(&mut t, &json!({"a": 5, "b": "y", "c": true}), false);
        assert_eq!(t, json!({"a": 5, "b": "y", "c": true}));
    }

    #[test]
    fn array_keys_replace_by_default() {
        let mut t = json!({"list": [1, 2, 3]});
        deep_merge(&mut t, &json!({"list": [9]}), false);
        assert_eq!(t, json!({"list": [9]}));
    }

    #[test]
    fn bang_key_replaces_entire_object() {
        let mut t = json!({"dns": {"a": 1, "nested": {"x": 1}}});
        deep_merge(&mut t, &json!({"dns!": {"only": true}}), false);
        assert_eq!(t, json!({"dns": {"only": true}}));
    }

    #[test]
    fn prepend_plus_key_only_when_is_override() {
        // 非 override：+key 视作普通替换（key 名含 +），不进入 +key 分支
        let mut t = json!({ "rules": [1, 2] });
        deep_merge(&mut t, &json!({"+rules": [0]}), false);
        let obj = t.as_object().unwrap();
        assert_eq!(obj.len(), 2);
        assert_eq!(obj["rules"], json!([1, 2]));
        assert_eq!(obj["+rules"], json!([0]));

        // override：前置拼接
        let mut t = json!({"rules": [1, 2]});
        deep_merge(&mut t, &json!({"+rules": [0]}), true);
        assert_eq!(t, json!({"rules": [0, 1, 2]}));
    }

    #[test]
    fn append_key_only_when_is_override() {
        let mut t = json!({"rules": [1, 2]});
        deep_merge(&mut t, &json!({"rules+": [3]}), true);
        assert_eq!(t, json!({"rules": [1, 2, 3]}));
    }

    #[test]
    fn angle_bracket_wrap_is_stripped() {
        let mut t = json!({"hosts": {"a": "1"}});
        deep_merge(&mut t, &json!({"<hosts>": {"b": "2"}}), false);
        assert_eq!(t, json!({"hosts": {"a": "1", "b": "2"}}));
    }

    #[test]
    fn creates_missing_nested_objects() {
        let mut t = json!({});
        deep_merge(&mut t, &json!({"a": {"b": {"c": 1}}}), false);
        assert_eq!(t, json!({"a": {"b": {"c": 1}}}));
    }

    #[test]
    fn prepend_and_append_create_missing_arrays() {
        let mut t = json!({});
        deep_merge(&mut t, &json!({"+x": [1]}), true);
        assert_eq!(t, json!({"x": [1]}));
        deep_merge(&mut t, &json!({"x+": [2]}), true);
        assert_eq!(t, json!({"x": [1, 2]}));
    }
}
