//! YAML 读写，语义对照 `src/main/utils/yaml.ts`。
//!
//! `parse` 先把裸的 `short-id:` 标量值加引号，避免 `yaml` 库把某些值解析成非字符串。
//! `stringify` 用 `serde_yaml_ng` 把 `serde_json::Value` 序列化为 YAML。

use serde_json::Value;

/// 与 TS 的 `short-id` 预处理一致：把裸的 `short-id:` 标量加引号，避免被解析成
/// 非字符串（如 `1234` -> "1234"）。语义对照 `yaml.ts` 的正则：
/// `(^|\{|,)(\s*short-id:\s*)(?!['"]|null\b|Null\b|NULL\b|~)([^"'\s,}\n]+)`。
fn preprocess_short_id(content: &str) -> String {
    let bytes = content.as_bytes();
    let mut out = String::with_capacity(content.len() + 16);
    let mut i = 0;

    while i < content.len() {
        // 在剩余内容里找下一个 "short-id:"
        let Some(rel) = content[i..].find("short-id:") else {
            out.push_str(&content[i..]);
            break;
        };
        let key_start = i + rel;
        let colon = key_start + "short-id".len(); // 位置在冒号

        // 前缀校验：跳到 key_start，往前跳过水平空白，前缀必须是行首 / '{' / ','
        let mut before = key_start;
        while before > 0 {
            let c = bytes[before - 1] as char;
            if c == ' ' || c == '\t' || c == '\r' {
                before -= 1;
            } else {
                break;
            }
        }
        let prefix_ok = before == 0 || matches!(bytes[before - 1], b'{' | b',' | b'\n');

        if !prefix_ok {
            out.push_str(&content[i..=colon]);
            i = colon + 1;
            continue;
        }

        // 值区域：跳过空白
        let mut value_start = colon + 1;
        while value_start < content.len() {
            let c = bytes[value_start] as char;
            if c == ' ' || c == '\t' {
                value_start += 1;
            } else {
                break;
            }
        }

        // 判断值是否需要加引号
        let do_quote = if value_start >= content.len() {
            false
        } else {
            let c0 = bytes[value_start] as char;
            if c0 == '\'' || c0 == '"' || c0 == '~' {
                false
            } else {
                // null / Null / NULL 字面量（词边界）不加引号
                let is_null_literal = ["null", "Null", "NULL"].iter().any(|w| {
                    content[value_start..].starts_with(w)
                        && !is_word_char_after(content, value_start + w.len())
                });
                !is_null_literal
            }
        };

        if !do_quote {
            out.push_str(&content[i..value_start]);
            i = value_start;
            continue;
        }

        // 找到 value token 的结束：直到引号/空白/逗号/}/换行
        let mut value_end = value_start;
        while value_end < content.len() {
            let c = bytes[value_end] as char;
            if c == '\''
                || c == '"'
                || c == ','
                || c == '}'
                || c == '\n'
                || c == '\r'
                || c == ' '
                || c == '\t'
            {
                break;
            }
            value_end += 1;
        }

        // 输出：key 部分 + "value"
        out.push_str(&content[i..value_start]);
        out.push('"');
        out.push_str(&content[value_start..value_end]);
        out.push('"');
        i = value_end;
    }
    out
}

fn is_word_char_after(content: &str, pos: usize) -> bool {
    content
        .as_bytes()
        .get(pos)
        .map(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .unwrap_or(false)
}

/// 解析 YAML 为 `serde_json::Value`（保留非 object 的结果，如标量/数组）。
/// 与 `parse` 相同但不会把非 object 折叠成 `{}`。
///
/// TS 用 `yaml.parse(content, { merge: true })` 开启 `<<` 合并键语义，这里先解析成
/// `serde_yaml_ng::Value` 并 `apply_merge` 再转回 JSON，保持一致。
pub fn parse_raw(content: &str) -> Value {
    parse_raw_result(content).unwrap_or_else(|_| Value::Object(Default::default()))
}

/// 解析 YAML，解析失败（语法错误）时返回 `Err`，供需要区分「空/非法 YAML」的调用方使用。
/// 空内容或 `null`/标量解析成功（返回非 object 值），与 TS `yaml.parse` 一致。
pub fn parse_raw_result(content: &str) -> Result<Value, String> {
    let processed = preprocess_short_id(content);
    let mut yaml: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&processed).map_err(|e| format!("YAML parse error: {e}"))?;
    let _ = yaml.apply_merge();
    serde_json::to_value(yaml).map_err(|e| e.to_string())
}

