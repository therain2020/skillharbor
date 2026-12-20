//! MCP server exposing skillharbor's five skill tools to agents.

pub mod ops;
pub mod server;

pub use server::{serve_stdio, SkillharborServer};

use std::path::PathBuf;

use skillharbor_store::ledger::Ledger;

/// Runtime configuration for the MCP server. All paths derive from `home`
/// (ledger, policy config, approvals, library) plus `root` and `index_dir`.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Project root for project-scope installs and its lockfile.
    pub root: PathBuf,
    /// Retrieval index directory.
    pub index_dir: PathBuf,
    /// skillharbor data home.
    pub home: PathBuf,
    /// Ledger actor name.
    pub actor: String,
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

impl ServerConfig {
    pub fn from_env() -> Self {
        let root = env_path("HARBOR_ROOT")
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        let index_dir = env_path("HARBOR_INDEX_DIR").unwrap_or_else(skillharbor_core::paths::index_dir);
        let home = env_path("HARBOR_HOME").unwrap_or_else(skillharbor_core::paths::skillharbor_home);
        Self {
            root,
            index_dir,
            home,
            actor: "mcp".to_string(),
        }
    }

    pub fn ledger_path(&self) -> PathBuf {
        self.home.join("ledger").join("events.jsonl")
    }

    pub fn policy_path(&self) -> PathBuf {
        self.home.join("config.json")
    }

    pub fn approvals_path(&self) -> PathBuf {
        self.home.join("approvals.json")
    }

    pub fn ledger(&self) -> Ledger {
        Ledger::new(self.ledger_path())
    }
}
