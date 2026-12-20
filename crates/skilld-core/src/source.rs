use serde::{Deserialize, Serialize};

fn default_ref() -> String {
    "main".to_string()
}

/// Where a skill came from. Serialized with a `kind` tag in lockfiles.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum SourceRef {
    Local {
        path: String,
    },
    GitHub {
        repo: String,
        #[serde(default = "default_ref")]
        git_ref: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subpath: Option<String>,
    },
    /// A named skill from a registry adapter (skills.sh, private registry, ...).
    Registry {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        registry: Option<String>,
    },
    /// skills.sh shorthand: owner/repo of the upstream skill repository.
    SkillsSh {
        owner: String,
        repo: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        skill: Option<String>,
    },
}

impl SourceRef {
    /// Short human-readable origin used in previews and ledger events.
    pub fn describe(&self) -> String {
        match self {
            Self::Local { path } => format!("local:{path}"),
            Self::GitHub {
                repo,
                git_ref,
                subpath,
            } => match subpath {
                Some(p) => format!("github:{repo}@{git_ref}:{p}"),
                None => format!("github:{repo}@{git_ref}"),
            },
            Self::Registry { name, registry } => match registry {
                Some(r) => format!("registry:{r}/{name}"),
                None => format!("registry:{name}"),
            },
            Self::SkillsSh { owner, repo, skill } => match skill {
                Some(s) => format!("skills-sh:{owner}/{repo}#{s}"),
                None => format!("skills-sh:{owner}/{repo}"),
            },
        }
    }
}