/// 解析 YAML 为 `serde_json::Value`。解析失败或空内容返回 `{}`。
/// `short-id` 的值会被加引号处理，与 TS `parse` 完全一致。
pub fn parse(content: &str) -> Value {
    let parsed = parse_raw(content);
    if parsed.is_object() {
        parsed
    } else {
        Value::Object(Default::default())
    }
}

/// 把 `serde_json::Value` 序列化为 YAML 字符串。
pub fn stringify(value: &Value) -> String {
    serde_yaml_ng::to_string(value).unwrap_or_else(|_| "{}\n".to_string())
}

/// 与 `yaml.ts` 的 `stringify(content)` 一样：`JSON.stringify(undefined)` 会返回 undefined，
/// 但这里的输入始终是 Value，故没有 undefined 的情况。
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_empty_and_scalar_yaml() {
        assert_eq!(parse(""), json!({}));
        assert_eq!(parse("null"), json!({}));
        assert_eq!(parse("123"), json!({}));
    }

    #[test]
    fn parse_raw_preserves_non_object_values() {
        // parse 折叠非 object 为 {}，但 parse_raw 保留标量，供订阅校验区分非法 YAML
        assert_eq!(
            parse_raw("just a string"),
            Value::String("just a string".to_string())
        );
        assert_eq!(parse_raw("123"), json!(123));
        assert!(parse_raw("proxies: []").is_object());
    }

    #[test]
    fn parses_basic_mapping() {
        let v = parse("a: 1\nb: hello\nc:\n  - x\n  - y\n");
        assert_eq!(v["a"], 1);
        assert_eq!(v["b"], "hello");
        assert_eq!(v["c"], json!(["x", "y"]));
    }

    #[test]
    fn quotes_bare_short_id_values() {
        // 裸值被加引号，避免被解析成非字符串（如 1234 -> "1234"）
        let v = parse("proxies:\n  - name: a\n    short-id: 1234\n");
        assert_eq!(v["proxies"][0]["short-id"], "1234");

        // 已带引号的值保持不变
        let v = parse("proxies:\n  - short-id: \"abcd\"\n");
        assert_eq!(v["proxies"][0]["short-id"], "abcd");

        // null / ~ 不加引号（保持 null）
        let v = parse("a:\n  short-id: null\nb:\n  short-id: ~\n");
        assert!(v["a"]["short-id"].is_null());
        assert!(v["b"]["short-id"].is_null());
    }

    #[test]
    fn short_id_after_comma_brace() {
        // 行首、`{` 后、`,` 后三种位置
        let v = parse("a: {short-id: 42}\n");
        assert_eq!(v["a"]["short-id"], "42");
        let v = parse("short-id: abc\n");
        assert_eq!(v["short-id"], "abc");
    }

    #[test]
    fn stringify_roundtrips() {
        let v = json!({"a": 1, "b": ["x", "y"], "c": {"d": true}});
        let s = stringify(&v);
        assert!(s.contains("a: 1"));
        assert_eq!(parse(&s), v);
    }

    #[test]
    fn applies_merge_keys() {
        // TS yaml.parse(..., { merge: true }) 会展开 `<<: *anchor`
        let v = parse("base: &b { a: 1 }\next: { <<: *b, c: 2 }\n");
        assert_eq!(v["ext"], json!({"a": 1, "c": 2}));
    }
}
