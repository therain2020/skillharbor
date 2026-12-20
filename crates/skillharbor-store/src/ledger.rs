use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

use serde::{Deserialize, Serialize};

use crate::StoreError;

static COUNTER: AtomicU64 = AtomicU64::new(0);
static WRITE_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Event {
    pub id: String,
    pub ts: u64,
    pub kind: String,
    pub actor: String,
    pub subject: Option<String>,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone)]
pub struct Ledger {
    path: PathBuf,
}

impl Ledger {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn open_default() -> Self {
        Self::new(skillharbor_core::paths::ledger_file())
    }

    pub fn append(
        &self,
        kind: &str,
        actor: &str,
        subject: Option<&str>,
        payload: serde_json::Value,
    ) -> Result<Event, StoreError> {
        let event = Event {
            id: next_id(),
            ts: skillharbor_core::now_unix(),
            kind: kind.to_string(),
            actor: actor.to_string(),
            subject: subject.map(str::to_string),
            payload: skillharbor_core::redact::redact_json(&payload),
        };
        let line = format!("{}\n", serde_json::to_string(&event)?);
        let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(line.as_bytes())?;
        file.flush()?;
        Ok(event)
    }

    pub fn read_all(&self) -> Result<Vec<Event>, StoreError> {
        let text = match fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        Ok(text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| serde_json::from_str::<Event>(l).ok())
            .collect())
    }

    pub fn for_subject(&self, subject: &str) -> Result<Vec<Event>, StoreError> {
        Ok(self
            .read_all()?
            .into_iter()
            .filter(|e| e.subject.as_deref() == Some(subject))
            .collect())
    }

    pub fn find(&self, event_id: &str) -> Result<Option<Event>, StoreError> {
        Ok(self.read_all()?.into_iter().find(|e| e.id == event_id))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

fn next_id() -> String {
    let micros = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0);
    let counter = COUNTER.fetch_add(1, Ordering::SeqCst) & 0xffff;
    format!("{micros}-{}-{counter:04x}", std::process::id())
}

pub fn summarize(e: &Event) -> String {
    let mut out = e.kind.clone();
    if let Some(subject) = &e.subject {
        out.push(' ');
        out.push_str(subject);
    }
    if let Some(source) = e.payload.get("source").and_then(|v| v.as_str()) {
        out.push_str(" from ");
        out.push_str(source);
    }
    if let Some(query) = e.payload.get("query").and_then(|v| v.as_str()) {
        out.push_str(&format!(" matching \"{query}\""));
    }
    for key in ["decision", "verdict", "status"] {
        if let Some(d) = e.payload.get(key).and_then(|v| v.as_str()) {
            out.push_str(&format!(" ({d})"));
            break;
        }
    }
    if let Some(reason) = e.payload.get("reason").and_then(|v| v.as_str()) {
        out.push_str(" - ");
        out.push_str(reason);
    }
    out
}

pub fn why(events: &[Event], query: &str) -> Vec<Event> {
    let needle = query.to_lowercase();
    let mut out: Vec<Event> = events
        .iter()
        .filter(|e| {
            e.id == query
                || e.subject
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(&needle))
        })
        .cloned()
        .collect();
    out.sort_by(|a, b| a.ts.cmp(&b.ts).then_with(|| a.id.cmp(&b.id)));
    out
}
