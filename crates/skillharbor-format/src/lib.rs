//! Canonical SKILL.md v1 format: normalization, spec lint and metadata.

mod lint;
mod meta;
mod normalize;
mod yaml;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use skillharbor_core::manifest::SKILL_FILE_NAME;

pub use lint::{lint_dir, lint_str};
pub use meta::{ensure_meta, read_meta, write_meta, META_FILE_NAME};
pub use normalize::{normalize_dir, normalize_str, parse_canonical};

pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum FormatError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("yaml error: {0}")]
    Yaml(#[from] serde_yaml_ng::Error),
    #[error("manifest error: {0}")]
    Manifest(String),
    #[error("no SKILL.md found in {0}")]
    NoSkillFile(String),
    #[error("invalid input: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LintIssue {
    pub severity: Severity,
    pub field: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct LintReport {
    pub name: String,
    pub conforms: bool,
    pub issues: Vec<LintIssue>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NormalizeResult {
    pub markdown: String,
    pub changed: bool,
    pub changes: Vec<String>,
}

fn default_schema() -> u32 {
    SCHEMA_VERSION
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SkillMeta {
    #[serde(default = "default_schema")]
    pub schema: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<skillharbor_core::source::SourceRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
    #[serde(default)]
    pub triggers: Vec<String>,
    #[serde(default)]
    pub scenarios: Vec<String>,
    #[serde(default)]
    pub team: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    #[serde(default)]
    pub visibility: Option<String>,
    #[serde(default)]
    pub synced_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CanonicalSkill {
    pub name: String,
    pub description: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default)]
    pub triggers: Vec<String>,
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    #[serde(default)]
    pub scenarios: Vec<String>,
    #[serde(default)]
    pub permissions: skillharbor_core::manifest::Permissions,
    #[serde(
        default,
        skip_serializing_if = "skillharbor_core::env::EnvironmentSpec::is_empty"
    )]
    pub environment: skillharbor_core::env::EnvironmentSpec,
    pub body: String,
}

/// Resolves a skill directory (containing SKILL.md) or a direct SKILL.md file path.
pub(crate) fn resolve_skill_file(path: &Path) -> Result<PathBuf, FormatError> {
    if path.is_dir() {
        let file = path.join(SKILL_FILE_NAME);
        if file.is_file() {
            Ok(file)
        } else {
            Err(FormatError::NoSkillFile(path.display().to_string()))
        }
    } else if path.is_file() {
        Ok(path.to_path_buf())
    } else {
        Err(FormatError::NoSkillFile(path.display().to_string()))
    }
}

/// Directory that holds SKILL.md and meta.json for a dir or direct-file input.
pub(crate) fn skill_dir_of(path: &Path) -> PathBuf {
    if path.is_file() {
        path.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    } else {
        path.to_path_buf()
    }
}
