use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use skillharbor_core::hash::sha256_hex;

use crate::normalize::parse_canonical;
use crate::{
    resolve_skill_file, skill_dir_of, CanonicalSkill, FormatError, SkillMeta, SCHEMA_VERSION,
};

pub const META_FILE_NAME: &str = "meta.json";

const HASH_IGNORED: &[&str] = &[".git", ".DS_Store", "Thumbs.db", ".harbor", META_FILE_NAME];

fn meta_path(dir: &Path) -> PathBuf {
    let base = if dir.is_file() {
        dir.parent().unwrap_or_else(|| Path::new("."))
    } else {
        dir
    };
    base.join(META_FILE_NAME)
}

pub fn read_meta(dir: &Path) -> Result<Option<SkillMeta>, FormatError> {
    let path = meta_path(dir);
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&path)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    Ok(Some(serde_json::from_str(text)?))
}

pub fn write_meta(dir: &Path, meta: &SkillMeta) -> Result<(), FormatError> {
    let mut json = serde_json::to_string_pretty(meta)?;
    json.push('\n');
    std::fs::write(meta_path(dir), json)?;
    Ok(())
}

/// Deterministic directory hash that ignores `meta.json` (and the same paths as
/// `skillharbor_core::hash::hash_directory`), so writing metadata never changes the hash.
fn content_hash(dir: &Path) -> Result<String, FormatError> {
    let mut entries: Vec<(String, String, u64)> = Vec::new();
    for entry in walkdir::WalkDir::new(dir).follow_links(false) {
        let entry =
            entry.map_err(|e| FormatError::Invalid(format!("walk {}: {e}", dir.display())))?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let rel = path
            .strip_prefix(dir)
            .map_err(|e| FormatError::Invalid(e.to_string()))?
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("/");
        if rel.split('/').any(|seg| HASH_IGNORED.contains(&seg)) {
            continue;
        }
        let bytes = std::fs::read(path)?;
        let len = bytes.len() as u64;
        entries.push((rel, sha256_hex(&bytes), len));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut hasher = Sha256::new();
    for (rel, file_hash, len) in &entries {
        hasher.update(rel.as_bytes());
        hasher.update([0]);
        hasher.update(len.to_string().as_bytes());
        hasher.update([0]);
        hasher.update(file_hash.as_bytes());
        hasher.update(b"\n");
    }
    Ok(format!("sha256:{}", hex::encode(hasher.finalize())))
}

pub fn ensure_meta(dir: &Path) -> Result<SkillMeta, FormatError> {
    let file = resolve_skill_file(dir)?;
    let base = skill_dir_of(dir);
    let content = std::fs::read_to_string(&file)?;
    let skill = parse_canonical(&content)?;
    let existing = read_meta(&base)?;
    let CanonicalSkill {
        name,
        description,
        version,
        triggers,
        scenarios,
        ..
    } = skill;

    let version = if version.is_empty() {
        None
    } else {
        Some(version)
    };
    let description = if description.is_empty() {
        None
    } else {
        Some(description)
    };
    let meta = SkillMeta {
        schema: SCHEMA_VERSION,
        name,
        version,
        description,
        source: existing.as_ref().and_then(|m| m.source.clone()),
        source_commit: existing.as_ref().and_then(|m| m.source_commit.clone()),
        source_path: existing.as_ref().and_then(|m| m.source_path.clone()),
        content_hash: Some(content_hash(&base)?),
        triggers,
        scenarios,
        team: existing.as_ref().and_then(|m| m.team.clone()),
        tier: existing.as_ref().and_then(|m| m.tier.clone()),
        visibility: existing.as_ref().and_then(|m| m.visibility.clone()),
        synced_at: existing.as_ref().and_then(|m| m.synced_at),
    };
    write_meta(&base, &meta)?;
    Ok(meta)
}
