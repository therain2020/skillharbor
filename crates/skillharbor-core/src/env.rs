use std::env;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::github::active_proxy;

/// Declared runtime/network/OS requirements for a skill.
///
/// Empty/None fields mean "no special requirement" (compatible everywhere).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct EnvironmentSpec {
    /// Required runtime: `prompt-only` (default), `python3`, `node`, `shell`, etc.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<String>,
    /// Required network access: `offline` (default), `proxy-whitelist`, `internet`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<String>,
    /// Supported operating systems (e.g. `["linux", "windows", "macos"]`). Empty = any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub os: Vec<String>,
}

impl EnvironmentSpec {
    pub fn is_empty(&self) -> bool {
        self.runtime.is_none() && self.network.is_none() && self.os.is_empty()
    }

    /// Short human-readable summary badges (e.g. `["prompt-only", "offline"]`).
    pub fn badges(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(rt) = self.runtime.as_deref().filter(|s| !s.is_empty()) {
            out.push(format!("runtime:{rt}"));
        }
        if let Some(net) = self.network.as_deref().filter(|s| !s.is_empty()) {
            out.push(format!("net:{net}"));
        }
        if !self.os.is_empty() {
            out.push(format!("os:{}", self.os.join("/")));
        }
        out
    }
}

/// Detected capabilities of the local machine where skills are installed/executed.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostEnvironment {
    pub os: String,
    pub has_python3: bool,
    pub has_node: bool,
    /// `offline` | `proxy-whitelist` | `internet`
    pub network_mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<String>,
}

impl HostEnvironment {
    /// Detects local OS, runtimes on `PATH`, and network mode without spawning child processes.
    pub fn detect() -> Self {
        let os = std::env::consts::OS.to_ascii_lowercase();
        let has_python3 = has_executable("python3") || has_executable("python");
        let has_node = has_executable("node");
        let proxy = active_proxy();
        let network_mode = env::var("HARBOR_NETWORK_MODE")
            .ok()
            .map(|v| v.trim().to_ascii_lowercase())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| {
                if proxy.is_some() {
                    "proxy-whitelist".to_string()
                } else {
                    "internet".to_string()
                }
            });
        Self {
            os,
            has_python3,
            has_node,
            network_mode,
            proxy,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompatibilityReport {
    pub compatible: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blockers: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

fn network_rank(mode: &str) -> u8 {
    match mode.trim().to_ascii_lowercase().as_str() {
        "" | "offline" | "none" => 0,
        "proxy-whitelist" | "proxy" | "intranet" => 1,
        "internet" | "online" => 2,
        _ => 1,
    }
}

/// Evaluates whether a skill's declared environment requirements can run on `host`.
pub fn check_compatibility(spec: &EnvironmentSpec, host: &HostEnvironment) -> CompatibilityReport {
    let mut blockers = Vec::new();
    let mut warnings = Vec::new();

    if !spec.os.is_empty() {
        let host_os = host.os.to_ascii_lowercase();
        let matched = spec
            .os
            .iter()
            .any(|o| o.trim().eq_ignore_ascii_case(&host_os));
        if !matched {
            blockers.push(format!(
                "unsupported OS: skill requires [{}], current host is `{}`",
                spec.os.join(", "),
                host.os
            ));
        }
    }

    if let Some(rt) = spec
        .runtime
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        match rt.to_ascii_lowercase().as_str() {
            "prompt-only" | "prompt" | "none" => {}
            "python" | "python3" => {
                if !host.has_python3 {
                    blockers.push(
                        "missing runtime `python3`: not found on PATH (install python3 or use a prompt-only alternative)".to_string(),
                    );
                }
            }
            "node" | "nodejs" => {
                if !host.has_node {
                    blockers.push(
                        "missing runtime `node`: not found on PATH (install Node.js or use a prompt-only alternative)".to_string(),
                    );
                }
            }
            other => {
                if !has_executable(other) {
                    warnings.push(format!("declared runtime `{other}` was not found on PATH"));
                }
            }
        }
    }

    if let Some(net) = spec
        .network
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let needed = network_rank(net);
        let available = network_rank(&host.network_mode);
        if needed > available {
            blockers.push(format!(
                "network mismatch: skill requires `{net}`, current host mode is `{}` (set HARBOR_NETWORK_MODE or check proxy whitelist)",
                host.network_mode
            ));
        }
    }

    CompatibilityReport {
        compatible: blockers.is_empty(),
        blockers,
        warnings,
    }
}

fn has_executable(name: &str) -> bool {
    let Some(path_var) = env::var_os("PATH") else {
        return false;
    };
    let exts: Vec<String> = if cfg!(windows) {
        env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT;.COM".to_string())
            .split(';')
            .map(|e| e.trim().to_ascii_lowercase())
            .filter(|e| !e.is_empty())
            .collect()
    } else {
        vec![String::new()]
    };

    for dir in env::split_paths(&path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let direct = dir.join(name);
        if direct.is_file() {
            return true;
        }
        if cfg!(windows) {
            for ext in &exts {
                let candidate: PathBuf = dir.join(format!("{name}{ext}"));
                if candidate.is_file() {
                    return true;
                }
            }
        }
    }
    false
}
