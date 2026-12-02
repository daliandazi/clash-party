//! 插件 vault 的加密存取，语义对照 `src/main/resolve/plugin/vault.ts`。
//!
//! 与 Electron safeStorage（Node shim 里是明文）不同，Rust 用 XChaCha20-Poly1305：
//! - 密钥 32 字节存系统钥匙串（keyring，service `party.mihomo.app`，account `plugin-vault-key`），
//!   首次使用时生成；
//! - 文件格式 `CPV1`(magic 4B) + nonce(24B) + ciphertext+tag，写入 `data/plugin-vault/{id}.bin`（0600，原子写）；
//! - 读取时若不是 `CPV1`，尝试按旧版 Node shim 的明文 UTF-8 JSON 解析，成功则回写加密；
//! - 其它情况（密钥缺失/解密失败/结构非法）映射为 TS 的 `unavailable`/`invalid`（由调用方标 needs-reauth），
//!   绝不删除文件；
//! - 钥匙串不可用（如无 secret service 的 Linux）时降级为明文 JSON（0600），与当前行为一致。
//!
//! 密钥提供者抽成 trait（`KeyProvider`）：生产走 keyring，测试用内存实现，不碰真实钥匙串。

use std::path::{Path, PathBuf};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};

use super::gateway_url::{is_valid_endpoint_path, parse_gateway_origin};

pub const KEYRING_SERVICE: &str = "party.mihomo.app";
pub const KEYRING_ACCOUNT: &str = "plugin-vault-key";
const MAGIC: &[u8; 4] = b"CPV1";
const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;

#[derive(Debug, Clone, PartialEq)]
pub enum VaultReadResult {
    Ok { vault: serde_json::Value },
    Missing,
    Invalid,
    Unavailable,
}

#[derive(Debug)]
pub struct VaultUnavailableError;

impl std::fmt::Display for VaultUnavailableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Plugin vault is temporarily unavailable")
    }
}

impl std::error::Error for VaultUnavailableError {}

/// 密钥提供者：生产实现走 keyring，测试用内存实现。
pub trait KeyProvider: Send + Sync {
    /// 取 32 字节密钥；缺失/不可用返回 None。
    fn get_key(&self) -> Option<Vec<u8>>;
    /// 写入 32 字节密钥；成功返回 true。
    fn set_key(&self, key: &[u8]) -> bool;
}

/// 生产实现：keyring。
pub struct KeyringProvider;

impl KeyProvider for KeyringProvider {
    fn get_key(&self) -> Option<Vec<u8>> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT).ok()?;
        match entry.get_password() {
            Ok(b64) => decode_b64_key(&b64),
            Err(_) => None,
        }
    }
    fn set_key(&self, key: &[u8]) -> bool {
        let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT) else {
            return false;
        };
        let b64 = encode_b64(key);
        entry.set_password(&b64).is_ok()
    }
}

fn encode_b64(bytes: &[u8]) -> String {
    base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes)
}

fn decode_b64(s: &str) -> Result<Vec<u8>, String> {
    base64::Engine::decode(&base64::engine::general_purpose::STANDARD, s).map_err(|e| e.to_string())
}

fn decode_b64_key(s: &str) -> Option<Vec<u8>> {
    let v = decode_b64(s).ok()?;
    (v.len() == KEY_LEN).then_some(v)
}

/// `isValidVault`：解密出明文后的结构校验（私钥 32B、deviceId UUIDv4、网关 https origin、端点相对 path）。
pub fn is_valid_vault(v: &serde_json::Value) -> bool {
    let Some(o) = v.as_object() else {
        return false;
    };
    let Some(priv_key) = o.get("devicePrivKey").and_then(|v| v.as_str()) else {
        return false;
    };
    if decode_b64(priv_key).map(|b| b.len() != 32).unwrap_or(true) {
        return false;
    }
    let Some(device_id) = o.get("deviceId").and_then(|v| v.as_str()) else {
        return false;
    };
    if !is_uuid_v4(device_id) {
        return false;
    }
    let Some(g) = o.get("gateway").and_then(|v| v.as_object()) else {
        return false;
    };
    if g.get("gateway")
        .and_then(|v| v.as_str())
        .and_then(parse_gateway_origin)
        .is_none()
    {
        return false;
    }
    let Some(e) = g.get("endpoints").and_then(|v| v.as_object()) else {
        return false;
    };
    for k in ["enroll", "challenge", "config", "revoke"] {
        if e.get(k)
            .and_then(|v| v.as_str())
            .map(|s| !is_valid_endpoint_path(s))
            .unwrap_or(true)
        {
            return false;
        }
    }
    true
}

