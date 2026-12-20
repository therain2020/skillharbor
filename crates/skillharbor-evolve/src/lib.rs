//! Self-evolution loop for skillharbor: gap log, candidate skill scaffolding, resolution tracking.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use skillharbor_core::manifest::{MAX_DESC_LEN, SKILL_FILE_NAME};
use skillharbor_store::ledger::Ledger;

const MAX_SLUG_LEN: usize = 32;
const SLUG_WORDS: usize = 4;
const FALLBACK_SLUG: &str = "skill-gap";
const MAX_TRIGGERS: usize = 5;

static COUNTER: AtomicU64 = AtomicU64::new(0);
static GAPS_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Gap {
    pub id: String,
    pub created_at: u64,
    pub query: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_by: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum EvolveError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("store error: {0}")]
    Store(String),

    #[error("already exists: {0}")]
    AlreadyExists(String),

    #[error("invalid: {0}")]
    Invalid(String),
}

pub fn gaps_path(home: &Path) -> PathBuf {
    home.join("gaps.jsonl")
}

fn ledger_path(home: &Path) -> PathBuf {
    home.join("ledger").join("events.jsonl")
}

fn next_gap_id() -> String {
    let micros = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0);
    let counter = COUNTER.fetch_add(1, Ordering::SeqCst) & 0xffff;
    format!("gap-{micros}-{counter:04x}")
}

fn lock_gaps() -> std::sync::MutexGuard<'static, ()> {
    GAPS_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn record_gap(home: &Path, query: &str, reason: &str) -> Result<Gap, EvolveError> {
    let gap = Gap {
        id: next_gap_id(),
        created_at: skillharbor_core::now_unix(),
        query: query.to_string(),
        reason: reason.to_string(),
        resolved_by: None,
    };
    let path = gaps_path(home);
    let line = format!("{}\n", serde_json::to_string(&gap)?);
    {
        let _guard = lock_gaps();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        file.write_all(line.as_bytes())?;
        file.flush()?;
    }
    let payload = serde_json::json!({
        "id": gap.id,
        "query": gap.query,
        "reason": gap.reason,
    });
    Ledger::new(ledger_path(home))
        .append("gap", "system", None, payload)
        .map_err(|e| EvolveError::Store(e.to_string()))?;
    Ok(gap)
}

pub fn list_gaps(home: &Path) -> Result<Vec<Gap>, EvolveError> {
    let text = match fs::read_to_string(gaps_path(home)) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    Ok(text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str::<Gap>(line).ok())
        .collect())
}

pub fn open_gaps(home: &Path) -> Result<Vec<Gap>, EvolveError> {
    Ok(list_gaps(home)?
        .into_iter()
        .filter(|gap| gap.resolved_by.is_none())
        .collect())
}

/// Kebab-case skill name: lowercase ASCII alnum words joined by `-`, max 32 chars.
pub fn slugify(query: &str) -> String {
    let lower = query.to_ascii_lowercase();
    let mut slug = String::new();
    for token in lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .take(SLUG_WORDS)
    {
        let remaining = MAX_SLUG_LEN.saturating_sub(slug.len());
        if remaining == 0 {
            break;
        }
        if slug.is_empty() {
            let take = token.len().min(remaining);
            slug.push_str(&token[..take]);
        } else {
            if token.len() + 1 > remaining {
                break;
            }
            slug.push('-');
            slug.push_str(token);
        }
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        FALLBACK_SLUG.to_string()
    } else {
        slug.to_string()
    }
}

pub fn scaffold_skill(gap: &Gap, out_dir: &Path) -> Result<PathBuf, EvolveError> {
    let slug = slugify(&gap.query);
    let dir = out_dir.join(&slug);
    if dir.exists() {
        return Err(EvolveError::AlreadyExists(dir.display().to_string()));
    }
    fs::create_dir_all(out_dir)?;
    match fs::create_dir(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {
            return Err(EvolveError::AlreadyExists(dir.display().to_string()))
        }
        Err(e) => return Err(e.into()),
    }
    fs::write(
        dir.join(SKILL_FILE_NAME),
        render_skill_md(&slug, &gap.query),
    )?;
    Ok(dir)
}

pub fn resolve_gap(home: &Path, gap_id: &str, skill_name: &str) -> Result<Gap, EvolveError> {
    let path = gaps_path(home);
    let updated = {
        let _guard = lock_gaps();
        let mut gaps = list_gaps(home)?;
        let idx = gaps
            .iter()
            .position(|gap| gap.id == gap_id)
            .ok_or_else(|| EvolveError::Invalid(format!("gap not found: {gap_id}")))?;
        if gaps[idx].resolved_by.is_some() {
            return Err(EvolveError::Invalid(format!(
                "gap already resolved: {gap_id}"
            )));
        }
        gaps[idx].resolved_by = Some(skill_name.to_string());
        let updated = gaps[idx].clone();
        let mut content = String::new();
        for gap in &gaps {
            content.push_str(&serde_json::to_string(gap)?);
            content.push('\n');
        }
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let tmp = path.with_extension("jsonl.tmp");
        fs::write(&tmp, content)?;
        fs::rename(&tmp, &path)?;
        updated
    };
    let payload = serde_json::json!({
        "gap_id": gap_id,
        "skill": skill_name,
    });
    Ledger::new(ledger_path(home))
        .append("scaffold", "system", Some(skill_name), payload)
        .map_err(|e| EvolveError::Store(e.to_string()))?;
    Ok(updated)
}

fn render_skill_md(slug: &str, query: &str) -> String {
    let query_line = collapse_whitespace(query);
    let description = truncate_chars(
        &format!("Apply when: {query_line} (auto-scaffolded candidate)"),
        MAX_DESC_LEN,
    );
    let triggers = keywords(query);
    let title = title_case(&query_line);
    let mut out = String::new();
    out.push_str("---\n");
    out.push_str(&format!("name: {slug}\n"));
    out.push_str(&format!(
        "description: \"{}\"\n",
        escape_yaml_double(&description)
    ));
    out.push_str("version: \"0.1.0\"\n");
    out.push_str("license: \"MIT\"\n");
    if triggers.is_empty() {
        out.push_str("triggers: []\n");
    } else {
        out.push_str("triggers:\n");
        for trigger in &triggers {
            out.push_str(&format!("  - \"{}\"\n", escape_yaml_double(trigger)));
        }
    }
    out.push_str("permissions:\n  network: false\n  exec: []\n  fs: []\n");
    out.push_str("---\n\n");
    out.push_str(&format!(
        "# {title}\n\n## When to use\n\n{}\n\n## Steps\n\n1. TODO: describe the procedure\n\n## Verify\n\n- TODO: how to check the result\n",
        query.trim()
    ));
    out
}

fn keywords(query: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for token in query.split(|c: char| !c.is_alphanumeric()) {
        let token = token.to_lowercase();
        if token.chars().count() >= 3 && !out.contains(&token) {
            out.push(token);
            if out.len() >= MAX_TRIGGERS {
                break;
            }
        }
    }
    out
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn title_case(line: &str) -> String {
    line.split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let end = text
        .char_indices()
        .nth(max)
        .map(|(idx, _)| idx)
        .unwrap_or(text.len());
    text[..end].to_string()
}

fn escape_yaml_double(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' | '\t' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}
