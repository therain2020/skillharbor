//! Static search index and GitHub Pages portal builder for skillharbor catalogs.

pub mod index;
pub mod site;
pub mod tokenize;

pub use index::*;
pub use site::*;
pub use tokenize::tokenize;

use std::path::Path;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum SiteError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("yaml error: {0}")]
    Yaml(#[from] serde_yaml_ng::Error),
    #[error("catalog error: {0}")]
    Catalog(String),
    #[error("invalid: {0}")]
    Invalid(String),
}

pub(crate) fn write_json_file<T: serde::Serialize>(
    path: &Path,
    value: &T,
) -> Result<(), SiteError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    std::fs::write(path, text)?;
    Ok(())
}
