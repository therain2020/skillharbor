use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use skillharbor_core::env::EnvironmentSpec;

use crate::CatalogError;

pub const CATALOG_DIR: &str = "catalog";
pub const INDEX_DIR: &str = "catalog/_index";
pub const VARIANTS_DIR: &str = "catalog/_variants";
pub const RESTRICTED_DIR: &str = "catalog/_restricted";
pub const MANIFEST_FILE: &str = "manifest.json";
pub const CONFLICTS_FILE: &str = "conflicts.json";
pub const DEPRECATED_FILE: &str = "deprecated.json";
pub const REVOKED_FILE: &str = "revoked.json";
pub const SOURCES_STATE_FILE: &str = "sources_state.json";
pub const SYNC_PLAN_FILE: &str = "sync-plan.json";
pub const OVERRIDES_FILE: &str = "overrides.yaml";
pub const MANIFEST_SCHEMA: u32 = 1;

fn default_one() -> u32 {
    1
}

pub(crate) fn default_visibility() -> String {
    "org".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CatalogEntry {
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default)]
    pub triggers: Vec<String>,
    #[serde(default)]
    pub scenarios: Vec<String>,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_commit: Option<String>,
    pub content_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
    /// Governance tier: `corp` | `dept` | `team`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    #[serde(default = "default_visibility")]
    pub visibility: String,
    #[serde(default, skip_serializing_if = "EnvironmentSpec::is_empty")]
    pub environment: EnvironmentSpec,
    pub path: String,
    pub synced_at: u64,
    #[serde(default)]
    pub deprecated: bool,
    #[serde(default)]
    pub revoked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_reason: Option<String>,
}

impl CatalogEntry {
    /// Hash of the materialized catalog directory when available, falling back to `content_hash`.
    pub fn expected_installed_hash(&self) -> &str {
        self.catalog_hash
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.content_hash)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    #[serde(default = "default_one")]
    pub schema: u32,
    #[serde(default)]
    pub generated_at: u64,
    #[serde(default)]
    pub entries: Vec<CatalogEntry>,
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            schema: MANIFEST_SCHEMA,
            generated_at: 0,
            entries: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConflictEntry {
    pub source: String,
    pub content_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_commit: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Conflict {
    pub name: String,
    pub entries: Vec<ConflictEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant_paths: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ConflictsFile {
    #[serde(default)]
    pub conflicts: Vec<Conflict>,
}

/// Metadata-only pointer for a restricted-visibility skill. Contains NO skill body.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RestrictedPointer {
    pub schema: u32,
    pub name: String,
    pub description: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub triggers: Vec<String>,
    #[serde(default)]
    pub scenarios: Vec<String>,
    pub source: String,
    #[serde(default)]
    pub source_repo: Option<String>,
    #[serde(default)]
    pub source_path: Option<String>,
    #[serde(default)]
    pub source_commit: Option<String>,
    pub content_hash: String,
    #[serde(default)]
    pub team: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    pub visibility: String,
    pub pointer: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DeprecatedEntry {
    pub name: String,
    pub source: String,
    pub removed_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct DeprecatedFile {
    #[serde(default)]
    pub deprecated: Vec<DeprecatedEntry>,
}

/// Kill-switch entry for a skill revoked by an upstream compliance platform.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RevokedEntry {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default)]
    pub revoked_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct RevokedFile {
    #[serde(default)]
    pub revoked: Vec<RevokedEntry>,
}

/// Normalizes or infers a governance tier (`corp` | `dept` | `team` | `local`).
pub fn infer_tier(source: &str, team: Option<&str>, explicit: Option<&str>) -> String {
    if let Some(t) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        match t.to_ascii_lowercase().as_str() {
            "corp" | "company" | "enterprise" | "org" => return "corp".to_string(),
            "dept" | "department" | "bu" | "division" => return "dept".to_string(),
            "local" | "adopted" => return "local".to_string(),
            "team" => return "team".to_string(),
            _ => {}
        }
    }
    let combined = format!(
        "{} {}",
        source.to_ascii_lowercase(),
        team.unwrap_or("").to_ascii_lowercase()
    );
    if combined.contains("corp")
        || combined.contains("company")
        || combined.contains("enterprise")
        || combined.contains("platform")
    {
        "corp".to_string()
    } else if combined.contains("dept") || combined.contains("division") {
        "dept".to_string()
    } else if combined == "local-adopted " || combined.starts_with("local-adopted") {
        "local".to_string()
    } else {
        "team".to_string()
    }
}

/// Human-readable trust badge for a governance tier.
pub fn tier_badge(tier: &str) -> &'static str {
    match tier.trim().to_ascii_lowercase().as_str() {
        "corp" | "company" | "enterprise" => "[Corp-Audited]",
        "dept" | "department" | "bu" => "[Dept-Audited]",
        "local" | "adopted" => "[Local-Adopted]",
        _ => "[Team-Local]",
    }
}

pub fn catalog_dir(repo_root: &Path) -> PathBuf {
    repo_root.join(CATALOG_DIR)
}

pub fn index_dir(repo_root: &Path) -> PathBuf {
    repo_root.join(INDEX_DIR)
}

pub fn restricted_dir(repo_root: &Path) -> PathBuf {
    repo_root.join(RESTRICTED_DIR)
}

pub fn variants_dir(repo_root: &Path) -> PathBuf {
    repo_root.join(VARIANTS_DIR)
}

pub fn is_variant_path(path: &str) -> bool {
    let normalized = path.replace('\\', "/");
    let prefix = format!("{VARIANTS_DIR}/");
    normalized
        .strip_prefix(&prefix)
        .is_some_and(|rest| !rest.is_empty())
}

fn sanitize_variant_segment(raw: &str) -> String {
    let mut out = String::new();
    let mut pending_dash = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(ch.to_ascii_lowercase());
        } else if !out.is_empty() {
            pending_dash = true;
        }
    }
    out
}

