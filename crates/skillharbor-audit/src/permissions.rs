//! Permission manifest static enforcement and declared-permission summaries.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use skillharbor_core::manifest::{Permissions, SkillManifest, SKILL_FILE_NAME};

use crate::scan::{audit_dir, collect_text_files, decide, MAX_EXCERPT_CHARS, MAX_SCORE};
use crate::{AuditError, Finding, Severity, Verdict};

static NETWORK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\bcurl\b|\bwget\b|\brequests\.(?:get|post|put|patch|delete|request)\b|\burllib\b|\bhttp\.client\b|https?://|\bfetch\s*\(|Invoke-WebRequest|Invoke-RestMethod|net\.connect|\breqwest\b|\bhttpx?\.",
    )
    .expect("network regex compiles")
});

static FS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"~/|/etc/|(?i:[a-z]:\\users|%userprofile%|\$home)|(?i:\.ssh\b|\.aws\b|\.env\b)")
        .expect("filesystem regex compiles")
});

const SCRIPT_RULES: &[(&str, &[&str])] = &[
    ("py", &["python", "python3", "py"]),
    ("sh", &["bash", "sh", "shell"]),
    ("bash", &["bash", "sh", "shell"]),
    ("zsh", &["bash", "sh", "zsh", "shell"]),
    ("ps1", &["powershell", "pwsh"]),
    ("bat", &["cmd", "bat"]),
    ("cmd", &["cmd", "bat"]),
    ("js", &["node"]),
    ("mjs", &["node"]),
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PermissionViolation {
    pub rule_id: String,
    pub file: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct PermissionCheck {
    pub violations: Vec<PermissionViolation>,
    pub declared: Permissions,
}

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

/// Checks skill contents against the permissions declared in the manifest.
pub fn check_permissions(dir: &Path) -> Result<PermissionCheck, AuditError> {
    if !dir.join(SKILL_FILE_NAME).is_file() {
        return Err(AuditError::NoSkillFile(dir.display().to_string()));
    }
    let manifest =
        SkillManifest::from_path(dir).map_err(|e| AuditError::Manifest(e.to_string()))?;
    let perms = manifest.permissions;
    let mut violations = Vec::new();

    for file in collect_text_files(dir) {
        if !perms.network && NETWORK_RE.is_match(&file.text) {
            violations.push(PermissionViolation {
                rule_id: "perm-undeclared-network".to_string(),
                file: file.rel.clone(),
                message: "File uses network access but permissions.network is false.".to_string(),
            });
        }
        if let Some((ext, allowed)) = script_requirement(&file.rel) {
            if perms.exec.is_empty() {
                violations.push(PermissionViolation {
                    rule_id: "perm-undeclared-exec".to_string(),
                    file: file.rel.clone(),
                    message: format!("Script file .{ext} present but permissions.exec is empty."),
                });
            } else if !exec_covers(&perms.exec, allowed) {
                violations.push(PermissionViolation {
                    rule_id: "perm-exec-not-declared".to_string(),
                    file: file.rel.clone(),
                    message: format!(
                        "Script file .{ext} requires one of [{}] in permissions.exec.",
                        allowed.join(", ")
                    ),
                });
            }
        }
        if perms.fs.is_empty() && FS_RE.is_match(&file.text) {
            violations.push(PermissionViolation {
                rule_id: "perm-fs-undeclared".to_string(),
                file: file.rel.clone(),
                message: "File references user-sensitive paths but permissions.fs is empty."
                    .to_string(),
            });
        }
    }

    Ok(PermissionCheck {
        violations,
        declared: perms,
    })
}

/// Static audit plus permission-violation findings and decision recomputation.
pub fn audit_dir_with_permissions(dir: &Path) -> Result<Verdict, AuditError> {
    let mut verdict = audit_dir(dir)?;
    let check = check_permissions(dir)?;
    for violation in check.violations {
        let excerpt: String = violation.message.chars().take(MAX_EXCERPT_CHARS).collect();
        verdict.score = verdict
            .score
            .saturating_add(Severity::High.weight())
            .min(MAX_SCORE);
        verdict.findings.push(Finding {
            rule_id: violation.rule_id,
            severity: Severity::High,
            category: "permissions".to_string(),
            file: violation.file,
            line: 1,
            excerpt,
            message: violation.message,
        });
    }
    verdict.decision = decide(&verdict.findings);
    Ok(verdict)
}

fn script_requirement(rel: &str) -> Option<(&'static str, &'static [&'static str])> {
    let ext = Path::new(rel).extension()?.to_string_lossy();
    let ext = ext.to_ascii_lowercase();
    SCRIPT_RULES
        .iter()
        .find(|(e, _)| *e == ext)
        .map(|(e, allowed)| (*e, *allowed))
}

fn exec_covers(exec: &[String], allowed: &[&str]) -> bool {
    exec.iter().any(|entry| {
        let entry = entry.trim().to_ascii_lowercase();
        allowed.iter().any(|tok| entry_matches(&entry, tok))
    })
}

fn entry_matches(entry: &str, token: &str) -> bool {
    match entry.strip_prefix(token) {
        Some(rest) => {
            rest.is_empty()
                || matches!(
                    rest.as_bytes()[0],
                    b' ' | b'(' | b':' | b'.' | b'-' | b'0'..=b'9'
                )
        }
        None => false,
    }
}
