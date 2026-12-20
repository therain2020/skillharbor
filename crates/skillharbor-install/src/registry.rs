//! Minimal local registry library resolution.

use std::path::{Path, PathBuf};

use skillharbor_core::manifest::SKILL_FILE_NAME;

use crate::InstallError;

/// Returns `library_root/<name>` if it exists and contains `SKILL.md`.
pub fn resolve_registry_skill(name: &str, library_root: &Path) -> Result<PathBuf, InstallError> {
    if name.trim().is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name == "."
        || name == ".."
    {
        return Err(InstallError::InvalidSource(format!(
            "invalid skill name `{name}`"
        )));
    }
    let dir = library_root.join(name);
    if dir.join(SKILL_FILE_NAME).is_file() {
        Ok(dir)
    } else {
        Err(InstallError::NoSkillFound(format!(
            "skill `{name}` not found in {}",
            library_root.display()
        )))
    }
}
