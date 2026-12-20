//! Skill fetching, installation, lockfile management and rollback for skillharbor.

use std::path::{Path, PathBuf};

use skillharbor_core::lock::Scope;
use skillharbor_core::manifest::SkillManifest;
use skillharbor_core::paths::Agent;
use skillharbor_core::source::SourceRef;

mod fetch;
mod install;
pub mod publish;
pub mod registry;
pub mod sources;

pub use fetch::fetch_skill;
pub use install::{install_prepared, install_skill, list_installed, uninstall_skill};

const DEFAULT_GIT_REF: &str = "main";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallSource {
    LocalDir(PathBuf),
    GitHub {
        repo: String,
        git_ref: String,
        subpath: Option<String>,
    },
}

impl InstallSource {
    /// Parses a source spec:
    /// - an existing local path or `local:<path>`
    /// - `github:owner/repo@ref:subpath`, `owner/repo@ref:subpath`, `owner/repo#subpath`, `owner/repo`
    pub fn parse(spec: &str) -> Result<Self, InstallError> {
        let spec = spec.trim();
        if spec.is_empty() {
            return Err(InstallError::InvalidSource("empty source spec".into()));
        }
        if let Some(rest) = spec.strip_prefix("local:") {
            let rest = rest.trim();
            if rest.is_empty() {
                return Err(InstallError::InvalidSource(
                    "missing path after `local:`".into(),
                ));
            }
            return Ok(Self::LocalDir(PathBuf::from(rest)));
        }
        if !spec.starts_with("github:") && Path::new(spec).exists() {
            return Ok(Self::LocalDir(PathBuf::from(spec)));
        }
        let gh = spec.strip_prefix("github:").unwrap_or(spec);
        Self::parse_github(gh)
    }

    fn parse_github(spec: &str) -> Result<Self, InstallError> {
        let (head, hash_sub) = match spec.split_once('#') {
            Some((h, s)) => (h, Some(s)),
            None => (spec, None),
        };
        let (repo_ref, colon_sub) = match head.split_once(':') {
            Some((r, s)) => (r, Some(s)),
            None => (head, None),
        };
        if hash_sub.is_some() && colon_sub.is_some() {
            return Err(InstallError::InvalidSource(format!(
                "ambiguous source spec: {spec}"
            )));
        }
        let (repo, git_ref) = match repo_ref.split_once('@') {
            Some((r, rf)) => (r, rf),
            None => (repo_ref, DEFAULT_GIT_REF),
        };
        let mut parts = repo.split('/');
        let owner = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        if parts.next().is_some() || !valid_repo_part(owner) || !valid_repo_part(name) {
            return Err(InstallError::InvalidSource(format!(
                "invalid GitHub repository `{repo}` (expected owner/repo)"
            )));
        }
        if !valid_git_ref(git_ref) {
            return Err(InstallError::InvalidSource(format!(
                "invalid git ref `{git_ref}`"
            )));
        }
        let subpath = match hash_sub.or(colon_sub) {
            None => None,
            Some(raw) => Some(normalize_subpath(raw)?),
        };
        Ok(Self::GitHub {
            repo: repo.to_string(),
            git_ref: git_ref.to_string(),
            subpath,
        })
    }

    pub fn describe(&self) -> String {
        match self {
            Self::LocalDir(path) => format!("local:{}", path.display()),
            Self::GitHub {
                repo,
                git_ref,
                subpath,
            } => match subpath {
                Some(sub) => format!("github:{repo}@{git_ref}:{sub}"),
                None => format!("github:{repo}@{git_ref}"),
            },
        }
    }
}

fn valid_repo_part(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn valid_git_ref(git_ref: &str) -> bool {
    !git_ref.is_empty()
        && git_ref.len() <= 255
        && !git_ref.starts_with('/')
        && !git_ref.ends_with('/')
        && !git_ref.contains("..")
        && git_ref
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/'))
}

fn normalize_subpath(raw: &str) -> Result<String, InstallError> {
    let cleaned = raw.trim().trim_start_matches('/').trim_end_matches('/');
    if cleaned.is_empty() {
        return Err(InstallError::InvalidSource("empty subpath".into()));
    }
    let normalized = cleaned.replace('\\', "/");
    if normalized
        .split('/')
        .any(|seg| seg.is_empty() || seg == "." || seg == ".." || seg.contains(':'))
    {
        return Err(InstallError::InvalidSource(format!(
            "invalid subpath `{raw}`"
        )));
    }
    Ok(normalized)
}

#[derive(Debug, Clone)]
pub struct FetchedSkill {
    pub manifest: SkillManifest,
    /// Directory containing `SKILL.md`.
    pub dir: PathBuf,
    pub source: SourceRef,
    pub source_commit: Option<String>,
    pub content_hash: String,
}

#[derive(Debug, Clone)]
pub struct InstallOptions {
    /// Project root (Project scope) or home dir (Global scope).
    pub root: PathBuf,
    pub scope: Scope,
    pub agent: Agent,
    /// Recorded as `LockedSkill.audit`, e.g. `"allow"`.
    pub audit: Option<String>,
}

#[derive(Debug, Clone)]
pub struct InstallResult {
    pub name: String,
    pub installed_paths: Vec<PathBuf>,
    pub content_hash: String,
    pub source_commit: Option<String>,
    pub replaced: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("manifest error: {0}")]
    Manifest(#[source] skillharbor_core::SkillharborError),

    #[error("lockfile error: {0}")]
    Lockfile(String),

    #[error("http error: {0}")]
    Http(String),

    #[error("invalid source: {0}")]
    InvalidSource(String),

    #[error("no skill found: {0}")]
    NoSkillFound(String),

    #[error("multiple skills found: {0}")]
    MultipleSkills(String),

    #[error("target conflict: {0}")]
    TargetConflict(String),

    #[error("not installed: {0}")]
    NotInstalled(String),
}

impl From<skillharbor_core::SkillharborError> for InstallError {
    fn from(err: skillharbor_core::SkillharborError) -> Self {
        match err {
            skillharbor_core::SkillharborError::Io(e) => Self::Io(e),
            skillharbor_core::SkillharborError::Lockfile(msg) => Self::Lockfile(msg),
            other => Self::Manifest(other),
        }
    }
}
