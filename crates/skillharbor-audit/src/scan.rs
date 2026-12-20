//! Directory scanning, rule matching, scoring, decisions, and quarantine.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use skillharbor_core::hash::hash_directory;
use skillharbor_core::manifest::{SkillManifest, SKILL_FILE_NAME};
use walkdir::WalkDir;

use crate::rules::RuleSet;
use crate::{AuditError, Decision, Finding, Severity, Verdict};

const MAX_FINDINGS_PER_RULE_PER_FILE: usize = 20;
pub(crate) const MAX_EXCERPT_CHARS: usize = 120;
const MAX_FILE_BYTES: u64 = 1024 * 1024;
pub(crate) const MAX_SCORE: u32 = 1000;

const SCRIPT_EXTENSIONS: &[&str] = &[
    "sh", "bash", "zsh", "ps1", "bat", "cmd", "py", "js", "mjs", "ts",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileKind {
    Markdown,
    Script,
    Other,
}

pub(crate) struct ScannedFile {
    pub(crate) rel: String,
    pub(crate) text: String,
    pub(crate) kind: FileKind,
}

/// Audit a skill directory with the embedded default rule pack.
pub fn audit_dir(dir: &Path) -> Result<Verdict, AuditError> {
    audit_dir_with(dir, RuleSet::default_set())
}

/// Audit a skill directory using the supplied rule set.
pub fn audit_dir_with(dir: &Path, rules: &RuleSet) -> Result<Verdict, AuditError> {
    if !dir.join(SKILL_FILE_NAME).is_file() {
        return Err(AuditError::NoSkillFile(dir.display().to_string()));
    }

    let mut findings = Vec::new();
    let files = collect_text_files(dir);
    let scanned_files = files.len();
    for file in &files {
        scan_text(&file.rel, &file.text, file.kind, rules, &mut findings);
    }

    let content_hash = hash_directory(dir).map_err(|e| AuditError::Manifest(e.to_string()))?;
    let score = score_findings(&findings);
    let decision = decide(&findings);

    Ok(Verdict {
        decision,
        score,
        findings,
        scanned_files,
        content_hash,
    })
}

/// Reads all text files that the static scanner considers (sorted by relative path).
pub(crate) fn collect_text_files(dir: &Path) -> Vec<ScannedFile> {
    let mut files = Vec::new();
    for entry in WalkDir::new(dir)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.file_name() != OsStr::new(".git"))
    {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(kind) = classify_file(path) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.len() > MAX_FILE_BYTES {
            continue;
        }
        let Ok(bytes) = fs::read(path) else { continue };
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        files.push(ScannedFile {
            rel: relative_path(dir, path),
            text,
            kind,
        });
    }
    files.sort_by(|a, b| a.rel.cmp(&b.rel));
    files
}

/// Copy a skill directory into `quarantine_root/<name>-<first12 hex>` and return the dest.
pub fn quarantine(dir: &Path, quarantine_root: &Path) -> Result<PathBuf, AuditError> {
    let hash = hash_directory(dir).map_err(|e| AuditError::Manifest(e.to_string()))?;
    let hex = hash.strip_prefix("sha256:").unwrap_or(hash.as_str());
    let short: String = hex.chars().take(12).collect();

    let name = SkillManifest::from_path(dir)
        .ok()
        .map(|m| m.name)
        .or_else(|| dir.file_name().map(|n| n.to_string_lossy().to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "skill".to_string());

    fs::create_dir_all(quarantine_root)?;
    let dest = quarantine_root.join(format!("{name}-{short}"));
    if dest.exists() {
        fs::remove_dir_all(&dest)?;
    }
    copy_dir_recursive(dir, &dest)?;
    Ok(dest)
}

pub(crate) fn classify_file(path: &Path) -> Option<FileKind> {
    let name = path.file_name()?.to_string_lossy();
    if name == SKILL_FILE_NAME {
        return Some(FileKind::Markdown);
    }
    match path.extension() {
        Some(ext) => {
            let ext = ext.to_string_lossy().to_ascii_lowercase();
            if ext == "md" {
                Some(FileKind::Markdown)
            } else if SCRIPT_EXTENSIONS.contains(&ext.as_str()) {
                Some(FileKind::Script)
            } else {
                None
            }
        }
        None => Some(FileKind::Other),
    }
}

fn scan_text(rel: &str, text: &str, kind: FileKind, rules: &RuleSet, findings: &mut Vec<Finding>) {
    let applicable: Vec<_> = rules
        .iter()
        .filter(|cr| match cr.rule.applies_to.as_str() {
            "md" => kind == FileKind::Markdown,
            "script" => kind == FileKind::Script,
            "any" => true,
            _ => false,
        })
        .collect();
    if applicable.is_empty() {
        return;
    }

    let mut counts = vec![0usize; applicable.len()];
    for (idx, line) in text.lines().enumerate() {
        let line_no = idx + 1;
        for (i, cr) in applicable.iter().enumerate() {
            if counts[i] >= MAX_FINDINGS_PER_RULE_PER_FILE {
                continue;
            }
            if cr.regex.is_match(line) {
                counts[i] += 1;
                findings.push(Finding {
                    rule_id: cr.rule.id.clone(),
                    severity: cr.rule.severity.clone(),
                    category: cr.rule.category.clone(),
                    file: rel.to_string(),
                    line: line_no,
                    excerpt: make_excerpt(line),
                    message: cr.rule.message.clone(),
                });
            }
        }
    }
}

fn make_excerpt(line: &str) -> String {
    let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(MAX_EXCERPT_CHARS).collect()
}

pub(crate) fn relative_path(dir: &Path, path: &Path) -> String {
    path.strip_prefix(dir)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("/")
}

fn score_findings(findings: &[Finding]) -> u32 {
    let sum = findings
        .iter()
        .fold(0u32, |acc, f| acc.saturating_add(f.severity.weight()));
    sum.min(MAX_SCORE)
}

pub(crate) fn decide(findings: &[Finding]) -> Decision {
    if findings.iter().any(|f| f.severity == Severity::Critical) {
        Decision::Deny
    } else if findings
        .iter()
        .any(|f| matches!(f.severity, Severity::High | Severity::Medium))
    {
        Decision::Warn
    } else {
        Decision::Allow
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), AuditError> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_dir_recursive(&path, &target)?;
        } else {
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
}
