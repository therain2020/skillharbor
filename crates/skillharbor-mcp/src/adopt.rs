//! Adopt pre-existing local skills from host agent folders into `~/.harbor/adopted/`.
//!
//! Solves the "too many installed skills bloat host agent context" problem:
//! moves unmanaged skills out of `.github/skills`, `.opencode/skills`, `.claude/skills`,
//! and `.agents/skills` (keeping `skill-ops` and explicit `--keep` pins), builds a local
//! static BM25 index under `<home>/adopted/`, and serves them on demand via MCP within
//! the 300-token metadata budget.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use skillharbor_catalog::catalog::{
    load_manifest, save_manifest, CatalogEntry, Manifest, CATALOG_DIR, MANIFEST_SCHEMA,
};
use skillharbor_core::hash::hash_directory;
use skillharbor_core::lock::{Lockfile, LOCKFILE_NAME};
use skillharbor_core::manifest::{SkillManifest, SKILL_FILE_NAME};
use skillharbor_core::now_unix;
use skillharbor_core::paths::{home_dir, skill_target_dirs, Agent};
use skillharbor_site::write_static_artifacts;

pub const ADOPTED_REPO_SUBDIR: &str = "adopted";
pub const META_SKILL_NAME: &str = "skill-ops";
pub const HOST_CONTEXT_WARN_THRESHOLD: usize = 3;

#[derive(Debug, Clone)]
pub struct AdoptOptions {
    pub root: PathBuf,
    pub home: PathBuf,
    pub agent: Agent,
    /// Additional skill names to keep pinned in host directories alongside `skill-ops`.
    pub keep: Vec<String>,
    /// Also scan common user-global skill directories matching `agent`.
    pub include_global: bool,
    pub dry_run: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdoptReport {
    pub adopted: Vec<String>,
    pub kept: Vec<String>,
    pub adopted_repo: String,
    pub removed_dirs: Vec<String>,
    pub indexed_skills: usize,
    pub dry_run: bool,
}

pub fn adopted_repo_dir(home: &Path) -> PathBuf {
    home.join(ADOPTED_REPO_SUBDIR)
}

/// Returns common user-level skill directories for the selected agent adapter(s).
pub fn global_skill_scan_dirs(user_home: &Path, agent: Agent) -> Vec<PathBuf> {
    match agent {
        Agent::Claude => vec![user_home.join(".claude").join("skills")],
        Agent::Codex => vec![user_home.join(".agents").join("skills")],
        Agent::Copilot => vec![
            user_home.join(".github").join("skills"),
            user_home.join(".copilot").join("skills"),
        ],
        Agent::OpenCode => vec![
            user_home.join(".opencode").join("skills"),
            user_home.join(".config").join("opencode").join("skills"),
        ],
        Agent::All => vec![
            user_home.join(".claude").join("skills"),
            user_home.join(".agents").join("skills"),
        ],
        Agent::Every => vec![
            user_home.join(".claude").join("skills"),
            user_home.join(".agents").join("skills"),
            user_home.join(".github").join("skills"),
            user_home.join(".copilot").join("skills"),
            user_home.join(".opencode").join("skills"),
            user_home.join(".config").join("opencode").join("skills"),
        ],
    }
}

fn prune_lockfile(lock_path: &Path, adopted_names: &BTreeSet<String>) {
    if !lock_path.is_file() {
        return;
    }
    if let Ok(raw) = std::fs::read_to_string(lock_path) {
        if let Ok(mut lock) = serde_json::from_str::<Lockfile>(&raw) {
            let before = lock.skills.len();
            lock.skills.retain(|s| !adopted_names.contains(&s.name));
            if lock.skills.len() != before {
                if let Ok(mut text) = serde_json::to_string_pretty(&lock) {
                    text.push('\n');
                    let _ = std::fs::write(lock_path, text);
                }
            }
        }
    }
}

fn should_keep(name: &str, extra_keep: &BTreeSet<String>) -> bool {
    name.eq_ignore_ascii_case(META_SKILL_NAME) || extra_keep.contains(&name.to_ascii_lowercase())
}

fn copy_tree_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("failed to create {}: {e}", dst.display()))?;
    for entry in
        std::fs::read_dir(src).map_err(|e| format!("failed to read {}: {e}", src.display()))?
    {
        let entry = entry.map_err(|e| e.to_string())?;
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        let name = entry.file_name();
        if name.to_string_lossy() == ".git" {
            continue;
        }
        let target = dst.join(&name);
        if file_type.is_dir() {
            copy_tree_recursive(&entry.path(), &target)?;
        } else if file_type.is_file() {
            std::fs::copy(entry.path(), &target).map_err(|e| {
                format!(
                    "copy {} -> {}: {e}",
                    entry.path().display(),
                    target.display()
                )
            })?;
        }
    }
    Ok(())
}

