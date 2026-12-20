//! Source aggregation, incremental sync, drift plan/diff and central-repo scaffolding.

pub mod catalog;
pub mod init;
pub mod sources;
pub mod sync;

pub use catalog::*;
pub use init::*;
pub use sources::*;
pub use sync::*;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CatalogError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("yaml error: {0}")]
    Yaml(#[from] serde_yaml_ng::Error),
    #[error("format error: {0}")]
    Format(String),
    #[error("http error: {0}")]
    Http(String),
    #[error("invalid: {0}")]
    Invalid(String),
    #[error("source not found: {0}")]
    SourceNotFound(String),
}
