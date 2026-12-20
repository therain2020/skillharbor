use std::path::Path;

use sha2::{Digest, Sha256};
use walkdir::WalkDir;

use crate::error::{Result, SkillharborError};

/// File names/dirs ignored when hashing a skill directory.
const IGNORED: &[&str] = &[".git", ".DS_Store", "Thumbs.db", ".harbor"];

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Canonical prefixed form stored in lockfiles and verdicts.
pub fn sha256_prefixed(bytes: &[u8]) -> String {
    format!("sha256:{}", sha256_hex(bytes))
}

/// Deterministic hash of a directory tree: sorted relative paths (forward slashes),
/// per-file content hash, and file length. Empty directories are ignored.
pub fn hash_directory(dir: &Path) -> Result<String> {
    let mut entries: Vec<(String, String, u64)> = Vec::new();
    for entry in WalkDir::new(dir).follow_links(false).into_iter() {
        let entry =
            entry.map_err(|e| SkillharborError::Other(format!("walk {}: {e}", dir.display())))?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let rel = path
            .strip_prefix(dir)
            .map_err(|e| SkillharborError::Other(e.to_string()))?
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("/");
        if rel.split('/').any(|seg| IGNORED.contains(&seg)) {
            continue;
        }
        let bytes = std::fs::read(path)?;
        let len = bytes.len() as u64;
        entries.push((rel, sha256_hex(&bytes), len));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut hasher = Sha256::new();
    for (rel, file_hash, len) in &entries {
        hasher.update(rel.as_bytes());
        hasher.update([0]);
        hasher.update(len.to_string().as_bytes());
        hasher.update([0]);
        hasher.update(file_hash.as_bytes());
        hasher.update(b"\n");
    }
    Ok(format!("sha256:{}", hex::encode(hasher.finalize())))
}
