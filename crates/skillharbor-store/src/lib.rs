//! Append-only ledger, policy engine, approvals and signing for skillharbor.

pub mod ledger;
pub mod policy;
pub mod sign;

pub use ledger::{summarize, why, Event, Ledger};
pub use policy::{
    evaluate, is_approved, load_approvals, load_policy, record_approval, save_approvals,
    save_policy, trust_tier_for, Approval, ApprovalStore, PolicyConfig, PolicyDecision,
    PolicyInput, TrustConfig,
};
pub use sign::{
    add_trusted_key, load_trusted_keys, save_trusted_keys, signing_payload, verify_base64,
    verify_trusted, KeyPair, TrustedKey, TrustedKeys,
};

use std::path::Path;

use serde::de::DeserializeOwned;
use serde::Serialize;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("crypto error: {0}")]
    Crypto(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
}

pub(crate) fn read_optional_json<T: DeserializeOwned + Default>(
    path: &Path,
) -> Result<T, StoreError> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            if text.trim().is_empty() {
                Ok(T::default())
            } else {
                Ok(serde_json::from_str(&text)?)
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), StoreError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let text = serde_json::to_string_pretty(value)?;
    std::fs::write(path, format!("{text}\n"))?;
    Ok(())
}
