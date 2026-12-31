//! Deterministic MCP client config injector for VS Code Copilot, OpenCode, and Claude/Codex.
//!
//! Follows "AI Decides, Code Verifies": merges the `skillharbor` server entry into existing
//! client JSON configuration files without clobbering unrelated MCP servers.

use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use skillharbor_core::github::{active_ca_bundle, active_proxy};
use skillharbor_core::lock::Scope;
use skillharbor_core::paths::{home_dir, Agent};

use crate::ServerConfig;

#[derive(Debug, Clone)]
pub struct SetupMcpOptions {
    pub catalog_repo: PathBuf,
    pub root: PathBuf,
    pub home: PathBuf,
    pub agent: Agent,
    pub scope: Scope,
    pub harbor_bin: PathBuf,
    pub github_host: Option<String>,
}

impl SetupMcpOptions {
    pub fn from_server_config(
        cfg: &ServerConfig,
        agent: Agent,
        scope: Scope,
        harbor_bin: Option<PathBuf>,
        github_host: Option<String>,
    ) -> Self {
        let bin = harbor_bin
            .unwrap_or_else(|| std::env::current_exe().unwrap_or_else(|_| PathBuf::from("harbor")));
        let host = github_host
            .or_else(|| std::env::var("HARBOR_GITHUB_HOST").ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self {
            catalog_repo: cfg.catalog_repo.clone(),
            root: cfg.root.clone(),
            home: cfg.home.clone(),
            agent,
            scope,
            harbor_bin: bin,
            github_host: host,
        }
    }
}

fn build_env_map(opts: &SetupMcpOptions) -> Map<String, Value> {
    let mut env_map = Map::new();
    if let Some(ref host) = opts.github_host {
        env_map.insert(
            "HARBOR_GITHUB_HOST".to_string(),
            Value::String(host.clone()),
        );
    }
    if let Ok(mode) = std::env::var("HARBOR_NETWORK_MODE") {
        let trimmed = mode.trim();
        if !trimmed.is_empty() {
            env_map.insert(
                "HARBOR_NETWORK_MODE".to_string(),
                Value::String(trimmed.to_string()),
            );
        }
    } else if active_proxy().is_some() {
        env_map.insert(
            "HARBOR_NETWORK_MODE".to_string(),
            Value::String("proxy-whitelist".to_string()),
        );
    }
    for proxy_key in ["HTTPS_PROXY", "HTTP_PROXY"] {
        if let Ok(val) = std::env::var(proxy_key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                env_map.insert(proxy_key.to_string(), Value::String(trimmed.to_string()));
            }
        }
    }
    if let Some(ca_path) = active_ca_bundle() {
        env_map.insert(
            "HARBOR_CA_BUNDLE".to_string(),
            Value::String(ca_path.to_string_lossy().into_owned()),
        );
    }
    env_map
}

fn read_json_object(path: &Path) -> Result<Map<String, Value>, String> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let trimmed = raw.strip_prefix('\u{feff}').unwrap_or(&raw).trim();
    if trimmed.is_empty() {
        return Ok(Map::new());
    }
    let parsed: Value = serde_json::from_str(trimmed)
        .map_err(|e| format!("invalid JSON in {}: {e}", path.display()))?;
    match parsed {
        Value::Object(map) => Ok(map),
        _ => Err(format!(
            "expected JSON object at root of {}",
            path.display()
        )),
    }
}

fn write_json_object(path: &Path, obj: &Map<String, Value>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    let mut text = serde_json::to_string_pretty(&Value::Object(obj.clone()))
        .map_err(|e| format!("serialize JSON for {}: {e}", path.display()))?;
    text.push('\n');
    std::fs::write(path, text).map_err(|e| format!("failed to write {}: {e}", path.display()))
}

fn serve_args(opts: &SetupMcpOptions) -> Vec<String> {
    let root_arg = match opts.scope {
        Scope::Project => ".".to_string(),
        Scope::Global => opts.root.to_string_lossy().into_owned(),
    };
    vec![
        "serve".to_string(),
        "--repo".to_string(),
        opts.catalog_repo.to_string_lossy().into_owned(),
        "--root".to_string(),
        root_arg,
        "--home".to_string(),
        opts.home.to_string_lossy().into_owned(),
    ]
}

#[cfg(not(target_os = "macos"))]
fn non_empty_env_path(key: &str) -> Option<PathBuf> {
    let val = std::env::var_os(key)?;
    if val.is_empty() {
        return None;
    }
    if let Some(s) = val.to_str() {
        if s.trim().is_empty() {
            return None;
        }
    }
    Some(PathBuf::from(val))
}

/// Resolves VS Code Copilot's user-level MCP configuration file path for the current OS.
pub fn vscode_global_mcp_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = non_empty_env_path("APPDATA") {
            return appdata.join("Code").join("User").join("mcp.json");
        }
        home_dir()
            .join("AppData")
            .join("Roaming")
            .join("Code")
            .join("User")
            .join("mcp.json")
    }
    #[cfg(target_os = "macos")]
    {
        home_dir()
            .join("Library")
            .join("Application Support")
            .join("Code")
            .join("User")
            .join("mcp.json")
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(xdg) = non_empty_env_path("XDG_CONFIG_HOME") {
            return xdg.join("Code").join("User").join("mcp.json");
        }
        home_dir()
            .join(".config")
            .join("Code")
            .join("User")
            .join("mcp.json")
    }
}

