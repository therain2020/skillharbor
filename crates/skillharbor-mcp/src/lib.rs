//! MCP server exposing skillharbor's five skill tools to agents, plus
//! deterministic client config setup and local skill adoption helpers.

pub mod adopt;
pub mod ops;
pub mod refresh;
pub mod server;
pub mod setup;

pub use adopt::*;
pub use ops::*;
pub use refresh::*;
pub use server::{serve_stdio, HarborServer};
pub use setup::*;

use std::path::PathBuf;

use skillharbor_store::ledger::Ledger;

/// Runtime configuration for the MCP server.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Central repo root containing `catalog/`.
    pub catalog_repo: PathBuf,
    /// Agent project root (install target + lockfile).
    pub root: PathBuf,
    /// skillharbor data home (ledger, gaps, adopted local catalog).
    pub home: PathBuf,
    /// Optional GitHub token for restricted skills.
    pub github_token: Option<String>,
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
        let cwd = std::env::current_dir().ok();
        let catalog_repo = env_path("HARBOR_CATALOG_REPO")
            .or_else(|| cwd.clone())
            .unwrap_or_else(|| PathBuf::from("."));
        let root = env_path("HARBOR_ROOT")
            .or(cwd)
            .unwrap_or_else(|| PathBuf::from("."));
        let home =
            env_path("HARBOR_HOME").unwrap_or_else(skillharbor_core::paths::skillharbor_home);
        let github_token = std::env::var("GITHUB_TOKEN").ok().filter(|v| !v.is_empty());
        Self {
            catalog_repo,
            root,
            home,
            github_token,
            actor: "mcp".to_string(),
        }
    }

    pub fn ledger_path(&self) -> PathBuf {
        self.home.join("ledger").join("events.jsonl")
    }

    pub fn ledger(&self) -> Ledger {
        Ledger::new(self.ledger_path())
    }
}
