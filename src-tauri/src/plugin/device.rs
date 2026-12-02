//! 设备密钥与请求签名，语义对照 `src/main/resolve/plugin/device.ts`。
//!
//! 采用 Ed25519：私钥存 raw 32-byte seed（base64），公钥存 raw 32-byte（base64），
//! 与 TS 的 PKCS#8 / JWK 导出保持一致。签名输入按 spec §7 的规范字节布局拼接。

use base64::Engine as _;
use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};

pub const OP_CONFIG: u8 = 1;
pub const OP_REVOKE: u8 = 2;

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

pub struct DeviceKeys {
    pub device_id: String,
    /// raw 32-byte seed, base64
    pub priv_key_b64: String,
    /// raw 32-byte public key, base64
    pub pub_key_b64: String,
}

fn b64_encode(bytes: &[u8]) -> String {
    B64.encode(bytes)
}

fn b64_decode(s: &str) -> Result<Vec<u8>, String> {
    B64.decode(s).map_err(|e| e.to_string())
}

/// `generateDevice`：UUIDv4 deviceId + Ed25519 密钥对。
pub fn generate_device() -> Result<DeviceKeys, String> {
    let device_id = uuid::Uuid::new_v4().to_string();
    let mut seed = [0u8; 32];
    getrandom::getrandom(&mut seed).map_err(|e| e.to_string())?;
    let signing = SigningKey::from_bytes(&seed);
    let verifying = signing.verifying_key();
    Ok(DeviceKeys {
        device_id,
        priv_key_b64: b64_encode(&seed),
        pub_key_b64: b64_encode(verifying.as_bytes()),
    })
}

/// `buildSignInput`：`"CPX2" | op | len(deviceId) | deviceId | len(nonceId) | nonceId | nonce | u64be(ts)`。
pub fn build_sign_input(
    op: u8,
    device_id: &str,
    nonce_id: &str,
    nonce: &[u8],
    ts: i64,
) -> Result<Vec<u8>, String> {
    let did = device_id.as_bytes();
    let nid = nonce_id.as_bytes();
    if did.len() > 255 || nid.len() > 255 {
        return Err("deviceId/nonceId too long".to_string());
    }
    let mut out = Vec::with_capacity(4 + 1 + 1 + did.len() + 1 + nid.len() + nonce.len() + 8);
    out.extend_from_slice(b"CPX2");
    out.push(op);
    out.push(did.len() as u8);
    out.extend_from_slice(did);
    out.push(nid.len() as u8);
    out.extend_from_slice(nid);
    out.extend_from_slice(nonce);
    let ts_u = ts.max(0) as u64;
    out.extend_from_slice(&ts_u.to_be_bytes());
    Ok(out)
}

/// `signRequest`：用 raw seed 签 Ed25519，返回标准 base64 签名。
pub fn sign_request(priv_key_b64: &str, input: &[u8]) -> Result<String, String> {
    let seed = b64_decode(priv_key_b64)?;
    if seed.len() != 32 {
        return Err("invalid device private key".to_string());
    }
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&seed);
    let signing = SigningKey::from_bytes(&arr);
    Ok(b64_encode(&signing.sign(input).to_bytes()))
}

/// `verifyRequest`：用 raw 公钥验 Ed25519。（TS 导出、测试与自校验用）
#[allow(dead_code)]
pub fn verify_request(pub_key_b64: &str, input: &[u8], sig_b64: &str) -> bool {
    let Ok(pk) = b64_decode(pub_key_b64) else {
        return false;
    };
    if pk.len() != 32 {
        return false;
    }
    let Ok(sig) = b64_decode(sig_b64) else {
        return false;
    };
    let sig_arr: [u8; 64] = match sig.try_into() {
        Ok(a) => a,
        Err(_) => return false,
    };
    let mut pk_arr = [0u8; 32];
    pk_arr.copy_from_slice(&pk);
    let Ok(vk) = VerifyingKey::from_bytes(&pk_arr) else {
        return false;
    };
    let sig = ed25519_dalek::Signature::from_bytes(&sig_arr);
    vk.verify(input, &sig).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Vector {
        op: u8,
        #[serde(rename = "deviceId")]
        device_id: String,
        #[serde(rename = "nonceId")]
        nonce_id: String,
        #[serde(rename = "privSeedB64")]
        priv_seed_b64: String,
        #[serde(rename = "pubKeyB64")]
        pub_key_b64: String,
        #[serde(rename = "nonceB64")]
        nonce_b64: String,
        ts: i64,
        #[serde(rename = "inputHex")]
        input_hex: String,
        #[serde(rename = "sigB64")]
        sig_b64: String,
    }

    fn hex(v: &[u8]) -> String {
        v.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn generates_uuid_and_32byte_keys() {
        let d = generate_device().unwrap();
        assert!(uuid::Uuid::parse_str(&d.device_id).is_ok());
        assert_eq!(d.device_id.split('-').count(), 5);
        assert_eq!(b64_decode(&d.priv_key_b64).unwrap().len(), 32);
        assert_eq!(b64_decode(&d.pub_key_b64).unwrap().len(), 32);
    }

    #[test]
    fn sign_verify_roundtrip() {
        let d = generate_device().unwrap();
        let nonce = [7u8; 32];
        let input = build_sign_input(OP_CONFIG, &d.device_id, "n1", &nonce, 1700000000000).unwrap();
        let sig = sign_request(&d.priv_key_b64, &input).unwrap();
        assert_eq!(b64_decode(&sig).unwrap().len(), 64);
        assert!(verify_request(&d.pub_key_b64, &input, &sig));
    }

    #[test]
    fn verify_fails_on_tampered_input() {
        let d = generate_device().unwrap();
        let nonce = [7u8; 32];
        let a = build_sign_input(OP_CONFIG, &d.device_id, "n1", &nonce, 1700000000000).unwrap();
        let b = build_sign_input(OP_REVOKE, &d.device_id, "n1", &nonce, 1700000000000).unwrap();
        let sig = sign_request(&d.priv_key_b64, &a).unwrap();
        assert!(!verify_request(&d.pub_key_b64, &b, &sig));
    }

    #[test]
    fn builds_canonical_input_deterministically() {
        let nonce = [0xabu8; 32];
        let input = build_sign_input(OP_CONFIG, "dev", "nid", &nonce, 1).unwrap();
        assert_eq!(hex(&input[..4]), "43505832".to_string());
        assert_eq!(input[4], 1);
        // len+deviceId
        assert_eq!(input[5], 3);
        assert_eq!(&input[6..9], b"dev" as &[u8]);
        // len+nonceId
        assert_eq!(input[9], 3);
        assert_eq!(&input[10..13], b"nid" as &[u8]);
        assert_eq!(&input[13..45], &nonce);
        assert_eq!(&input[45..53], &[0, 0, 0, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn reproduces_cross_language_sign_vectors() {
        let fix = include_str!("__fixtures__/sign-vectors.json");
        let vectors: Vec<Vector> = serde_json::from_str(fix).unwrap();
        assert!(!vectors.is_empty());
        for v in vectors {
            let nonce = b64_decode(&v.nonce_b64).unwrap();
            let input = build_sign_input(v.op, &v.device_id, &v.nonce_id, &nonce, v.ts).unwrap();
            assert_eq!(hex(&input), v.input_hex);
            assert_eq!(sign_request(&v.priv_seed_b64, &input).unwrap(), v.sig_b64);
            assert!(verify_request(&v.pub_key_b64, &input, &v.sig_b64));
        }
    }
}