/// 手写 UUIDv4 校验（等价于 TS 正则 `^[0-9a-f]{8}-[0-9a-f]{4}-4...-[89ab]...$`）。
fn is_uuid_v4(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 36 {
        return false;
    }
    if b[8] != b'-' || b[13] != b'-' || b[18] != b'-' || b[23] != b'-' {
        return false;
    }
    if b[14] != b'4' || !matches!(b[19], b'8' | b'9' | b'a' | b'b') {
        return false;
    }
    b.iter().enumerate().all(|(i, c)| {
        if [8usize, 13, 18, 23].contains(&i) {
            *c == b'-'
        } else {
            c.is_ascii_hexdigit()
        }
    })
}

/// 加密封装：`CPV1` + nonce + ciphertext（AAD = MAGIC）。
fn encrypt(key: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|e| e.to_string())?;
    let mut nonce_bytes = [0u8; NONCE_LEN];
    getrandom::getrandom(&mut nonce_bytes).map_err(|e| e.to_string())?;
    let nonce = XNonce::from(nonce_bytes);
    let ct = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad: MAGIC,
            },
        )
        .map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(MAGIC.len() + NONCE_LEN + ct.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce_bytes);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// 解密 `CPV1` 格式；返回明文或错误。
fn decrypt(key: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < MAGIC.len() + NONCE_LEN + 16 || data[..MAGIC.len()] != *MAGIC {
        return Err("not CPV1".to_string());
    }
    let cipher = XChaCha20Poly1305::new_from_slice(key).map_err(|e| e.to_string())?;
    let nonce = XNonce::try_from(&data[MAGIC.len()..MAGIC.len() + NONCE_LEN])
        .map_err(|_| "bad nonce".to_string())?;
    let ct = &data[MAGIC.len() + NONCE_LEN..];
    cipher
        .decrypt(
            &nonce,
            Payload {
                msg: ct,
                aad: MAGIC,
            },
        )
        .map_err(|e| e.to_string())
}

fn vault_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("plugin-vault")
}

fn vault_path(data_dir: &Path, id: &str) -> Result<PathBuf, String> {
    crate::paths::validate_id(id)?;
    Ok(vault_dir(data_dir).join(format!("{id}.bin")))
}

/// 取或生成 32 字节密钥；keyring 不可用返回 None（降级明文）。
fn ensure_key(provider: &dyn KeyProvider) -> Option<Vec<u8>> {
    if let Some(k) = provider.get_key() {
        return Some(k);
    }
    let mut key = [0u8; KEY_LEN];
    if getrandom::getrandom(&mut key).is_err() {
        return None;
    }
    if provider.set_key(&key) {
        Some(key.to_vec())
    } else {
        None
    }
}

/// `isVaultPersistent`：钥匙串可用（能读写密钥）。
pub fn is_vault_persistent(provider: &dyn KeyProvider) -> bool {
    if provider.get_key().is_some() {
        return true;
    }
    let mut key = [0u8; KEY_LEN];
    if getrandom::getrandom(&mut key).is_err() {
        return false;
    }
    provider.set_key(&key)
}

/// `ensureVaultWritable`：预检实际加密可用，否则 VaultUnavailableError。
pub fn ensure_vault_writable(provider: &dyn KeyProvider) -> Result<(), VaultUnavailableError> {
    if is_vault_persistent(provider) {
        Ok(())
    } else {
        Err(VaultUnavailableError)
    }
}

/// `hasVaultMaterial`：只看文件是否存盘（不碰钥匙串）。
pub fn has_vault_material(data_dir: &Path, id: &str) -> bool {
    vault_path(data_dir, id)
        .map(|p| p.exists())
        .unwrap_or(false)
}

