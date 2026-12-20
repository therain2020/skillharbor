//! Named source config + extended source spec parsing and fetching.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use skillharbor_core::hash::hash_directory;
use skillharbor_core::manifest::{SkillManifest, MAX_NAME_LEN};
use skillharbor_core::paths::private_registry_dir;
use skillharbor_core::source::SourceRef;

use crate::publish::resolve_private_skill;
use crate::{fetch_skill, FetchedSkill, InstallError, InstallSource};

const DEFAULT_GIT_REF: &str = "main";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SourceEntry {
    pub name: String,
    pub kind: String,
    pub location: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SourceConfig {
    #[serde(default)]
    pub sources: Vec<SourceEntry>,
}

/// Loads source config JSON; a missing file yields an empty config.
pub fn load_sources(path: &Path) -> Result<SourceConfig, InstallError> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(SourceConfig::default()),
        Err(e) => return Err(InstallError::Io(e)),
    };
    serde_json::from_str(&text)
        .map_err(|e| InstallError::InvalidSource(format!("invalid sources file: {e}")))
}

pub fn save_sources(path: &Path, cfg: &SourceConfig) -> Result<(), InstallError> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| InstallError::InvalidSource(format!("serialize sources: {e}")))?;
    std::fs::write(path, format!("{json}\n"))?;
    Ok(())
}

fn valid_source_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME_LEN
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn valid_kind(kind: &str) -> bool {
    matches!(kind, "local" | "github" | "skills-sh" | "private")
}

/// Validates and adds (or replaces, by name) a source entry.
pub fn add_source(
    path: &Path,
    name: &str,
    kind: &str,
    location: &str,
) -> Result<SourceEntry, InstallError> {
    let name = name.trim();
    let kind = kind.trim();
    let location = location.trim();
    if !valid_source_name(name) {
        return Err(InstallError::InvalidSource(format!(
            "invalid source name `{name}` (kebab-case, max {MAX_NAME_LEN} chars)"
        )));
    }
    if !valid_kind(kind) {
        return Err(InstallError::InvalidSource(format!(
            "invalid source kind `{kind}` (expected local, github, skills-sh or private)"
        )));
    }
    if location.is_empty() {
        return Err(InstallError::InvalidSource(
            "source location must not be empty".into(),
        ));
    }
    let entry = SourceEntry {
        name: name.to_string(),
        kind: kind.to_string(),
        location: location.to_string(),
    };
    let mut cfg = load_sources(path)?;
    match cfg.sources.iter_mut().find(|e| e.name == name) {
        Some(existing) => *existing = entry.clone(),
        None => cfg.sources.push(entry.clone()),
    }
    save_sources(path, &cfg)?;
    Ok(entry)
}

pub fn remove_source(path: &Path, name: &str) -> Result<SourceEntry, InstallError> {
    let mut cfg = load_sources(path)?;
    let idx = cfg
        .sources
        .iter()
        .position(|e| e.name == name)
        .ok_or_else(|| InstallError::InvalidSource(format!("unknown source `{name}`")))?;
    let removed = cfg.sources.remove(idx);
    save_sources(path, &cfg)?;
    Ok(removed)
}

