use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Agent {
    Claude,
    Codex,
    Copilot,
    OpenCode,
    All,
    Every,
}

impl Agent {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude-code" => Some(Self::Claude),
            "codex" | "agents" | "cursor" => Some(Self::Codex),
            "copilot" | "vscode-copilot" | "github-copilot" => Some(Self::Copilot),
            "opencode" | "open-code" => Some(Self::OpenCode),
            "all" => Some(Self::All),
            "every" | "skillharbor" | "all-agents" => Some(Self::Every),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Copilot => "copilot",
            Self::OpenCode => "opencode",
            Self::All => "all",
            Self::Every => "every",
        }
    }
}

pub fn home_dir() -> PathBuf {
    if let Some(h) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(h);
    }
    if let Some(h) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
        return PathBuf::from(h);
    }
    PathBuf::from(".")
}

/// Root data directory: `$HARBOR_HOME` or `~/.harbor`.
pub fn skillharbor_home() -> PathBuf {
    if let Some(h) = std::env::var_os("HARBOR_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(h);
    }
    home_dir().join(".harbor")
}

pub fn library_dir() -> PathBuf {
    skillharbor_home().join("library")
}

/// Local mini-catalog for adopted pre-existing skills moved out of host agent folders
/// so they no longer bloat per-turn agent context.
pub fn adopted_dir() -> PathBuf {
    skillharbor_home().join("adopted")
}

pub fn index_dir() -> PathBuf {
    skillharbor_home().join("index")
}

pub fn ledger_dir() -> PathBuf {
    skillharbor_home().join("ledger")
}

pub fn ledger_file() -> PathBuf {
    ledger_dir().join("events.jsonl")
}

pub fn quarantine_dir() -> PathBuf {
    skillharbor_home().join("quarantine")
}

pub fn backups_dir() -> PathBuf {
    skillharbor_home().join("backups")
}

pub fn private_registry_dir() -> PathBuf {
    skillharbor_home().join("registry")
}

pub fn config_path() -> PathBuf {
    skillharbor_home().join("config.json")
}

pub fn trusted_keys_path() -> PathBuf {
    skillharbor_home().join("trusted_keys.json")
}

pub fn embed_cache_dir() -> PathBuf {
    skillharbor_home().join("cache").join("embeddings")
}

/// Directories an agent reads skills from, given a root (project dir or home dir).
/// - Claude Code: `.claude/skills`
/// - Codex / Cursor / Agents: `.agents/skills`
/// - VS Code Copilot: `.github/skills`
/// - OpenCode: `.opencode/skills`
/// - `All`: `.claude/skills` + `.agents/skills` (legacy default)
/// - `Every`: all four agent adapters (`.claude/skills`, `.agents/skills`, `.github/skills`, `.opencode/skills`)
pub fn skill_target_dirs(root: &Path, agent: Agent) -> Vec<PathBuf> {
    match agent {
        Agent::Claude => vec![root.join(".claude").join("skills")],
        Agent::Codex => vec![root.join(".agents").join("skills")],
        Agent::Copilot => vec![root.join(".github").join("skills")],
        Agent::OpenCode => vec![root.join(".opencode").join("skills")],
        Agent::All => vec![
            root.join(".claude").join("skills"),
            root.join(".agents").join("skills"),
        ],
        Agent::Every => vec![
            root.join(".claude").join("skills"),
            root.join(".agents").join("skills"),
            root.join(".github").join("skills"),
            root.join(".opencode").join("skills"),
        ],
    }
}

pub fn ensure_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}