fn write_file_0600(path: &Path, bytes: &[u8]) -> Result<(), String> {
    crate::fsutil::atomic_write(path, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// `writeVault` 核心（可注入 provider）。
pub async fn write_vault_with(
    provider: &dyn KeyProvider,
    data_dir: &Path,
    id: &str,
    vault: &serde_json::Value,
) -> Result<(), String> {
    let path = vault_path(data_dir, id)?;
    let plaintext = serde_json::to_string(vault).map_err(|e| e.to_string())?;
    let bytes = match ensure_key(provider) {
        Some(key) => encrypt(&key, plaintext.as_bytes())?,
        None => {
            log::warn!("[PluginVault] keyring unavailable; writing plaintext vault {id}");
            plaintext.into_bytes()
        }
    };
    let dir = vault_dir(data_dir);
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        write_file_0600(&path, &bytes)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// `writeVault`（生产 provider）。
pub async fn write_vault(
    data_dir: &Path,
    id: &str,
    vault: &serde_json::Value,
) -> Result<(), String> {
    write_vault_with(&KeyringProvider, data_dir, id, vault).await
}

fn parse_and_validate(plaintext: &[u8]) -> VaultReadResult {
    match serde_json::from_str::<serde_json::Value>(std::str::from_utf8(plaintext).unwrap_or("")) {
        Ok(v) if is_valid_vault(&v) => VaultReadResult::Ok { vault: v },
        _ => VaultReadResult::Invalid,
    }
}

/// `readVault` 核心（可注入 provider）：密文优先，旧明文兜底，失败不删文件。
pub async fn read_vault_with(
    provider: &dyn KeyProvider,
    data_dir: &Path,
    id: &str,
) -> VaultReadResult {
    let path = match vault_path(data_dir, id) {
        Ok(p) => p,
        Err(_) => return VaultReadResult::Invalid,
    };
    let Ok(bytes) = tokio::fs::read(&path).await else {
        return VaultReadResult::Missing;
    };

    // CPV1 加密格式
    if bytes.len() >= MAGIC.len() && bytes[..MAGIC.len()] == *MAGIC {
        let Some(key) = ensure_key(provider) else {
            return VaultReadResult::Unavailable;
        };
        let Ok(plaintext) = decrypt(&key, &bytes) else {
            return VaultReadResult::Invalid; // 密钥错误/密文损坏
        };
        return parse_and_validate(&plaintext);
    }

    // 旧版明文 UTF-8 JSON（Node shim 行为）：成功则回写加密（best-effort）。
    if let Ok(text) = std::str::from_utf8(&bytes)
        && let Ok(parsed) = serde_json::from_str::<serde_json::Value>(text)
        && is_valid_vault(&parsed)
    {
        let dir = data_dir.to_path_buf();
        let id_owned = id.to_string();
        let for_reecrypt = parsed.clone();
        let _ = tokio::spawn(async move {
            let _ = write_vault(&dir, &id_owned, &for_reecrypt).await;
        })
        .await;
        return VaultReadResult::Ok { vault: parsed };
    }
    VaultReadResult::Invalid
}

/// `readVault`（生产 provider）。
pub async fn read_vault(data_dir: &Path, id: &str) -> VaultReadResult {
    read_vault_with(&KeyringProvider, data_dir, id).await
}

/// `removeVault`：删除文件（不碰钥匙串，force 语义）。
pub async fn remove_vault(data_dir: &Path, id: &str) -> Result<(), String> {
    let path = vault_path(data_dir, id)?;
    let _ = tokio::fs::remove_file(&path).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MemProvider(std::sync::Mutex<Option<Vec<u8>>>);

    impl KeyProvider for MemProvider {
        fn get_key(&self) -> Option<Vec<u8>> {
            self.0.lock().ok()?.clone()
        }
        fn set_key(&self, key: &[u8]) -> bool {
            if let Ok(mut g) = self.0.lock() {
                *g = Some(key.to_vec());
                true
            } else {
                false
            }
        }
    }

    /// 初始不持钥、可用。
    fn mem() -> MemProvider {
        MemProvider(std::sync::Mutex::new(None))
    }

    fn sample_vault() -> serde_json::Value {
        serde_json::json!({
            "devicePrivKey": encode_b64(&[1u8; 32]),
            "deviceId": "11111111-1111-4111-8111-111111111111",
            "gateway": {
                "gateway": "https://gw.front.com",
                "endpoints": {
                    "enroll": "/enroll",
                    "challenge": "/challenge",
                    "config": "/config",
                    "revoke": "/revoke"
                }
            }
        })
    }

    #[test]
    fn encrypt_decrypt_roundtrip() {
        let key = vec![7u8; KEY_LEN];
        let ct = encrypt(&key, b"hello").unwrap();
        assert_eq!(&ct[..4], MAGIC);
        assert_eq!(decrypt(&key, &ct).unwrap(), b"hello");
    }

    #[test]
    fn decrypt_wrong_key_fails() {
        let ct = encrypt(&[1u8; 32], b"secret").unwrap();
        assert!(decrypt(&[2u8; 32], &ct).is_err());
    }

    #[test]
    fn decrypt_corrupted_input_fails() {
        let key = vec![1u8; KEY_LEN];
        let mut ct = encrypt(&key, b"secret").unwrap();
        let n = ct.len();
        ct[n - 1] ^= 0xff;
        assert!(decrypt(&key, &ct).is_err());
        assert!(decrypt(&key, b"not-cpv1").is_err());
    }

    #[test]
    fn validates_vault_structure() {
        assert!(is_valid_vault(&sample_vault()));
        let mut bad = sample_vault();
        bad["devicePrivKey"] = serde_json::json!("short");
        assert!(!is_valid_vault(&bad));
        let mut bad2 = sample_vault();
        bad2["deviceId"] = serde_json::json!("not-a-uuid");
        assert!(!is_valid_vault(&bad2));
        let mut bad3 = sample_vault();
        bad3["gateway"]["gateway"] = serde_json::json!("https://localhost");
        assert!(!is_valid_vault(&bad3));
        let mut bad4 = sample_vault();
        bad4["gateway"]["endpoints"]["config"] = serde_json::json!("//evil/cfg");
        assert!(!is_valid_vault(&bad4));
    }

    #[test]
    fn uuid_v4_matching() {
        assert!(is_uuid_v4("11111111-1111-4111-8111-111111111111"));
        assert!(is_uuid_v4("22222222-2222-4222-8222-222222222222"));
        assert!(!is_uuid_v4("11111111-1111-4111-1111-111111111111")); // var nibble 非 8/9/ab
        assert!(!is_uuid_v4("not-a-uuid"));
        assert!(!is_uuid_v4(""));
    }

    #[tokio::test]
    async fn encrypted_roundtrip_through_file_with_mem_provider() {
        let provider = mem();
        let dir = tempfile::tempdir().unwrap();
        write_vault_with(&provider, dir.path(), "p1", &sample_vault())
            .await
            .unwrap();
        // 文件存在且以 CPV1 开头
        let path = dir.path().join("plugin-vault/p1.bin");
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..4], MAGIC);
        // 读回解析成功且字段一致
        match read_vault_with(&provider, dir.path(), "p1").await {
            VaultReadResult::Ok { vault } => {
                assert_eq!(vault["deviceId"], "11111111-1111-4111-8111-111111111111");
            }
            other => panic!("expected ok, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn read_legacy_plaintext_and_reecrypt() {
        let provider = mem();
        let dir = tempfile::tempdir().unwrap();
        let vdir = dir.path().join("plugin-vault");
        std::fs::create_dir_all(&vdir).unwrap();
        // 旧 Node shim 明文格式
        let path = vdir.join("p2.bin");
        std::fs::write(&path, serde_json::to_string(&sample_vault()).unwrap()).unwrap();
        match read_vault_with(&provider, dir.path(), "p2").await {
            VaultReadResult::Ok { vault } => {
                assert_eq!(vault["deviceId"], "11111111-1111-4111-8111-111111111111");
            }
            other => panic!("expected ok, got {other:?}"),
        }
        // 回写加密后文件应以 CPV1 开头
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[..4], MAGIC);
    }

    #[tokio::test]
    async fn wrong_key_detected_as_invalid_no_delete() {
        let provider = mem();
        let dir = tempfile::tempdir().unwrap();
        write_vault_with(&provider, dir.path(), "p3", &sample_vault())
            .await
            .unwrap();
        let path = dir.path().join("plugin-vault/p3.bin");
        let before = std::fs::read(&path).unwrap();

        // 用一把不同的钥匙串 provider（密钥已存在且与写时不同）
        let other = MemProvider(std::sync::Mutex::new(Some(vec![9u8; KEY_LEN])));
        assert_eq!(
            read_vault_with(&other, dir.path(), "p3").await,
            VaultReadResult::Invalid
        );
        // 文件未删
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[tokio::test]
    async fn missing_vault_and_remove() {
        let provider = mem();
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            read_vault_with(&provider, dir.path(), "nope").await,
            VaultReadResult::Missing
        );
        // remove 不报错、文件消失
        write_vault_with(&provider, dir.path(), "p4", &sample_vault())
            .await
            .unwrap();
        remove_vault(dir.path(), "p4").await.unwrap();
        assert!(!dir.path().join("plugin-vault/p4.bin").exists());
    }
}
