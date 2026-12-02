//! age 加解密的 Rust 实现，语义对照 `src/main/utils/age.ts`（使用 `age` crate）。
//!
//! L1 part D 需要 age 解密（订阅下载 / profile 解析 / override 解析）。加密与密钥生成
//! 仍由 Node（gistApi）承担，尚未迁入，故这里只提供解密路径会用到的函数。

const AGE_ARMOR_HEADER: &str = "-----BEGIN AGE ENCRYPTED FILE-----";

fn trim_bom(content: &str) -> &str {
    content.trim_start_matches('\u{feff}')
}

/// `isAgeArmored`：去掉 BOM 和前导空白后以 age armor 头开头。
pub fn is_age_armored(content: &str) -> bool {
    trim_bom(content).trim_start().starts_with(AGE_ARMOR_HEADER)
}

/// `parseAgeSecretKeys`：按空白/逗号切分，只保留 `AGE-SECRET-KEY-1` / `AGE-SECRET-KEY-PQ-1`。
pub fn parse_age_secret_keys(secret_key: &str) -> Vec<String> {
    if secret_key.is_empty() {
        return Vec::new();
    }
    secret_key
        .split(|c: char| c.is_whitespace() || c == ',')
        .map(|p| p.trim().to_string())
        .filter(|p| p.starts_with("AGE-SECRET-KEY-1") || p.starts_with("AGE-SECRET-KEY-PQ-1"))
        .collect()
}

/// `parseAgeRecipients`：按空白/逗号切分，只保留 `age1` 前缀的 recipient。
/// （加密路径由 Node gistApi 承担，当前未用；保留以便后续迁移。）
#[allow(dead_code)]
pub fn parse_age_recipients(recipient: &str) -> Vec<String> {
    if recipient.is_empty() {
        return Vec::new();
    }
    recipient
        .split(|c: char| c.is_whitespace() || c == ',')
        .map(|p| p.trim().to_string())
        .filter(|p| p.starts_with("age1"))
        .collect()
}

/// 把多个 identity 都解析为 `Box<dyn age::Identity>`。
fn parse_identities(secret_key: &str) -> Vec<Box<dyn age::Identity>> {
    let mut boxed: Vec<Box<dyn age::Identity>> = Vec::new();
    for id in parse_age_secret_keys(secret_key) {
        if id.starts_with("AGE-SECRET-KEY-PQ-1") {
            if let Ok(i) = id.parse::<age::pq::Identity>() {
                boxed.push(Box::new(i));
            }
        } else if let Ok(i) = id.parse::<age::x25519::Identity>() {
            boxed.push(Box::new(i));
        }
    }
    boxed
}

/// `encryptAgeContent`：用 recipient 列表加密并用 armor 输出（对照 `src/main/utils/age.ts`）。
#[allow(deprecated)]
pub fn encrypt_age_content(content: &str, recipient: &str, label: &str) -> Result<String, String> {
    let recipients = parse_age_recipients(recipient);
    if recipients.is_empty() {
        return Err(format!("Age encrypted {label} requires an age recipient"));
    }

    // 把每个 recipient 字符串解析为 age::x25519::Recipient。
    let parsed: Result<Vec<age::x25519::Recipient>, String> = recipients
        .iter()
        .map(|r| {
            r.parse::<age::x25519::Recipient>()
                .map_err(|e| format!("Failed to encrypt age {label}: invalid recipient: {e}"))
        })
        .collect();
    let parsed = parsed?;
    let refs: Vec<&dyn age::Recipient> = parsed.iter().map(|r| r as &dyn age::Recipient).collect();

    let encryptor = age::Encryptor::with_recipients(refs.into_iter())
        .map_err(|e| format!("Failed to encrypt age {label}: {e}"))?;

    use std::io::Write;
    let mut out = Vec::new();
    let mut writer = encryptor
        .wrap_output(
            age::armor::ArmoredWriter::wrap_output(&mut out, age::armor::Format::AsciiArmor)
                .map_err(|e| format!("Failed to encrypt age {label}: {e}"))?,
        )
        .map_err(|e| format!("Failed to encrypt age {label}: {e}"))?;
    writer
        .write_all(content.as_bytes())
        .map_err(|e| format!("Failed to encrypt age {label}: {e}"))?;
    let armor = writer
        .finish()
        .map_err(|e| format!("Failed to encrypt age {label}: {e}"))?;
    armor
        .finish()
        .map_err(|e| format!("Failed to encrypt age {label}: {e}"))?;

    String::from_utf8(out).map_err(|e| format!("Failed to encrypt age {label}: {e}"))
}