/// Default private registry root: `$HARBOR_REGISTRY_DIR` or `~/.harbor/registry`.
pub fn default_registry_root() -> PathBuf {
    if let Some(dir) = std::env::var_os("HARBOR_REGISTRY_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    private_registry_dir()
}

fn parse_skills_sh(rest: &str) -> Result<InstallSource, InstallError> {
    let (head, sub) = match rest.split_once('#') {
        Some((h, s)) => (h, Some(s)),
        None => (rest, None),
    };
    let (repo, git_ref) = match head.split_once('@') {
        Some((r, rf)) => (r, rf),
        None => (head, DEFAULT_GIT_REF),
    };
    let spec = match sub {
        Some(s) => format!("github:{repo}@{git_ref}:{s}"),
        None => format!("github:{repo}@{git_ref}"),
    };
    InstallSource::parse(&spec)
}

fn normalize_rel(raw: &str) -> Result<String, InstallError> {
    let cleaned = raw.trim().trim_start_matches('/').trim_end_matches('/');
    if cleaned.is_empty() {
        return Err(InstallError::InvalidSource("empty skill path".into()));
    }
    let normalized = cleaned.replace('\\', "/");
    if normalized.split('/').any(|seg| {
        seg.is_empty() || seg == "." || seg == ".." || seg.contains(':') || seg.contains('@')
    }) {
        return Err(InstallError::InvalidSource(format!(
            "invalid skill path `{raw}`"
        )));
    }
    Ok(normalized)
}

fn parse_private_spec(name: &str, registry_root: &Path) -> Result<InstallSource, InstallError> {
    let dir = resolve_private_skill(name.trim(), registry_root)?;
    Ok(InstallSource::LocalDir(dir))
}

fn parse_src_spec(rest: &str, sources: &SourceConfig) -> Result<InstallSource, InstallError> {
    let (name, skill) = match rest.split_once('/') {
        Some((n, s)) => (n.trim(), Some(s)),
        None => (rest.trim(), None),
    };
    if name.is_empty() {
        return Err(InstallError::InvalidSource(
            "missing source name after `src:`".into(),
        ));
    }
    let entry = sources
        .sources
        .iter()
        .find(|e| e.name == name)
        .ok_or_else(|| InstallError::InvalidSource(format!("unknown source `{name}`")))?;
    let skill = match skill {
        Some(s) => Some(normalize_rel(s)?),
        None => None,
    };
    match entry.kind.as_str() {
        "local" | "private" => {
            let base = PathBuf::from(&entry.location);
            match skill {
                None => Ok(InstallSource::LocalDir(base)),
                Some(skill) => {
                    let direct = base.join(&skill);
                    if direct.exists() {
                        return Ok(InstallSource::LocalDir(direct));
                    }
                    let nested = base.join("skills").join(&skill);
                    if nested.exists() {
                        return Ok(InstallSource::LocalDir(nested));
                    }
                    Ok(InstallSource::LocalDir(direct))
                }
            }
        }
        "github" | "skills-sh" => {
            let location = entry
                .location
                .strip_prefix("github:")
                .or_else(|| entry.location.strip_prefix("skills-sh:"))
                .unwrap_or(&entry.location);
            let (repo, git_ref) = match location.split_once('@') {
                Some((r, rf)) => (r, rf),
                None => (location, DEFAULT_GIT_REF),
            };
            let spec = match skill {
                Some(s) => format!("github:{repo}@{git_ref}:{s}"),
                None => format!("github:{repo}@{git_ref}"),
            };
            InstallSource::parse(&spec)
        }
        other => Err(InstallError::InvalidSource(format!(
            "unsupported source kind `{other}`"
        ))),
    }
}

/// Parses extended specs (`skills-sh:`, `private:`, `src:`) and falls back to
/// [`InstallSource::parse`] for everything else.
pub fn parse_extended_spec(
    spec: &str,
    sources: &SourceConfig,
    registry_root: &Path,
) -> Result<InstallSource, InstallError> {
    let spec = spec.trim();
    if spec.is_empty() {
        return Err(InstallError::InvalidSource("empty source spec".into()));
    }
    if let Some(rest) = spec.strip_prefix("skills-sh:") {
        return parse_skills_sh(rest);
    }
    if let Some(rest) = spec.strip_prefix("private:") {
        let name = rest.trim();
        if name.is_empty() {
            return Err(InstallError::InvalidSource(
                "missing skill name after `private:`".into(),
            ));
        }
        return parse_private_spec(name, registry_root);
    }
    if let Some(rest) = spec.strip_prefix("src:") {
        return parse_src_spec(rest, sources);
    }
    InstallSource::parse(spec)
}

fn fetch_private(name: &str, registry_root: &Path) -> Result<FetchedSkill, InstallError> {
    let name = name.trim();
    let dir = resolve_private_skill(name, registry_root)?;
    let manifest = SkillManifest::from_path(&dir)?;
    let content_hash = hash_directory(&dir)?;
    Ok(FetchedSkill {
        manifest,
        dir,
        source: SourceRef::Registry {
            name: name.to_string(),
            registry: Some("private".into()),
        },
        source_commit: None,
        content_hash,
    })
}

fn is_bare_name(spec: &str) -> bool {
    !spec.is_empty() && !spec.contains(['/', '\\', ':', '#', '@']) && !spec.contains("..")
}

/// Fetches from any supported spec, handling extended sources first.
pub fn fetch_with_sources(
    spec: &str,
    work_dir: &Path,
    sources: &SourceConfig,
    registry_root: &Path,
) -> Result<FetchedSkill, InstallError> {
    let spec = spec.trim();
    if spec.is_empty() {
        return Err(InstallError::InvalidSource("empty source spec".into()));
    }
    if let Some(rest) = spec.strip_prefix("private:") {
        let name = rest.trim();
        if name.is_empty() {
            return Err(InstallError::InvalidSource(
                "missing skill name after `private:`".into(),
            ));
        }
        return fetch_private(name, registry_root);
    }
    if spec.starts_with("skills-sh:") || spec.starts_with("src:") {
        let source = parse_extended_spec(spec, sources, registry_root)?;
        return fetch_skill(&source, work_dir);
    }
    let source = match InstallSource::parse(spec) {
        Ok(source) => source,
        Err(err) => {
            if is_bare_name(spec) && resolve_private_skill(spec, registry_root).is_ok() {
                return fetch_private(spec, registry_root);
            }
            return Err(err);
        }
    };
    fetch_skill(&source, work_dir)
}

/// True if the source ref points into a registry.
pub fn source_ref_is_private(source: &SourceRef) -> bool {
    matches!(source, SourceRef::Registry { .. })
}