fn is_restricted_network_mode() -> bool {
    if let Ok(mode) = std::env::var("HARBOR_NETWORK_MODE") {
        let trimmed = mode.trim();
        if !trimmed.is_empty() {
            return matches!(
                trimmed.to_ascii_lowercase().as_str(),
                "proxy-whitelist" | "offline" | "airgapped" | "air-gapped"
            );
        }
    }
    active_proxy().is_some()
}

/// Upserts VS Code Copilot MCP config (`.vscode/mcp.json` or OS user `Code/User/mcp.json`, top-level `"servers"` key).
fn write_vscode_copilot_config(opts: &SetupMcpOptions) -> Result<PathBuf, String> {
    let path = match opts.scope {
        Scope::Project => opts.root.join(".vscode").join("mcp.json"),
        Scope::Global => vscode_global_mcp_path(),
    };
    let mut root_obj = read_json_object(&path)?;
    let servers_val = root_obj
        .entry("servers".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(servers) = servers_val.as_object_mut() else {
        return Err(format!("`servers` in {} is not an object", path.display()));
    };

    let env_map = build_env_map(opts);
    let mut entry = json!({
        "type": "stdio",
        "command": opts.harbor_bin.to_string_lossy(),
        "args": serve_args(opts),
    });
    if !env_map.is_empty() {
        entry["env"] = Value::Object(env_map);
    }
    servers.insert("skillharbor".to_string(), entry);
    write_json_object(&path, &root_obj)?;
    Ok(path)
}

/// Upserts OpenCode MCP config (`opencode.json` or `~/.config/opencode/opencode.json`, top-level `"mcp"` key).
fn write_opencode_config(opts: &SetupMcpOptions) -> Result<PathBuf, String> {
    let path = match opts.scope {
        Scope::Project => opts.root.join("opencode.json"),
        Scope::Global => home_dir()
            .join(".config")
            .join("opencode")
            .join("opencode.json"),
    };
    let mut root_obj = read_json_object(&path)?;
    if !is_restricted_network_mode() {
        root_obj
            .entry("$schema".to_string())
            .or_insert_with(|| Value::String("https://opencode.ai/config.json".to_string()));
    }
    let mcp_val = root_obj
        .entry("mcp".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(mcp_obj) = mcp_val.as_object_mut() else {
        return Err(format!("`mcp` in {} is not an object", path.display()));
    };

    let mut cmd = vec![opts.harbor_bin.to_string_lossy().into_owned()];
    cmd.extend(serve_args(opts));
    let env_map = build_env_map(opts);
    let mut entry = json!({
        "type": "local",
        "command": cmd,
        "enabled": true,
    });
    if !env_map.is_empty() {
        entry["environment"] = Value::Object(env_map);
    }
    mcp_obj.insert("skillharbor".to_string(), entry);
    write_json_object(&path, &root_obj)?;
    Ok(path)
}

/// Upserts standard `mcpServers` config (`.mcp.json` / `~/.claude/mcp.json`) for Claude Code & Codex.
fn write_standard_mcp_config(opts: &SetupMcpOptions) -> Result<PathBuf, String> {
    let path = match opts.scope {
        Scope::Project => opts.root.join(".mcp.json"),
        Scope::Global => home_dir().join(".claude").join("mcp.json"),
    };
    let mut root_obj = read_json_object(&path)?;
    let servers_val = root_obj
        .entry("mcpServers".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(servers) = servers_val.as_object_mut() else {
        return Err(format!(
            "`mcpServers` in {} is not an object",
            path.display()
        ));
    };

    let env_map = build_env_map(opts);
    let mut entry = json!({
        "command": opts.harbor_bin.to_string_lossy(),
        "args": serve_args(opts),
    });
    if !env_map.is_empty() {
        entry["env"] = Value::Object(env_map);
    }
    servers.insert("skillharbor".to_string(), entry);
    write_json_object(&path, &root_obj)?;
    Ok(path)
}

/// Injects or updates `skillharbor` MCP server definitions for the selected agent adapter(s).
pub fn setup_mcp_configs(opts: &SetupMcpOptions) -> Result<Vec<PathBuf>, String> {
    let mut written = Vec::new();
    match opts.agent {
        Agent::Copilot => {
            written.push(write_vscode_copilot_config(opts)?);
        }
        Agent::OpenCode => {
            written.push(write_opencode_config(opts)?);
        }
        Agent::Claude | Agent::Codex | Agent::All => {
            written.push(write_standard_mcp_config(opts)?);
        }
        Agent::Every => {
            written.push(write_vscode_copilot_config(opts)?);
            written.push(write_opencode_config(opts)?);
            written.push(write_standard_mcp_config(opts)?);
        }
    }
    Ok(written)
}