/// `decryptAgeContent`：非 armored 原样返回；否则用 age identity 解密。
pub fn decrypt_age_content(content: &str, secret_key: &str, label: &str) -> Result<String, String> {
    if !is_age_armored(content) {
        return Ok(content.to_string());
    }

    let boxed = parse_identities(secret_key);
    if boxed.is_empty() {
        return Err(format!("Age encrypted {label} requires an age secret key"));
    }

    let reader = content.as_bytes();
    let decryptor = age::Decryptor::new(age::armor::ArmoredReader::new(reader))
        .map_err(|e| format!("Failed to decrypt age {label}: {e}"))?;
    let identities: Vec<&dyn age::Identity> = boxed.iter().map(|b| b.as_ref()).collect();
    let readable = decryptor
        .decrypt(identities.into_iter())
        .map_err(|e| format!("Failed to decrypt age {label}: {e}"))?;

    use std::io::Read;
    let mut out = String::new();
    let mut r = readable;
    r.read_to_string(&mut out)
        .map_err(|e| format!("Failed to decrypt age {label}: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_age_armored_header() {
        assert!(!is_age_armored("proxies: []"));
        assert!(is_age_armored("-----BEGIN AGE ENCRYPTED FILE-----\n..."));
        assert!(is_age_armored("\u{feff}-----BEGIN AGE ENCRYPTED FILE-----"));
        assert!(is_age_armored("  \n  -----BEGIN AGE ENCRYPTED FILE-----"));
    }

    #[test]
    fn parses_age_secret_keys() {
        assert!(parse_age_secret_keys("").is_empty());
        let keys =
            parse_age_secret_keys("AGE-SECRET-KEY-1AAAA not-a-key\nAGE-SECRET-KEY-PQ-1BBBB extra");
        assert_eq!(
            keys,
            vec!["AGE-SECRET-KEY-1AAAA", "AGE-SECRET-KEY-PQ-1BBBB"]
        );
        // 逗号分隔
        assert_eq!(
            parse_age_secret_keys("AGE-SECRET-KEY-1AAAA, AGE-SECRET-KEY-1BBBB"),
            vec!["AGE-SECRET-KEY-1AAAA", "AGE-SECRET-KEY-1BBBB"]
        );
    }

    #[test]
    fn parses_age_recipients() {
        assert!(parse_age_recipients("").is_empty());
        assert_eq!(
            parse_age_recipients("age1abc age1def not-a-recipient"),
            vec!["age1abc", "age1def"]
        );
    }

    #[test]
    fn decrypt_passthrough_for_non_armored() {
        assert_eq!(
            decrypt_age_content("proxies: []", "", "profile").unwrap(),
            "proxies: []"
        );
    }

    #[test]
    #[allow(deprecated)]
    fn encrypt_then_decrypt_roundtrip() {
        use age::secrecy::ExposeSecret as _;
        let identity = age::x25519::Identity::generate();
        let recipient = identity.to_public().to_string();
        let secret = identity.to_string();
        let secret_str = secret.expose_secret();

        let armored = encrypt_age_content("proxies: []", &recipient, "config").unwrap();
        assert!(is_age_armored(&armored));
        let decrypted = decrypt_age_content(&armored, secret_str, "config").unwrap();
        assert_eq!(decrypted, "proxies: []");
    }

    #[test]
    fn encrypt_requires_a_recipient() {
        let err = encrypt_age_content("x", "", "config").unwrap_err();
        assert!(err.contains("requires an age recipient"), "{err}");
    }

    #[test]
    fn decrypt_requires_secret_key_for_armored() {
        let err = decrypt_age_content(
            "-----BEGIN AGE ENCRYPTED FILE-----\nZm9v\n-----END AGE ENCRYPTED FILE-----\n",
            "",
            "profile",
        )
        .unwrap_err();
        assert!(err.contains("requires an age secret key"), "{err}");
    }
}
