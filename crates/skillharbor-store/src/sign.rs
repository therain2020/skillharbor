use std::path::Path;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use skillharbor_core::source::SourceRef;

use crate::{read_optional_json, write_json, StoreError};

#[derive(Clone)]
pub struct KeyPair {
    key: SigningKey,
}

impl KeyPair {
    pub fn generate() -> Self {
        Self {
            key: SigningKey::generate(&mut OsRng),
        }
    }

    pub fn public_base64(&self) -> String {
        STANDARD.encode(self.key.verifying_key().to_bytes())
    }

    pub fn secret_base64(&self) -> String {
        STANDARD.encode(self.key.to_bytes())
    }

    pub fn from_secret_base64(s: &str) -> Result<Self, StoreError> {
        let bytes = STANDARD
            .decode(s.trim())
            .map_err(|e| StoreError::InvalidInput(format!("invalid secret base64: {e}")))?;
        let arr: [u8; 32] = bytes.as_slice().try_into().map_err(|_| {
            StoreError::InvalidInput(format!("secret key must be 32 bytes, got {}", bytes.len()))
        })?;
        Ok(Self {
            key: SigningKey::from_bytes(&arr),
        })
    }

    pub fn sign_base64(&self, message: &str) -> String {
        let sig = self.key.sign(message.as_bytes());
        STANDARD.encode(sig.to_bytes())
    }
}

pub fn verify_base64(public_base64: &str, message: &str, sig_base64: &str) -> bool {
    let pub_bytes = match STANDARD.decode(public_base64.trim()) {
        Ok(b) => b,
        Err(_) => return false,
    };
    let pub_arr: [u8; 32] = match pub_bytes.as_slice().try_into() {
        Ok(a) => a,
        Err(_) => return false,
    };
    let verifying_key = match VerifyingKey::from_bytes(&pub_arr) {
        Ok(k) => k,
        Err(_) => return false,
    };
    let sig_bytes = match STANDARD.decode(sig_base64.trim()) {
        Ok(b) => b,
        Err(_) => return false,
    };
    let sig_arr: [u8; 64] = match sig_bytes.as_slice().try_into() {
        Ok(a) => a,
        Err(_) => return false,
    };
    let sig = Signature::from_bytes(&sig_arr);
    verifying_key.verify(message.as_bytes(), &sig).is_ok()
}

pub fn signing_payload(name: &str, content_hash: &str, source: &SourceRef) -> String {
    format!(
        "skillharbor-skill-v1\n{name}\n{content_hash}\n{}",
        source.describe()
    )
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrustedKey {
    pub public_key: String,
    pub name: String,
    pub added_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct TrustedKeys {
    #[serde(default)]
    pub keys: Vec<TrustedKey>,
}

pub fn load_trusted_keys(path: &Path) -> Result<TrustedKeys, StoreError> {
    read_optional_json(path)
}

pub fn save_trusted_keys(path: &Path, keys: &TrustedKeys) -> Result<(), StoreError> {
    write_json(path, keys)
}

pub fn add_trusted_key(path: &Path, name: &str, public_base64: &str) -> Result<(), StoreError> {
    let key = public_base64.trim();
    let bytes = STANDARD
        .decode(key)
        .map_err(|e| StoreError::InvalidInput(format!("invalid public key base64: {e}")))?;
    let arr: [u8; 32] = match bytes.as_slice().try_into() {
        Ok(a) => a,
        Err(_) => {
            return Err(StoreError::InvalidInput(
                "public key must decode to 32 bytes".to_string(),
            ))
        }
    };
    if VerifyingKey::from_bytes(&arr).is_err() {
        return Err(StoreError::InvalidInput(
            "public key is not a valid ed25519 key".to_string(),
        ));
    }
    let mut keys = load_trusted_keys(path)?;
    if keys.keys.iter().any(|k| k.public_key == key) {
        return Err(StoreError::InvalidInput(format!(
            "public key already trusted: {name}"
        )));
    }
    keys.keys.push(TrustedKey {
        public_key: key.to_string(),
        name: name.to_string(),
        added_at: skillharbor_core::now_unix(),
    });
    save_trusted_keys(path, &keys)
}

pub fn verify_trusted(
    keys: &TrustedKeys,
    name: &str,
    content_hash: &str,
    source: &SourceRef,
    signature_b64: &str,
) -> Option<String> {
    let payload = signing_payload(name, content_hash, source);
    keys.keys
        .iter()
        .find(|k| verify_base64(&k.public_key, &payload, signature_b64))
        .map(|k| k.name.clone())
}
