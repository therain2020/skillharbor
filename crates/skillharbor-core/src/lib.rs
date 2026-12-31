pub mod env;
pub mod error;
pub mod github;
pub mod hash;
pub mod lock;
pub mod manifest;
pub mod paths;
pub mod redact;
pub mod source;

pub use error::{Result, SkillharborError};

/// Seconds since the Unix epoch, used for timestamps in lockfiles and ledgers.
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