pub fn variant_entry_name(skill: &str, source: &str) -> String {
    let s_skill = sanitize_variant_segment(skill);
    let s_source = sanitize_variant_segment(source);
    match (s_skill.is_empty(), s_source.is_empty()) {
        (false, false) => format!("{s_skill}--{s_source}"),
        (false, true) => s_skill,
        (true, false) => s_source,
        (true, true) => "variant".to_string(),
    }
}

pub fn variant_canonical_skill_name(path: &str, source: &str) -> Option<String> {
    let normalized = path.replace('\\', "/");
    let prefix = format!("{VARIANTS_DIR}/");
    let rest = normalized.strip_prefix(&prefix)?;
    let stem = rest.strip_suffix(".json").unwrap_or(rest);
    let trimmed_source = source.trim();
    if !trimmed_source.is_empty() {
        let src_prefix = format!("{trimmed_source}--");
        if let Some(skill) = stem.strip_prefix(&src_prefix) {
            if !skill.is_empty() {
                return Some(skill.to_string());
            }
        }
    }
    let (_, skill) = stem.split_once("--")?;
    if skill.is_empty() {
        None
    } else {
        Some(skill.to_string())
    }
}

pub fn restricted_pointer_path(repo_root: &Path, name: &str) -> PathBuf {
    restricted_dir(repo_root).join(format!("{name}.json"))
}

pub fn restricted_pointer_rel(name: &str) -> String {
    format!("{RESTRICTED_DIR}/{name}.json")
}

pub fn manifest_path(repo_root: &Path) -> PathBuf {
    index_dir(repo_root).join(MANIFEST_FILE)
}

pub fn load_manifest(repo_root: &Path) -> Result<Manifest, CatalogError> {
    let path = manifest_path(repo_root);
    match read_json_opt::<Manifest>(&path)? {
        Some(manifest) => Ok(Manifest {
            schema: if manifest.schema == 0 {
                MANIFEST_SCHEMA
            } else {
                manifest.schema
            },
            ..manifest
        }),
        None => Ok(Manifest::default()),
    }
}

pub fn save_manifest(repo_root: &Path, manifest: &Manifest) -> Result<(), CatalogError> {
    write_json(&manifest_path(repo_root), manifest)
}

pub fn load_conflicts(repo_root: &Path) -> Result<ConflictsFile, CatalogError> {
    Ok(read_json_opt::<ConflictsFile>(&repo_root.join(CONFLICTS_FILE))?.unwrap_or_default())
}

pub fn save_conflicts(repo_root: &Path, conflicts: &ConflictsFile) -> Result<(), CatalogError> {
    write_json(&repo_root.join(CONFLICTS_FILE), conflicts)
}

pub fn load_deprecated(repo_root: &Path) -> Result<DeprecatedFile, CatalogError> {
    Ok(read_json_opt::<DeprecatedFile>(&repo_root.join(DEPRECATED_FILE))?.unwrap_or_default())
}

pub fn save_deprecated(repo_root: &Path, deprecated: &DeprecatedFile) -> Result<(), CatalogError> {
    write_json(&repo_root.join(DEPRECATED_FILE), deprecated)
}

pub fn load_revoked(repo_root: &Path) -> Result<RevokedFile, CatalogError> {
    Ok(read_json_opt::<RevokedFile>(&repo_root.join(REVOKED_FILE))?.unwrap_or_default())
}

pub fn save_revoked(repo_root: &Path, revoked: &RevokedFile) -> Result<(), CatalogError> {
    write_json(&repo_root.join(REVOKED_FILE), revoked)
}

pub(crate) fn read_json_opt<T: for<'de> Deserialize<'de>>(
    path: &Path,
) -> Result<Option<T>, CatalogError> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if text.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_str(text)?))
}

pub(crate) fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), CatalogError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
    std::fs::write(path, text)?;
    Ok(())
}
