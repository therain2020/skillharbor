//! Private registry layout + publishing.
//!
//! Layout: `<registry_root>/skills/<name>/SKILL.md` and `<registry_root>/index.json`.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use skillharbor_core::hash::hash_directory;
use skillharbor_core::manifest::{SkillManifest, SKILL_FILE_NAME};
use skillharbor_core::now_unix;
use walkdir::WalkDir;

use crate::InstallError;

const INDEX_FILE_NAME: &str = "index.json";
const SKILLS_DIR_NAME: &str = "skills";

fn default_one() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RegistryEntry {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub content_hash: String,
    pub published_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct RegistryIndex {
    #[serde(default = "default_one")]
    pub version: u32,
    #[serde(default)]
    pub skills: Vec<RegistryEntry>,
}

fn index_path(registry_root: &Path) -> PathBuf {
    registry_root.join(INDEX_FILE_NAME)
}

fn skills_dir(registry_root: &Path) -> PathBuf {
    registry_root.join(SKILLS_DIR_NAME)
}

/// Loads `<registry_root>/index.json`; a missing file yields an empty index.
pub fn registry_list(registry_root: &Path) -> Result<RegistryIndex, InstallError> {
    let path = index_path(registry_root);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(RegistryIndex {
                version: 1,
                skills: Vec::new(),
            })
        }
        Err(e) => return Err(InstallError::Io(e)),
    };
    serde_json::from_str(&text)
        .map_err(|e| InstallError::InvalidSource(format!("invalid registry index: {e}")))
}

fn save_index(registry_root: &Path, index: &RegistryIndex) -> Result<(), InstallError> {
    std::fs::create_dir_all(registry_root)?;
    let json = serde_json::to_string_pretty(index)
        .map_err(|e| InstallError::InvalidSource(format!("serialize registry index: {e}")))?;
    let path = index_path(registry_root);
    let tmp = registry_root.join(format!(".index.json.tmp-{}", std::process::id()));
    std::fs::write(&tmp, format!("{json}\n"))?;
    if std::fs::rename(&tmp, &path).is_err() {
        let res = std::fs::write(&path, format!("{json}\n"));
        let _ = std::fs::remove_file(&tmp);
        res?;
    }
    Ok(())
}

/// Validates `skill_dir`, copies it (minus `.git`) to `<registry_root>/skills/<name>`,
/// upserts the index entry and saves `index.json`.
pub fn publish_skill(
    skill_dir: &Path,
    registry_root: &Path,
) -> Result<RegistryEntry, InstallError> {
    if !skill_dir.is_dir() {
        return Err(InstallError::NoSkillFound(format!(
            "skill directory not found: {}",
            skill_dir.display()
        )));
    }
    if !skill_dir.join(SKILL_FILE_NAME).is_file() {
        return Err(InstallError::NoSkillFound(format!(
            "no {SKILL_FILE_NAME} in {}",
            skill_dir.display()
        )));
    }
    let manifest = SkillManifest::from_path(skill_dir)?;
    let name = manifest.name.trim().to_string();
    if !is_safe_name(&name) {
        return Err(InstallError::InvalidSource(format!(
            "invalid skill name `{name}`"
        )));
    }
    let content_hash = hash_directory(skill_dir)?;

    let root_skills = skills_dir(registry_root);
    std::fs::create_dir_all(&root_skills)?;
    let dest = root_skills.join(&name);
    let pid = std::process::id();
    let staging = root_skills.join(format!(".{name}.tmp-{pid}"));
    remove_any(&staging)?;
    copy_dir_all(skill_dir, &staging).map_err(|e| {
        let _ = remove_any(&staging);
        InstallError::Io(std::io::Error::other(format!(
            "copy {} -> {}: {e}",
            skill_dir.display(),
            staging.display()
        )))
    })?;

    if std::fs::symlink_metadata(&dest).is_ok() {
        let old = root_skills.join(format!(".{name}.old-{pid}"));
        remove_any(&old)?;
        replace_path(&staging, &dest, &old)?;
    } else if let Err(e) = std::fs::rename(&staging, &dest) {
        let _ = remove_any(&staging);
        return Err(InstallError::Io(std::io::Error::other(format!(
            "publish {}: {e}",
            dest.display()
        ))));
    }

    let entry = RegistryEntry {
        name: name.clone(),
        version: manifest.version.clone(),
        content_hash,
        published_at: now_unix(),
        description: Some(manifest.description.clone()),
    };
    let mut index = registry_list(registry_root)?;
    if index.version == 0 {
        index.version = 1;
    }
    index.skills.retain(|e| e.name != name);
    index.skills.push(entry.clone());
    index.skills.sort_by(|a, b| a.name.cmp(&b.name));
    save_index(registry_root, &index)?;
    Ok(entry)
}

fn replace_path(staging: &Path, dest: &Path, old: &Path) -> Result<(), InstallError> {
    if std::fs::rename(dest, old).is_err() {
        copy_dir_all(dest, old).map_err(|e| {
            let _ = remove_any(staging);
            InstallError::Io(std::io::Error::other(format!(
                "backup {}: {e}",
                dest.display()
            )))
        })?;
        remove_any(dest)?;
    }
    if let Err(e) = std::fs::rename(staging, dest) {
        let _ = remove_any(staging);
        let _ = std::fs::rename(old, dest).or_else(|_| {
            copy_dir_all(old, dest).map(|_| {
                let _ = remove_any(old);
            })
        });
        return Err(InstallError::Io(std::io::Error::other(format!(
            "publish {}: {e}",
            dest.display()
        ))));
    }
    remove_any(old)?;
    Ok(())
}

/// Resolves `<registry_root>/skills/<name>` (must contain `SKILL.md`).
pub fn resolve_private_skill(name: &str, registry_root: &Path) -> Result<PathBuf, InstallError> {
    if !is_safe_name(name) {
        return Err(InstallError::InvalidSource(format!(
            "invalid skill name `{name}`"
        )));
    }
    let dir = skills_dir(registry_root).join(name);
    if dir.join(SKILL_FILE_NAME).is_file() {
        Ok(dir)
    } else {
        Err(InstallError::NoSkillFound(format!(
            "skill `{name}` not found in private registry at {}; publish it first with `skillharbor publish <dir>`",
            registry_root.display()
        )))
    }
}

fn is_safe_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

fn copy_dir_all(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in WalkDir::new(src)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.file_name() != OsStr::new(".git"))
    {
        let entry = entry.map_err(std::io::Error::other)?;
        let path = entry.path();
        if path == src {
            continue;
        }
        let rel = path.strip_prefix(src).map_err(std::io::Error::other)?;
        let target = dst.join(rel);
        let ft = entry.file_type();
        if ft.is_dir() {
            std::fs::create_dir_all(&target)?;
        } else if ft.is_file() {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(path, &target)?;
        }
    }
    Ok(())
}

fn remove_any(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(md) if md.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}
