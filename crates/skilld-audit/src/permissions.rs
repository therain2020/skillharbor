//! Human-readable summary of declared manifest permissions.

use skilld_core::manifest::SkillManifest;

/// Returns human strings describing each declared permission risk.
pub fn declared_risks(m: &SkillManifest) -> Vec<String> {
    let mut out = Vec::new();
    let perms = &m.permissions;
    if perms.network {
        out.push("network access declared".to_string());
    }
    if !perms.exec.is_empty() {
        out.push(format!("exec permission: {}", perms.exec.join(", ")));
    }
    if !perms.fs.is_empty() {
        out.push(format!("filesystem access: {}", perms.fs.join(", ")));
    }
    out
}
