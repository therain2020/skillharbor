use std::path::Path;

use serde::{Deserialize, Serialize};
use skillharbor_core::manifest::MAX_NAME_LEN;

use crate::catalog::default_visibility;
use crate::CatalogError;

pub const SOURCES_FILE: &str = "sources.yaml";

fn default_branch() -> String {
    "main".to_string()
}

fn default_on_change() -> String {
    "commit".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SourceEntry {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub subpath: Option<String>,
    #[serde(default = "default_branch")]
    pub branch: String,
    #[serde(default = "default_visibility")]
    pub visibility: String,
    #[serde(default)]
    pub team: Option<String>,
    /// Optional explicit compliance tier: `corp` | `dept` | `team`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    #[serde(default = "default_on_change")]
    pub on_change: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SourceConfig {
    #[serde(default)]
    pub sources: Vec<SourceEntry>,
}

pub fn load_sources(path: &Path) -> Result<SourceConfig, CatalogError> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(SourceConfig::default()),
        Err(e) => return Err(e.into()),
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if text.trim().is_empty() {
        return Ok(SourceConfig::default());
    }
    let parsed: Option<SourceConfig> = serde_yaml_ng::from_str(text)?;
    Ok(parsed.unwrap_or_default())
}

pub fn save_sources(path: &Path, cfg: &SourceConfig) -> Result<(), CatalogError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut yaml = serde_yaml_ng::to_string(cfg)?;
    if !yaml.ends_with('\n') {
        yaml.push('\n');
    }
    std::fs::write(path, yaml)?;
    Ok(())
}

pub fn add_source(path: &Path, entry: SourceEntry) -> Result<SourceEntry, CatalogError> {
    let entry = validate_source(entry)?;
    let mut cfg = load_sources(path)?;
    if let Some(existing) = cfg.sources.iter_mut().find(|s| s.name == entry.name) {
        *existing = entry.clone();
    } else {
        cfg.sources.push(entry.clone());
    }
    save_sources(path, &cfg)?;
    Ok(entry)
}

pub fn remove_source(path: &Path, name: &str) -> Result<SourceEntry, CatalogError> {
    let mut cfg = load_sources(path)?;
    let Some(pos) = cfg.sources.iter().position(|s| s.name == name) else {
        return Err(CatalogError::SourceNotFound(name.to_string()));
    };
    let removed = cfg.sources.remove(pos);
    save_sources(path, &cfg)?;
    Ok(removed)
}

pub fn normalize_source_tier(raw: &str) -> Result<String, CatalogError> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "corp" | "company" | "enterprise" => Ok("corp".to_string()),
        "dept" | "department" | "bu" | "division" => Ok("dept".to_string()),
        "team" | "local" => Ok("team".to_string()),
        other => Err(CatalogError::Invalid(format!(
            "source tier must be `corp`, `dept`, or `team`: {other}"
        ))),
    }
}

fn validate_source(mut entry: SourceEntry) -> Result<SourceEntry, CatalogError> {
    let name = entry.name.trim().to_string();
    if !is_valid_name(&name) {
        return Err(CatalogError::Invalid(format!(
            "source name must be kebab-case (lowercase letters, digits, hyphens), 1..={MAX_NAME_LEN} chars: {name}"
        )));
    }
    entry.name = name;

    entry.kind = entry.kind.trim().to_ascii_lowercase();
    if !matches!(entry.kind.as_str(), "dir" | "github") {
        return Err(CatalogError::Invalid(format!(
            "source kind must be `dir` or `github`: {}",
            entry.kind
        )));
    }

    entry.location = entry.location.trim().to_string();
    if entry.location.is_empty() {
        return Err(CatalogError::Invalid(format!(
            "source `{}` requires a location",
            entry.name
        )));
    }
    if entry.kind == "github" && !is_owner_repo(&entry.location) {
        return Err(CatalogError::Invalid(format!(
            "github source location must be `owner/repo`: {}",
            entry.location
        )));
    }

    entry.subpath = entry
        .subpath
        .map(|s| s.trim().trim_matches('/').to_string())
        .filter(|s| !s.is_empty());

    entry.branch = entry.branch.trim().to_string();
    if entry.branch.is_empty() {
        entry.branch = default_branch();
    }

    entry.visibility = entry.visibility.trim().to_ascii_lowercase();
    if entry.visibility.is_empty() {
        entry.visibility = default_visibility();
    }

    entry.team = entry
        .team
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());

    entry.tier = match entry
        .tier
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
    {
        Some(raw) => Some(normalize_source_tier(&raw)?),
        None => None,
    };

    entry.on_change = entry.on_change.trim().to_ascii_lowercase();
    if entry.on_change.is_empty() {
        entry.on_change = default_on_change();
    }
    if !matches!(entry.on_change.as_str(), "commit" | "pr" | "hold") {
        return Err(CatalogError::Invalid(format!(
            "on_change must be `commit`, `pr` or `hold`: {}",
            entry.on_change
        )));
    }

    Ok(entry)
}

fn is_valid_name(name: &str) -> bool {
    if name.is_empty() || name.chars().count() > MAX_NAME_LEN {
        return false;
    }
    if name.starts_with('-') || name.ends_with('-') || name.contains("--") {
        return false;
    }
    name.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn is_owner_repo(location: &str) -> bool {
    let mut parts = location.split('/');
    let (Some(owner), Some(repo), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !owner.is_empty()
        && !repo.is_empty()
        && !owner.chars().any(char::is_whitespace)
        && !repo.chars().any(char::is_whitespace)
}