/// Counts distinct non-`skill-ops` skill directories currently sitting in host agent folders.
pub fn count_unmanaged_host_skills(root: &Path) -> Vec<String> {
    let mut names = BTreeSet::new();
    for dir in skill_target_dirs(root, Agent::Every) {
        let Ok(read_dir) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read_dir.flatten() {
            let path = entry.path();
            if !path.is_dir() || !path.join(SKILL_FILE_NAME).is_file() {
                continue;
            }
            let Some(folder_name) = path.file_name().map(|n| n.to_string_lossy().to_string())
            else {
                continue;
            };
            if folder_name.starts_with('.') || folder_name.eq_ignore_ascii_case(META_SKILL_NAME) {
                continue;
            }
            names.insert(folder_name);
        }
    }
    names.into_iter().collect()
}

/// Moves pre-existing host skills into `<home>/adopted/`, builds a local static BM25 index,
/// backs up and removes the host copies, and cleans `skills-lock.json` entries for adopted skills.
pub fn adopt_local_skills(opts: &AdoptOptions) -> Result<AdoptReport, String> {
    let keep_set: BTreeSet<String> = opts
        .keep
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();

    let adopted_repo = adopted_repo_dir(&opts.home);
    let adopted_catalog = adopted_repo.join(CATALOG_DIR);
    let backup_root = opts.home.join("backups");

    let mut discovered: Vec<(String, PathBuf)> = Vec::new();
    let mut kept_set: BTreeSet<String> = BTreeSet::new();

    let user_home = home_dir();
    let mut candidate_dirs = skill_target_dirs(&opts.root, opts.agent);
    if opts.include_global {
        candidate_dirs.extend(global_skill_scan_dirs(&user_home, opts.agent));
    }
    let mut seen_dirs: BTreeSet<PathBuf> = BTreeSet::new();

    for target_dir in candidate_dirs {
        if !target_dir.is_dir() {
            continue;
        }
        let canon = std::fs::canonicalize(&target_dir).unwrap_or_else(|_| target_dir.clone());
        if !seen_dirs.insert(canon) {
            continue;
        }
        let entries = std::fs::read_dir(&target_dir)
            .map_err(|e| format!("failed to scan {}: {e}", target_dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            if !path.is_dir() || !path.join(SKILL_FILE_NAME).is_file() {
                continue;
            }
            let folder_name = entry.file_name().to_string_lossy().to_string();
            if folder_name.starts_with('.') {
                continue;
            }
            if should_keep(&folder_name, &keep_set) {
                kept_set.insert(folder_name);
                continue;
            }
            discovered.push((folder_name, path));
        }
    }

    discovered.sort_by(|a, b| a.0.cmp(&b.0));

    if opts.dry_run {
        let unique_names: BTreeSet<String> = discovered.iter().map(|(n, _)| n.clone()).collect();
        return Ok(AdoptReport {
            adopted: unique_names.into_iter().collect(),
            kept: kept_set.into_iter().collect(),
            adopted_repo: adopted_repo.to_string_lossy().into_owned(),
            removed_dirs: discovered
                .iter()
                .map(|(_, p)| p.to_string_lossy().into_owned())
                .collect(),
            indexed_skills: 0,
            dry_run: true,
        });
    }

    std::fs::create_dir_all(&adopted_catalog)
        .map_err(|e| format!("create {}: {e}", adopted_catalog.display()))?;
    std::fs::create_dir_all(&backup_root)
        .map_err(|e| format!("create {}: {e}", backup_root.display()))?;

    let now = now_unix();
    let mut manifest = load_manifest(&adopted_repo).unwrap_or_else(|_| Manifest {
        schema: MANIFEST_SCHEMA,
        generated_at: now,
        entries: Vec::new(),
    });

    let mut adopted_names = BTreeSet::new();
    let mut prune_names = BTreeSet::new();
    let mut removed_dirs = Vec::new();

    for (idx, (folder_name, src_dir)) in discovered.into_iter().enumerate() {
        let parsed = SkillManifest::from_path(&src_dir).ok();
        let canonical_name = if folder_name.contains("--") {
            folder_name.clone()
        } else {
            parsed
                .as_ref()
                .map(|m| m.name.trim().to_string())
                .filter(|n| !n.is_empty() && !n.contains(['/', '\\']))
                .unwrap_or_else(|| folder_name.clone())
        };
        prune_names.insert(canonical_name.clone());
        prune_names.insert(folder_name.clone());

        if adopted_names.insert(canonical_name.clone()) {
            let dest_dir = adopted_catalog.join(&canonical_name);
            if dest_dir.exists() {
                std::fs::remove_dir_all(&dest_dir)
                    .map_err(|e| format!("clean {}: {e}", dest_dir.display()))?;
            }
            copy_tree_recursive(&src_dir, &dest_dir)?;
            let content_hash = hash_directory(&dest_dir).unwrap_or_default();

            let entry = CatalogEntry {
                name: canonical_name.clone(),
                description: parsed
                    .as_ref()
                    .map(|m| m.description.clone())
                    .filter(|d| !d.trim().is_empty())
                    .unwrap_or_else(|| format!("Adopted local skill `{canonical_name}`")),
                version: parsed.as_ref().and_then(|m| m.version.clone()),
                license: parsed.as_ref().and_then(|m| m.license.clone()),
                triggers: parsed
                    .as_ref()
                    .map(|m| m.triggers.clone())
                    .unwrap_or_default(),
                scenarios: Vec::new(),
                source: "local-adopted".to_string(),
                source_repo: None,
                source_path: None,
                source_commit: None,
                content_hash: content_hash.clone(),
                catalog_hash: Some(content_hash),
                team: None,
                tier: Some("local".to_string()),
                visibility: "org".to_string(),
                environment: parsed
                    .as_ref()
                    .map(|m| m.environment.clone())
                    .unwrap_or_default(),
                path: format!("{CATALOG_DIR}/{canonical_name}"),
                synced_at: now,
                deprecated: false,
                revoked: false,
                revoked_reason: None,
            };

            if let Some(existing) = manifest
                .entries
                .iter_mut()
                .find(|e| e.name == canonical_name)
            {
                *existing = entry;
            } else {
                manifest.entries.push(entry);
            }
        }

        let backup_dest = backup_root.join(format!("adopted-{folder_name}-{now}-{idx}"));
        let _ = copy_tree_recursive(&src_dir, &backup_dest);
        std::fs::remove_dir_all(&src_dir)
            .map_err(|e| format!("remove host skill {}: {e}", src_dir.display()))?;

        removed_dirs.push(src_dir.to_string_lossy().into_owned());
    }

    manifest.entries.sort_by(|a, b| a.name.cmp(&b.name));
    manifest.generated_at = now;
    save_manifest(&adopted_repo, &manifest).map_err(|e| e.to_string())?;
    write_static_artifacts(&adopted_repo).map_err(|e| e.to_string())?;

    // Prune adopted skills from host skills-lock.json so lockfile reflects active pinned skills only.
    prune_lockfile(&opts.root.join(LOCKFILE_NAME), &prune_names);
    if opts.include_global {
        let root_canon = std::fs::canonicalize(&opts.root).unwrap_or_else(|_| opts.root.clone());
        let home_canon = std::fs::canonicalize(&user_home).unwrap_or_else(|_| user_home.clone());
        if home_canon != root_canon {
            prune_lockfile(&user_home.join(LOCKFILE_NAME), &prune_names);
        }
    }

    Ok(AdoptReport {
        adopted: adopted_names.into_iter().collect(),
        kept: kept_set.into_iter().collect(),
        adopted_repo: adopted_repo.to_string_lossy().into_owned(),
        removed_dirs,
        indexed_skills: manifest.entries.len(),
        dry_run: false,
    })
}
