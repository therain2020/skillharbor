use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Result, SkillharborError};
use crate::source::SourceRef;

pub const LOCKFILE_NAME: &str = "skills-lock.json";
pub const LOCKFILE_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    #[default]
    Project,
    Global,
}

impl Scope {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "project" => Some(Self::Project),
            "global" => Some(Self::Global),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Project => "project",
            Self::Global => "global",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LockedSkill {
    pub name: String,
    pub source: SourceRef,
    pub scope: Scope,
    pub agent: String,
    /// Installed skill directory (relative to project root for project scope,
    /// absolute for global scope). Stored as a forward-slash string.
    pub installed_path: String,
    pub content_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_ref: Option<String>,
    pub installed_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audit: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Lockfile {
    pub version: u32,
    #[serde(default)]
    pub skills: Vec<LockedSkill>,
}

impl Default for Lockfile {
    fn default() -> Self {
        Self {
            version: LOCKFILE_VERSION,
            skills: Vec::new(),
        }
    }
}

impl Lockfile {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let data = std::fs::read_to_string(path)?;
        if data.trim().is_empty() {
            return Ok(Self::default());
        }
        let mut lock: Self = serde_json::from_str(&data)?;
        if lock.version == 0 {
            lock.version = LOCKFILE_VERSION;
        }
        Ok(lock)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self)? + "\n";
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            SkillharborError::Lockfile(format!("rename lockfile: {e}"))
        })?;
        Ok(())
    }

    pub fn find(&self, name: &str) -> Option<&LockedSkill> {
        self.skills.iter().find(|s| s.name == name)
    }

    /// Insert or replace by name. Returns the previous entry if any.
    pub fn upsert(&mut self, skill: LockedSkill) -> Option<LockedSkill> {
        if let Some(slot) = self.skills.iter_mut().find(|s| s.name == skill.name) {
            return Some(std::mem::replace(slot, skill));
        }
        self.skills.push(skill);
        None
    }

    pub fn remove(&mut self, name: &str) -> Option<LockedSkill> {
        let idx = self.skills.iter().position(|s| s.name == name)?;
        Some(self.skills.remove(idx))
    }
}
