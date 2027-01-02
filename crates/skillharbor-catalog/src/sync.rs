use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use skillharbor_core::hash::hash_directory;
use skillharbor_core::manifest::{SkillManifest, SKILL_FILE_NAME};
use skillharbor_core::now_unix;
use skillharbor_core::source::SourceRef;
use skillharbor_format::{
    lint_str, normalize_str, parse_canonical, read_meta, write_meta, SkillMeta,
};
use walkdir::WalkDir;

use crate::catalog::{
    catalog_dir, is_variant_path, load_deprecated, load_manifest, read_json_opt, restricted_dir,
    restricted_pointer_path, restricted_pointer_rel, save_conflicts, save_deprecated,
    save_manifest, variant_canonical_skill_name, variant_entry_name, variants_dir, write_json,
    CatalogEntry, Conflict, ConflictEntry, DeprecatedEntry, Manifest, RestrictedPointer,
    CATALOG_DIR, INDEX_DIR, MANIFEST_SCHEMA, OVERRIDES_FILE, RESTRICTED_DIR, SOURCES_STATE_FILE,
    SYNC_PLAN_FILE, VARIANTS_DIR,
};
use crate::sources::{SourceConfig, SourceEntry};
use crate::CatalogError;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SkillChange {
    pub name: String,
    pub source: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_hash: Option<String>,
    #[serde(default)]
    pub files_changed: usize,
    #[serde(default)]
    pub lines_added: usize,
    #[serde(default)]
    pub lines_removed: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renamed_from: Option<String>,
    #[serde(default)]
    pub lint_errors: usize,
    #[serde(default)]
    pub lint_warnings: usize,
    #[serde(default)]
    pub diff_summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SyncPlan {
    #[serde(default)]
    pub generated_at: u64,
    #[serde(default)]
    pub changes: Vec<SkillChange>,
    #[serde(default)]
    pub skipped_sources: Vec<String>,
    #[serde(default)]
    pub conflicts: Vec<Conflict>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct ApplyStats {
    pub added: usize,
    pub changed: usize,
    pub renamed: usize,
    pub removed: usize,
    pub conflicts: usize,
    pub manifest_entries: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct SourceState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_commit: Option<String>,
    #[serde(default)]
    pub synced_at: u64,
}

pub type SourcesState = BTreeMap<String, SourceState>;

pub struct SyncOptions {
    pub repo_root: PathBuf,
    /// If Some, only process this source name.
    pub source_filter: Option<String>,
    /// GitHub token for API/private repos (optional).
    pub github_token: Option<String>,
    /// Offline hook: GitHub sources are skipped without touching the network.
    pub offline: bool,
}

impl SyncOptions {
    pub fn new(repo_root: PathBuf) -> Self {
        Self {
            repo_root,
            source_filter: None,
            github_token: None,
            offline: false,
        }
    }
}

#[derive(Debug, Clone)]
struct DiscoveredSkill {
    name: String,
    description: String,
    version: Option<String>,
    triggers: Vec<String>,
    scenarios: Vec<String>,
    dir: PathBuf,
    rel_path: String,
    content_hash: String,
    lint_errors: usize,
    lint_warnings: usize,
}

#[derive(Debug, Clone)]
struct ExistingSkill {
    name: String,
    content_hash: String,
    version: Option<String>,
    team: Option<String>,
    source_commit: Option<String>,
    visibility: String,
    path: String,
    dir: PathBuf,
}

struct PreparedSource {
    _guard: Option<tempfile::TempDir>,
    commit: Option<String>,
    skills: BTreeMap<String, DiscoveredSkill>,
}

#[derive(Debug, Default)]
struct DirDiff {
    files_changed: usize,
    lines_added: usize,
    lines_removed: usize,
    summary: String,
}

pub fn load_sources_state(repo_root: &Path) -> Result<SourcesState, CatalogError> {
    Ok(
        read_json_opt::<SourcesState>(&repo_root.join(INDEX_DIR).join(SOURCES_STATE_FILE))?
            .unwrap_or_default(),
    )
}

pub fn save_sources_state(repo_root: &Path, state: &SourcesState) -> Result<(), CatalogError> {
    write_json(&repo_root.join(INDEX_DIR).join(SOURCES_STATE_FILE), state)
}

pub fn load_overrides(repo_root: &Path) -> Result<HashMap<String, String>, CatalogError> {
    let path = repo_root.join(OVERRIDES_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(e) => return Err(e.into()),
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if text.trim().is_empty() {
        return Ok(HashMap::new());
    }

    #[derive(Deserialize, Default)]
    struct OverridesFile {
        #[serde(default)]
        recommend: HashMap<String, String>,
    }

    let parsed: Option<OverridesFile> = serde_yaml_ng::from_str(text)?;
    Ok(parsed.map(|p| p.recommend).unwrap_or_default())
}

pub fn plan_sync(cfg: &SourceConfig, opts: &SyncOptions) -> Result<SyncPlan, CatalogError> {
    let repo_root = &opts.repo_root;
    let manifest = load_manifest(repo_root)?;
    let state = load_sources_state(repo_root)?;
    let overrides = load_overrides(repo_root)?;

    let mut plan = SyncPlan {
        generated_at: now_unix(),
        changes: Vec::new(),
        skipped_sources: Vec::new(),
        conflicts: Vec::new(),
    };

    let existing = existing_by_source(repo_root, cfg, &manifest);
    let mut views: Vec<(String, BTreeMap<String, ConflictEntry>)> = cfg
        .sources
        .iter()
        .map(|s| {
            let map = existing
                .get(&s.name)
                .map(|m| {
                    m.iter()
                        .map(|(k, e)| {
                            (
                                k.clone(),
                                ConflictEntry {
                                    source: s.name.clone(),
                                    content_hash: e.content_hash.clone(),
                                    version: e.version.clone(),
                                    team: e.team.clone(),
                                    source_commit: e.source_commit.clone(),
                                },
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            (s.name.clone(), map)
        })
        .collect();

    for (idx, src) in cfg.sources.iter().enumerate() {
        if let Some(filter) = &opts.source_filter {
            if &src.name != filter {
                continue;
            }
        }

        let prepared = if src.kind == "github" {
            if opts.offline {
                plan.skipped_sources.push(src.name.clone());
                continue;
            }
            let commit =
                resolve_github_commit(&src.location, &src.branch, opts.github_token.as_deref())?;
            let prev = state.get(&src.name).and_then(|s| s.last_commit.as_deref());
            let has_entries = manifest
                .entries
                .iter()
                .any(|e| e.source == src.name && !e.deprecated);
            if prev == Some(commit.as_str()) && has_entries {
                plan.skipped_sources.push(src.name.clone());
                continue;
            }
            prepare_github(src, opts.github_token.as_deref(), Some(&commit))?
        } else if src.kind == "dir" {
            let root = source_root(src);
            let skills = discover_skills(&root)?;
            PreparedSource {
                _guard: None,
                commit: None,
                skills,
            }
        } else {
            return Err(CatalogError::Invalid(format!(
                "unknown source kind: {}",
                src.kind
            )));
        };

        let empty = BTreeMap::new();
        let old = existing.get(&src.name).unwrap_or(&empty);
        let commit = prepared.commit.clone();

        let mut changes: Vec<SkillChange> = Vec::new();
        let mut added_candidates: Vec<&DiscoveredSkill> = Vec::new();
        let mut removed_candidates: Vec<&ExistingSkill> = Vec::new();

        let src_restricted = is_restricted_visibility(&src.visibility);
        let src_visibility = canonical_visibility(&src.visibility);

        for (name, skill) in &prepared.skills {
            match old.get(name) {
                Some(ex)
                    if ex.content_hash == skill.content_hash
                        && (ex.path == expected_manifest_path(name, src_restricted)
                            || ex.path
                                == expected_variant_path(&src.name, name, src_restricted))
                        && canonical_visibility(&ex.visibility) == src_visibility =>
                {
                    changes.push(SkillChange {
                        name: name.clone(),
                        source: src.name.clone(),
                        kind: "unchanged".to_string(),
                        old_commit: ex.source_commit.clone(),
                        new_commit: commit.clone(),
                        old_hash: Some(skill.content_hash.clone()),
                        new_hash: Some(skill.content_hash.clone()),
                        files_changed: 0,
                        lines_added: 0,
                        lines_removed: 0,
                        renamed_from: None,
                        lint_errors: skill.lint_errors,
                        lint_warnings: skill.lint_warnings,
                        diff_summary: String::new(),
                    });
                }
                Some(ex) => {
                    let diff = diff_dirs(&ex.dir, &skill.dir)?;
                    changes.push(SkillChange {
                        name: name.clone(),
                        source: src.name.clone(),
                        kind: "changed".to_string(),
                        old_commit: ex.source_commit.clone(),
                        new_commit: commit.clone(),
                        old_hash: Some(ex.content_hash.clone()),
                        new_hash: Some(skill.content_hash.clone()),
                        files_changed: diff.files_changed,
                        lines_added: diff.lines_added,
                        lines_removed: diff.lines_removed,
                        renamed_from: None,
                        lint_errors: skill.lint_errors,
                        lint_warnings: skill.lint_warnings,
                        diff_summary: diff.summary,
                    });
                }
                None => added_candidates.push(skill),
            }
        }
        for (name, ex) in old {
            if !prepared.skills.contains_key(name) {
                removed_candidates.push(ex);
            }
        }

        let added: Vec<&DiscoveredSkill> = added_candidates;
        let mut used_added: HashSet<usize> = HashSet::new();
        let mut renamed_removed: HashSet<String> = HashSet::new();

        let mut used_removed: HashSet<usize> = HashSet::new();
        let mut pairs: Vec<(usize, usize)> = Vec::new();
        for (ri, rem) in removed_candidates.iter().enumerate() {
            if let Some(pos) = added
                .iter()
                .enumerate()
                .position(|(i, a)| !used_added.contains(&i) && a.content_hash == rem.content_hash)
            {
                used_added.insert(pos);
                used_removed.insert(ri);
                pairs.push((ri, pos));
            }
        }
        for (ri, rem) in removed_candidates.iter().enumerate() {
            if used_removed.contains(&ri) {
                continue;
            }
            if let Some(pos) = added
                .iter()
                .enumerate()
                .position(|(i, a)| !used_added.contains(&i) && looks_renamed(rem, a))
            {
                used_added.insert(pos);
                used_removed.insert(ri);
                pairs.push((ri, pos));
            }
        }

        for (ri, pos) in pairs {
            let rem = &removed_candidates[ri];
            let new_skill = added[pos];
            renamed_removed.insert(rem.name.clone());
            let diff = diff_dirs(&rem.dir, &new_skill.dir)?;
            changes.push(SkillChange {
                name: new_skill.name.clone(),
                source: src.name.clone(),
                kind: "renamed".to_string(),
                old_commit: rem.source_commit.clone(),
                new_commit: commit.clone(),
                old_hash: Some(rem.content_hash.clone()),
                new_hash: Some(new_skill.content_hash.clone()),
                files_changed: diff.files_changed,
                lines_added: diff.lines_added,
                lines_removed: diff.lines_removed,
                renamed_from: Some(rem.name.clone()),
                lint_errors: new_skill.lint_errors,
                lint_warnings: new_skill.lint_warnings,
                diff_summary: diff.summary,
            });
        }

        for (i, skill) in added.iter().enumerate() {
            if used_added.contains(&i) {
                continue;
            }
            let (files_changed, lines_added, summary) = summarize_dir(&skill.dir, true)?;
            changes.push(SkillChange {
                name: skill.name.clone(),
                source: src.name.clone(),
                kind: "added".to_string(),
                old_commit: None,
                new_commit: commit.clone(),
                old_hash: None,
                new_hash: Some(skill.content_hash.clone()),
                files_changed,
                lines_added,
                lines_removed: 0,
                renamed_from: None,
                lint_errors: skill.lint_errors,
                lint_warnings: skill.lint_warnings,
                diff_summary: summary,
            });
        }

        for rem in &removed_candidates {
            if renamed_removed.contains(&rem.name) {
                continue;
            }
            let (files_changed, lines_removed, summary) = summarize_dir(&rem.dir, false)?;
            changes.push(SkillChange {
                name: rem.name.clone(),
                source: src.name.clone(),
                kind: "removed".to_string(),
                old_commit: rem.source_commit.clone(),
                new_commit: None,
                old_hash: Some(rem.content_hash.clone()),
                new_hash: None,
                files_changed,
                lines_added: 0,
                lines_removed,
                renamed_from: None,
                lint_errors: 0,
                lint_warnings: 0,
                diff_summary: summary,
            });
        }

        changes.sort_by(|a, b| {
            a.name
                .cmp(&b.name)
                .then_with(|| a.kind.cmp(&b.kind))
                .then_with(|| a.source.cmp(&b.source))
        });
        plan.changes.extend(changes);

        views[idx].1 = prepared
            .skills
            .iter()
            .map(|(k, s)| {
                (
                    k.clone(),
                    ConflictEntry {
                        source: src.name.clone(),
                        content_hash: s.content_hash.clone(),
                        version: s.version.clone(),
                        team: src.team.clone(),
                        source_commit: prepared.commit.clone(),
                    },
                )
            })
            .collect();
    }

    let mut names: BTreeSet<String> = BTreeSet::new();
    for (_, view) in &views {
        names.extend(view.keys().cloned());
    }
    for name in names {
        let entries: Vec<ConflictEntry> = views
            .iter()
            .filter_map(|(_, view)| view.get(&name).cloned())
            .collect();
        if entries.len() < 2 {
            continue;
        }
        let first_hash = &entries[0].content_hash;
        if entries.iter().all(|e| &e.content_hash == first_hash) {
            continue;
        }
        let recommended = overrides
            .get(&name)
            .filter(|src| entries.iter().any(|e| &&e.source == src))
            .cloned()
            .unwrap_or_else(|| entries[0].source.clone());
        plan.conflicts.push(Conflict {
            name,
            entries,
            recommended: Some(recommended),
            variant_paths: None,
        });
    }
    plan.conflicts.sort_by(|a, b| a.name.cmp(&b.name));
    let conflict_names: HashSet<&str> = plan.conflicts.iter().map(|c| c.name.as_str()).collect();
    for change in &mut plan.changes {
        if change.kind == "unchanged"
            && !conflict_names.contains(change.name.as_str())
            && existing
                .get(&change.source)
                .and_then(|m| m.get(&change.name))
                .is_some_and(|ex| is_variant_path(&ex.path))
        {
            change.kind = "changed".to_string();
        }
    }

    Ok(plan)
}

#[allow(clippy::too_many_arguments)]
pub fn apply_sync(
    cfg: &SourceConfig,
    plan: &SyncPlan,
    opts: &SyncOptions,
) -> Result<ApplyStats, CatalogError> {
    let repo_root = &opts.repo_root;
    let now = now_unix();
    let mut stats = ApplyStats::default();
    let mut deprecated = load_deprecated(repo_root)?;

    let rename_map: HashMap<String, String> = plan
        .changes
        .iter()
        .filter(|c| c.kind == "renamed")
        .filter_map(|c| {
            c.renamed_from
                .as_ref()
                .map(|from| (from.clone(), c.name.clone()))
        })
        .collect();
    let conflict_names: HashSet<String> = plan.conflicts.iter().map(|c| c.name.clone()).collect();

    let cfg_map: HashMap<&str, &SourceEntry> =
        cfg.sources.iter().map(|s| (s.name.as_str(), s)).collect();

    let mut needed: Vec<String> = Vec::new();
    let mut pinned: HashMap<String, String> = HashMap::new();
    for change in &plan.changes {
        if matches!(change.kind.as_str(), "added" | "changed" | "renamed") {
            needed.push(change.source.clone());
            if let Some(commit) = &change.new_commit {
                pinned
                    .entry(change.source.clone())
                    .or_insert_with(|| commit.clone());
            }
        }
    }
    for conflict in &plan.conflicts {
        for entry in &conflict.entries {
            needed.push(entry.source.clone());
            if let Some(commit) = &entry.source_commit {
                pinned
                    .entry(entry.source.clone())
                    .or_insert_with(|| commit.clone());
            }
        }
    }
    needed.sort();
    needed.dedup();

    let mut prepared: HashMap<String, PreparedSource> = HashMap::new();
    for name in &needed {
        let Some(src) = cfg_map.get(name.as_str()) else {
            continue;
        };
        if src.kind == "github" && opts.offline {
            continue;
        }
        let prep = if src.kind == "github" {
            let commit = pinned.get(name).cloned();
            prepare_github(src, opts.github_token.as_deref(), commit.as_deref())?
        } else {
            let root = source_root(src);
            let skills = discover_skills(&root)?;
            PreparedSource {
                _guard: None,
                commit: None,
                skills,
            }
        };
        prepared.insert(name.clone(), prep);
    }

    for change in &plan.changes {
        if change.kind != "removed" {
            continue;
        }
        remove_variant_artifacts(repo_root, &change.source, &change.name)?;
        let removed_primary =
            remove_primary_if_owned(repo_root, cfg, &change.name, &change.source)?;
        if removed_primary {
            upsert_deprecated(
                &mut deprecated,
                DeprecatedEntry {
                    name: change.name.clone(),
                    source: change.source.clone(),
                    removed_at: now,
                    last_commit: change.old_commit.clone(),
                    replaced_by: rename_map.get(&change.name).cloned(),
                },
            );
        }
        stats.removed += 1;
    }

    for change in &plan.changes {
        if !matches!(change.kind.as_str(), "added" | "changed" | "renamed") {
            continue;
        }
        if conflict_names.contains(&change.name) {
            continue;
        }
        let src = cfg_map
            .get(change.source.as_str())
            .ok_or_else(|| CatalogError::SourceNotFound(change.source.clone()))?;
        let prep = prepared.get(&change.source).ok_or_else(|| {
            CatalogError::Http(format!(
                "source `{}` is not available (offline?)",
                change.source
            ))
        })?;
        if change.kind == "renamed" {
            if let Some(old_name) = &change.renamed_from {
                remove_variant_artifacts(repo_root, &change.source, old_name)?;
                remove_primary_if_owned(repo_root, cfg, old_name, &change.source)?;
            }
        }
        let skill = prep.skills.get(&change.name).ok_or_else(|| {
            CatalogError::Invalid(format!(
                "skill `{}` not found in source `{}`",
                change.name, change.source
            ))
        })?;
        let commit = change.new_commit.as_deref().or(prep.commit.as_deref());
        if is_restricted_visibility(&src.visibility) {
            // Restricted skills are pointer-only: never copy content into the central repo.
            remove_dir_if_exists(&catalog_dir(repo_root).join(&change.name))?;
            let pointer = build_pointer(src, skill, commit);
            write_json(&restricted_pointer_path(repo_root, &change.name), &pointer)?;
        } else {
            let meta = build_meta(src, skill, commit, skill.name.clone(), now);
            install_skill(&catalog_dir(repo_root).join(&change.name), skill, &meta)?;
            remove_file_if_exists(&restricted_pointer_path(repo_root, &change.name))?;
        }
        remove_variant_artifacts(repo_root, &change.source, &change.name)?;
        un_deprecate(&mut deprecated, &change.name);
        match change.kind.as_str() {
            "added" => stats.added += 1,
            "changed" => stats.changed += 1,
            "renamed" => {
                if let Some(old_name) = &change.renamed_from {
                    upsert_deprecated(
                        &mut deprecated,
                        DeprecatedEntry {
                            name: old_name.clone(),
                            source: change.source.clone(),
                            removed_at: now,
                            last_commit: change.old_commit.clone(),
                            replaced_by: Some(change.name.clone()),
                        },
                    );
                }
                stats.renamed += 1;
            }
            _ => {}
        }
    }

    let mut out_conflicts: Vec<Conflict> = Vec::new();
    for conflict in &plan.conflicts {
        if conflict.entries.is_empty() {
            continue;
        }
        let winner = conflict
            .recommended
            .clone()
            .filter(|w| conflict.entries.iter().any(|e| &e.source == w))
            .unwrap_or_else(|| conflict.entries[0].source.clone());
        let mut variant_paths: Vec<String> = Vec::new();
        for entry in &conflict.entries {
            let Some(src) = cfg_map.get(entry.source.as_str()) else {
                continue;
            };
            let prep = prepared.get(&entry.source);
            let restricted = is_restricted_visibility(&src.visibility);
            if entry.source == winner {
                if let Some(prep) = prep {
                    if let Some(skill) = prep.skills.get(&conflict.name) {
                        let commit = entry.source_commit.as_deref().or(prep.commit.as_deref());
                        if restricted {
                            remove_dir_if_exists(&catalog_dir(repo_root).join(&conflict.name))?;
                            let pointer = build_pointer(src, skill, commit);
                            write_json(
                                &restricted_pointer_path(repo_root, &conflict.name),
                                &pointer,
                            )?;
                        } else {
                            let meta = build_meta(src, skill, commit, skill.name.clone(), now);
                            install_skill(
                                &catalog_dir(repo_root).join(&conflict.name),
                                skill,
                                &meta,
                            )?;
                            remove_file_if_exists(&restricted_pointer_path(
                                repo_root,
                                &conflict.name,
                            ))?;
                        }
                        remove_variant_artifacts(repo_root, &entry.source, &conflict.name)?;
                        un_deprecate(&mut deprecated, &conflict.name);
                    }
                }
            } else {
                let rel_dir = format!("{VARIANTS_DIR}/{}--{}", entry.source, conflict.name);
                let rel_ptr = format!("{rel_dir}.json");
                let dest = repo_root.join(&rel_dir);
                let dest_ptr = repo_root.join(&rel_ptr);
                match prep.and_then(|p| p.skills.get(&conflict.name).map(|s| (p, s))) {
                    Some((prep, skill)) => {
                        let commit = entry.source_commit.as_deref().or(prep.commit.as_deref());
                        if restricted {
                            remove_dir_if_exists(&dest)?;
                            let pointer = build_pointer(src, skill, commit);
                            write_json(&dest_ptr, &pointer)?;
                            variant_paths.push(rel_ptr);
                        } else {
                            remove_file_if_exists(&dest_ptr)?;
                            let meta = build_meta(src, skill, commit, skill.name.clone(), now);
                            install_skill(&dest, skill, &meta)?;
                            variant_paths.push(rel_dir);
                        }
                    }
                    None if restricted && dest_ptr.is_file() => variant_paths.push(rel_ptr),
                    None if dest.is_dir() => variant_paths.push(rel_dir),
                    None => {}
                }
            }
        }
        out_conflicts.push(Conflict {
            name: conflict.name.clone(),
            entries: conflict.entries.clone(),
            recommended: Some(winner),
            variant_paths: if variant_paths.is_empty() {
                None
            } else {
                Some(variant_paths)
            },
        });
    }
    stats.conflicts = out_conflicts.len();
    save_conflicts(
        repo_root,
        &crate::catalog::ConflictsFile {
            conflicts: out_conflicts,
        },
    )?;

    let manifest = rebuild_manifest(repo_root, cfg, now)?;
    save_manifest(repo_root, &manifest)?;
    stats.manifest_entries = manifest.entries.len();

    let mut state = load_sources_state(repo_root)?;
    let processed: Vec<&SourceEntry> = match &opts.source_filter {
        Some(filter) => cfg.sources.iter().filter(|s| &s.name == filter).collect(),
        None => cfg.sources.iter().collect(),
    };
    for src in processed {
        let prev = state.get(&src.name).cloned().unwrap_or_default();
        let last_commit = if src.kind == "github" {
            plan.changes
                .iter()
                .filter(|c| c.source == src.name)
                .find_map(|c| c.new_commit.clone())
                .or_else(|| {
                    plan.conflicts
                        .iter()
                        .filter_map(|c| {
                            c.entries
                                .iter()
                                .find(|e| e.source == src.name)
                                .and_then(|e| e.source_commit.clone())
                        })
                        .next()
                })
                .or_else(|| prepared.get(&src.name).and_then(|p| p.commit.clone()))
                .or(prev.last_commit)
        } else {
            None
        };
        state.insert(
            src.name.clone(),
            SourceState {
                last_commit,
                synced_at: now,
            },
        );
    }
    save_sources_state(repo_root, &state)?;

    save_deprecated(repo_root, &deprecated)?;
    write_json(&repo_root.join(SYNC_PLAN_FILE), plan)?;

    Ok(stats)
}

pub fn render_pr_body(plan: &SyncPlan) -> String {
    let mut out = String::new();
    out.push_str("# skillharbor sync\n\n");
    out.push_str(&format!("Generated at: `{}`\n\n", plan.generated_at));

    let changed: Vec<&SkillChange> = plan
        .changes
        .iter()
        .filter(|c| c.kind != "unchanged")
        .collect();
    out.push_str("| Kind | Source | Skill | Commit | Hash | Diff |\n");
    out.push_str("| --- | --- | --- | --- | --- | --- |\n");
    if changed.is_empty() {
        out.push_str("| _none_ | - | - | - | - | No changes |\n");
    } else {
        for c in changed {
            let skill = match &c.renamed_from {
                Some(old) => format!("{} (from {})", c.name, old),
                None => c.name.clone(),
            };
            let commit = c
                .new_commit
                .as_deref()
                .or(c.old_commit.as_deref())
                .map(short_commit)
                .unwrap_or_else(|| "-".to_string());
            let hash = c
                .new_hash
                .as_deref()
                .or(c.old_hash.as_deref())
                .map(short_hash)
                .unwrap_or_else(|| "-".to_string());
            let diff = if c.diff_summary.is_empty() {
                "-".to_string()
            } else {
                escape_cell(&c.diff_summary)
            };
            out.push_str(&format!(
                "| {} | {} | {} | {} | {} | {} |\n",
                c.kind,
                escape_cell(&c.source),
                escape_cell(&skill),
                commit,
                hash,
                diff
            ));
        }
    }
    out.push('\n');

    out.push_str("## Conflicts\n\n");
    if plan.conflicts.is_empty() {
        out.push_str("No conflicts.\n\n");
    } else {
        out.push_str("| Skill | Recommended | Sources |\n| --- | --- | --- |\n");
        for c in &plan.conflicts {
            let sources: Vec<String> = c
                .entries
                .iter()
                .map(|e| format!("{} ({})", e.source, short_hash(&e.content_hash)))
                .collect();
            let rec = c.recommended.clone().unwrap_or_else(|| "-".to_string());
            out.push_str(&format!(
                "| {} | {} | {} |\n",
                escape_cell(&c.name),
                escape_cell(&rec),
                escape_cell(&sources.join(", "))
            ));
        }
        out.push('\n');
    }

    out.push_str("## Skipped sources\n\n");
    if plan.skipped_sources.is_empty() {
        out.push_str("- none\n");
    } else {
        for s in &plan.skipped_sources {
            out.push_str(&format!("- {} (unchanged)\n", escape_cell(s)));
        }
    }
    out
}

fn existing_by_source(
    repo_root: &Path,
    cfg: &SourceConfig,
    manifest: &Manifest,
) -> HashMap<String, BTreeMap<String, ExistingSkill>> {
    let mut map: HashMap<String, BTreeMap<String, ExistingSkill>> = HashMap::new();
    for e in &manifest.entries {
        if e.deprecated {
            continue;
        }
        let source_map = map.entry(e.source.clone()).or_default();
        if is_variant_path(&e.path) {
            let canonical =
                variant_canonical_skill_name(&e.path, &e.source).unwrap_or_else(|| e.name.clone());
            source_map
                .entry(canonical.clone())
                .or_insert(ExistingSkill {
                    name: canonical,
                    content_hash: e.content_hash.clone(),
                    version: e.version.clone(),
                    team: e.team.clone(),
                    source_commit: e.source_commit.clone(),
                    visibility: e.visibility.clone(),
                    path: e.path.clone(),
                    dir: repo_root.join(&e.path),
                });
        } else {
            source_map.insert(
                e.name.clone(),
                ExistingSkill {
                    name: e.name.clone(),
                    content_hash: e.content_hash.clone(),
                    version: e.version.clone(),
                    team: e.team.clone(),
                    source_commit: e.source_commit.clone(),
                    visibility: e.visibility.clone(),
                    path: e.path.clone(),
                    dir: repo_root.join(&e.path),
                },
            );
        }
    }

    let cat = catalog_dir(repo_root);
    if let Ok(entries) = std::fs::read_dir(&cat) {
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| !n.starts_with('_'))
                    .unwrap_or(false)
            })
            .collect();
        dirs.sort();
        for dir in dirs {
            let dir_name = dir
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let Ok(Some(meta)) = read_meta(&dir) else {
                continue;
            };
            let Some(source_name) = meta_source_name(&meta, cfg) else {
                continue;
            };
            let already = map
                .get(&source_name)
                .is_some_and(|m| m.contains_key(&dir_name));
            if already {
                continue;
            }
            map.entry(source_name).or_default().insert(
                dir_name.clone(),
                ExistingSkill {
                    name: dir_name.clone(),
                    content_hash: meta.content_hash.unwrap_or_default(),
                    version: meta.version,
                    team: meta.team,
                    source_commit: meta.source_commit,
                    visibility: meta
                        .visibility
                        .clone()
                        .filter(|v| !v.trim().is_empty())
                        .unwrap_or_else(crate::catalog::default_visibility),
                    path: format!("{CATALOG_DIR}/{dir_name}"),
                    dir,
                },
            );
        }
    }

    map
}

fn meta_source_name(meta: &SkillMeta, cfg: &SourceConfig) -> Option<String> {
    match meta.source.as_ref()? {
        SourceRef::Local { path } => Some(path.clone()),
        SourceRef::GitHub { repo, .. } => Some(
            cfg.sources
                .iter()
                .find(|s| s.kind == "github" && s.location.as_str() == repo.as_str())
                .map(|s| s.name.clone())
                .unwrap_or_else(|| repo.clone()),
        ),
        SourceRef::Registry { name, .. } => Some(name.clone()),
        SourceRef::SkillsSh { owner, repo, .. } => Some(format!("{owner}/{repo}")),
    }
}

fn source_root(src: &SourceEntry) -> PathBuf {
    let mut root = PathBuf::from(&src.location);
    if let Some(sub) = &src.subpath {
        if !sub.is_empty() {
            root = root.join(sub);
        }
    }
    root
}

fn is_ignored_dir_name(name: Option<&str>) -> bool {
    matches!(name, Some(".git") | Some(".harbor") | Some("node_modules"))
}

fn map_core_err(e: skillharbor_core::SkillharborError) -> CatalogError {
    match e {
        skillharbor_core::SkillharborError::Io(io) => CatalogError::Io(io),
        other => CatalogError::Invalid(other.to_string()),
    }
}

struct ParsedSkill {
    name: String,
    description: String,
    version: Option<String>,
    triggers: Vec<String>,
    scenarios: Vec<String>,
}

fn parse_skill(raw: &str) -> Option<ParsedSkill> {
    if let Ok(c) = parse_canonical(raw) {
        return Some(ParsedSkill {
            name: c.name,
            description: c.description,
            version: Some(c.version).filter(|v| !v.is_empty()),
            triggers: c.triggers,
            scenarios: c.scenarios,
        });
    }
    SkillManifest::parse_str(raw).ok().map(|m| ParsedSkill {
        name: m.name,
        description: m.description,
        version: m.version,
        triggers: m.triggers,
        scenarios: Vec::new(),
    })
}

fn lint_counts(raw: &str) -> (usize, usize) {
    let report = lint_str(raw);
    let mut errors = 0;
    let mut warnings = 0;
    for issue in &report.issues {
        if is_lint_error(&issue.severity) {
            errors += 1;
        } else {
            warnings += 1;
        }
    }
    (errors, warnings)
}

fn is_lint_error(severity: &skillharbor_format::Severity) -> bool {
    matches!(severity, skillharbor_format::Severity::Error)
}

fn discover_skills(root: &Path) -> Result<BTreeMap<String, DiscoveredSkill>, CatalogError> {
    if !root.is_dir() {
        return Err(CatalogError::Invalid(format!(
            "source directory not found: {}",
            root.display()
        )));
    }
    let mut out: BTreeMap<String, DiscoveredSkill> = BTreeMap::new();
    let walker = WalkDir::new(root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| !(e.file_type().is_dir() && is_ignored_dir_name(e.file_name().to_str())));
    for entry in walker {
        let entry =
            entry.map_err(|e| CatalogError::Invalid(format!("walk {}: {e}", root.display())))?;
        if !entry.file_type().is_file() || entry.file_name().to_str() != Some(SKILL_FILE_NAME) {
            continue;
        }
        let skill_md = entry.path();
        let Ok(raw) = std::fs::read_to_string(skill_md) else {
            continue;
        };
        let Some(parsed) = parse_skill(&raw) else {
            continue;
        };
        if out.contains_key(&parsed.name) {
            continue;
        }
        let dir = skill_md.parent().unwrap_or(root).to_path_buf();
        let rel = dir
            .strip_prefix(root)
            .map_err(|e| CatalogError::Invalid(e.to_string()))?;
        let rel_path = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("/");
        let rel_path = if rel_path.is_empty() {
            ".".to_string()
        } else {
            rel_path
        };
        let content_hash = hash_directory(&dir).map_err(map_core_err)?;
        let (lint_errors, lint_warnings) = lint_counts(&raw);
        out.insert(
            parsed.name.clone(),
            DiscoveredSkill {
                name: parsed.name,
                description: parsed.description,
                version: parsed.version,
                triggers: parsed.triggers,
                scenarios: parsed.scenarios,
                dir,
                rel_path,
                content_hash,
                lint_errors,
                lint_warnings,
            },
        );
    }
    Ok(out)
}

fn list_files(root: &Path) -> Result<BTreeMap<String, PathBuf>, CatalogError> {
    let mut out: BTreeMap<String, PathBuf> = BTreeMap::new();
    if !root.is_dir() {
        return Ok(out);
    }
    for entry in WalkDir::new(root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| !(e.file_type().is_dir() && is_ignored_dir_name(e.file_name().to_str())))
    {
        let entry =
            entry.map_err(|e| CatalogError::Invalid(format!("walk {}: {e}", root.display())))?;
        if !entry.file_type().is_file() {
            continue;
        }
        let rel = entry
            .path()
            .strip_prefix(root)
            .map_err(|e| CatalogError::Invalid(e.to_string()))?;
        let rel = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("/");
        if rel
            .split('/')
            .any(|s| s == "meta.json" || s == ".git" || s == ".harbor")
        {
            continue;
        }
        out.insert(rel, entry.path().to_path_buf());
    }
    Ok(out)
}

fn order_files(mut paths: Vec<String>) -> Vec<String> {
    paths.sort_by(|a, b| {
        (a != SKILL_FILE_NAME)
            .cmp(&(b != SKILL_FILE_NAME))
            .then_with(|| a.cmp(b))
    });
    paths
}

fn line_delta(old: &str, new: &str) -> (usize, usize) {
    let mut delta: HashMap<&str, i64> = HashMap::new();
    for line in old.lines() {
        *delta.entry(line).or_insert(0) += 1;
    }
    for line in new.lines() {
        *delta.entry(line).or_insert(0) -= 1;
    }
    let mut added = 0usize;
    let mut removed = 0usize;
    for v in delta.values() {
        if *v > 0 {
            removed += *v as usize;
        } else {
            added += (-*v) as usize;
        }
    }
    (added, removed)
}

fn diff_dirs(old_dir: &Path, new_dir: &Path) -> Result<DirDiff, CatalogError> {
    let old_files = list_files(old_dir)?;
    let new_files = list_files(new_dir)?;
    let mut all_paths: BTreeSet<String> = BTreeSet::new();
    all_paths.extend(old_files.keys().cloned());
    all_paths.extend(new_files.keys().cloned());
    let ordered = order_files(all_paths.into_iter().collect());

    let mut diff = DirDiff::default();
    let mut parts: Vec<String> = Vec::new();
    for rel in ordered {
        let old_bytes = match old_files.get(&rel) {
            Some(p) => Some(std::fs::read(p)?),
            None => None,
        };
        let new_bytes = match new_files.get(&rel) {
            Some(p) => Some(std::fs::read(p)?),
            None => None,
        };
        if old_bytes == new_bytes {
            continue;
        }
        diff.files_changed += 1;
        let old_text = old_bytes
            .as_deref()
            .and_then(|b| std::str::from_utf8(b).ok());
        let new_text = new_bytes
            .as_deref()
            .and_then(|b| std::str::from_utf8(b).ok());
        let (added, removed) = match (old_text, new_text) {
            (Some(o), Some(n)) => line_delta(o, n),
            (None, Some(n)) => (n.lines().count(), 0),
            (Some(o), None) => (0, o.lines().count()),
            (None, None) => (0, 0),
        };
        diff.lines_added += added;
        diff.lines_removed += removed;
        if parts.len() < 4 {
            parts.push(format!("{rel} +{added}/-{removed}"));
        }
    }
    if diff.files_changed > 4 {
        parts.push("...".to_string());
    }
    diff.summary = parts.join("; ");
    Ok(diff)
}

fn normalized_markdown(raw: &str) -> String {
    normalize_str(raw)
        .map(|r| r.markdown)
        .unwrap_or_else(|_| raw.to_string())
}

fn strip_frontmatter_name(norm: &str) -> String {
    let mut out = String::new();
    let mut in_frontmatter = false;
    let mut opened = false;
    for line in norm.lines() {
        if line.trim() == "---" {
            if !opened {
                opened = true;
                in_frontmatter = true;
                out.push_str(line);
                out.push('\n');
                continue;
            }
            if in_frontmatter {
                in_frontmatter = false;
                out.push_str(line);
                out.push('\n');
                continue;
            }
        }
        if in_frontmatter && line.starts_with("name:") {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn looks_renamed(rem: &ExistingSkill, new: &DiscoveredSkill) -> bool {
    let Ok(old_files) = list_files(&rem.dir) else {
        return false;
    };
    let Ok(new_files) = list_files(&new.dir) else {
        return false;
    };
    if old_files.len() != new_files.len() {
        return false;
    }
    for (rel, old_path) in &old_files {
        let Some(new_path) = new_files.get(rel) else {
            return false;
        };
        let (Ok(old_bytes), Ok(new_bytes)) = (std::fs::read(old_path), std::fs::read(new_path))
        else {
            return false;
        };
        if old_bytes == new_bytes {
            continue;
        }
        if rel != SKILL_FILE_NAME {
            return false;
        }
        let old_text = String::from_utf8_lossy(&old_bytes).into_owned();
        let new_text = String::from_utf8_lossy(&new_bytes).into_owned();
        let old_norm = normalized_markdown(&old_text);
        let new_norm = normalized_markdown(&new_text);
        let same_after_replace = old_norm.replace(&rem.name, &new.name) == new_norm;
        let same_without_name =
            strip_frontmatter_name(&old_norm) == strip_frontmatter_name(&new_norm);
        if !same_after_replace && !same_without_name {
            return false;
        }
    }
    true
}

fn summarize_dir(dir: &Path, is_new: bool) -> Result<(usize, usize, String), CatalogError> {
    let files = list_files(dir)?;
    let ordered = order_files(files.into_keys().collect());
    let total = ordered.len();
    let mut lines = 0usize;
    let mut parts: Vec<String> = Vec::new();
    for (i, rel) in ordered.iter().enumerate() {
        let path = dir.join(rel);
        let count = std::fs::read(&path)
            .ok()
            .and_then(|b| std::str::from_utf8(&b).ok().map(|t| t.lines().count()))
            .unwrap_or(0);
        lines += count;
        if i < 4 {
            if is_new {
                parts.push(format!("{rel} +{count}/-0"));
            } else {
                parts.push(format!("{rel} +0/-{count}"));
            }
        }
    }
    if total > 4 {
        parts.push("...".to_string());
    }
    Ok((total, lines, parts.join("; ")))
}

fn auth_headers(token: Option<&str>) -> Result<reqwest::header::HeaderMap, CatalogError> {
    use reqwest::header::{
        HeaderMap, HeaderValue, ACCEPT, ACCEPT_ENCODING, AUTHORIZATION, USER_AGENT,
    };
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static("skillharbor"));
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/vnd.github+json"),
    );
    // Prevent transparent proxies from double-decompressing gzip responses
    headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));
    if let Some(token) = token.filter(|t| !t.is_empty()) {
        let value = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|e| CatalogError::Http(format!("invalid token header: {e}")))?;
        headers.insert(AUTHORIZATION, value);
    }
    Ok(headers)
}

fn http_client(timeout_secs: u64) -> Result<reqwest::blocking::Client, CatalogError> {
    let mut builder =
        reqwest::blocking::Client::builder().timeout(Duration::from_secs(timeout_secs));
    if let Some(ca_path) = skillharbor_core::github::active_ca_bundle() {
        if let Ok(pem_bytes) = std::fs::read(&ca_path) {
            if let Ok(certs) = reqwest::Certificate::from_pem_bundle(&pem_bytes) {
                for cert in certs {
                    builder = builder.add_root_certificate(cert);
                }
            } else if let Ok(cert) = reqwest::Certificate::from_pem(&pem_bytes) {
                builder = builder.add_root_certificate(cert);
            }
        }
    }
    builder
        .build()
        .map_err(|e| CatalogError::Http(e.to_string()))
}

fn is_hex_sha(s: &str) -> bool {
    (7..=64).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
}

/// Builds a non-interactive `git` command hardened for enterprise GHE hosts, custom CA bundles,
/// and transient Bearer-token auth (CLI `-c` flags only; never persisted to `.git/config`).
pub fn build_git_command(token: Option<&str>, ca_bundle: Option<&Path>) -> std::process::Command {
    let mut cmd = std::process::Command::new("git");
    cmd.env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never");

    if let Some(ca_path) = ca_bundle {
        let mut opt = std::ffi::OsString::from("http.sslCAInfo=");
        opt.push(ca_path.as_os_str());
        cmd.arg("-c").arg(opt);
    }

    if let Some(token) = token.map(str::trim).filter(|t| !t.is_empty()) {
        cmd.arg("-c")
            .arg(format!("http.extraHeader=Authorization: Bearer {token}"));
    }

    cmd
}

fn resolve_github_commit_via_git(
    location: &str,
    branch: &str,
    token: Option<&str>,
) -> Option<String> {
    let web_base = skillharbor_core::github::github_web_base(None);
    let repo_url = format!("{web_base}/{location}.git");
    let ref_spec = format!("refs/heads/{branch}");
    let ca_bundle = skillharbor_core::github::active_ca_bundle();
    let out = build_git_command(token, ca_bundle.as_deref())
        .args(["ls-remote", &repo_url, &ref_spec])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let first_token = text.split_whitespace().next()?.trim();
    if is_hex_sha(first_token) {
        Some(first_token.to_string())
    } else {
        None
    }
}

fn resolve_github_commit(
    location: &str,
    branch: &str,
    token: Option<&str>,
) -> Result<String, CatalogError> {
    let api_base = skillharbor_core::github::github_api_base(None);
    let url = format!("{api_base}/repos/{location}/commits/{branch}");
    let mut headers = auth_headers(token)?;
    // Request 40-byte plain-text SHA instead of multi-MB commit diff JSON
    headers.insert(
        reqwest::header::ACCEPT,
        reqwest::header::HeaderValue::from_static("application/vnd.github.sha"),
    );

    let api_attempt: Result<String, CatalogError> = (|| {
        let resp = http_client(30)?
            .get(&url)
            .headers(headers)
            .send()
            .map_err(|e| CatalogError::Http(format!("github api {location}@{branch}: {e}")))?;
        let status = resp.status();
        if !status.is_success() {
            return Err(CatalogError::Http(format!(
                "github api {location}@{branch}: HTTP {status}"
            )));
        }
        let body = resp
            .text()
            .map_err(|e| CatalogError::Http(format!("github api {location}@{branch}: {e}")))?;
        let trimmed = body.trim();
        if is_hex_sha(trimmed) {
            return Ok(trimmed.to_string());
        }
        let value: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|e| CatalogError::Http(format!("github api {location}@{branch}: {e}")))?;
        value
            .get("sha")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| is_hex_sha(s))
            .map(str::to_string)
            .ok_or_else(|| {
                CatalogError::Http(format!("github api {location}@{branch}: missing sha"))
            })
    })();

    match api_attempt {
        Ok(sha) => Ok(sha),
        Err(api_err) => resolve_github_commit_via_git(location, branch, token).ok_or(api_err),
    }
}

fn clone_via_git_fallback(
    location: &str,
    branch: &str,
    token: Option<&str>,
    dest: &Path,
) -> Option<PathBuf> {
    let web_base = skillharbor_core::github::github_web_base(None);
    let repo_url = format!("{web_base}/{location}.git");
    let clone_dir = dest.join("git-checkout");
    let ca_bundle = skillharbor_core::github::active_ca_bundle();
    let status = build_git_command(token, ca_bundle.as_deref())
        .args(["clone", "--depth", "1", "--branch", branch, &repo_url])
        .arg(&clone_dir)
        .stdin(std::process::Stdio::null())
        .status()
        .ok()?;
    if status.success() && clone_dir.is_dir() {
        Some(clone_dir)
    } else {
        None
    }
}

fn download_tarball(
    location: &str,
    reference: &str,
    branch: &str,
    token: Option<&str>,
    dest: &Path,
) -> Result<PathBuf, CatalogError> {
    let url = skillharbor_core::github::github_tarball_url(None, location, reference);
    let http_attempt: Result<PathBuf, CatalogError> = (|| {
        let resp = http_client(180)?
            .get(&url)
            .headers(auth_headers(token)?)
            .send()
            .map_err(|e| CatalogError::Http(format!("download {location}@{reference}: {e}")))?;
        let status = resp.status();
        if !status.is_success() {
            return Err(CatalogError::Http(format!(
                "download {location}@{reference}: HTTP {status}"
            )));
        }
        let bytes = resp
            .bytes()
            .map_err(|e| CatalogError::Http(format!("download {location}@{reference}: {e}")))?;
        let decoder = flate2::read::GzDecoder::new(bytes.as_ref());
        let mut archive = tar::Archive::new(decoder);
        archive.unpack(dest).map_err(|e| {
            CatalogError::Invalid(format!("extract tarball {location}@{reference}: {e}"))
        })?;

        let mut dirs: Vec<PathBuf> = Vec::new();
        for entry in std::fs::read_dir(dest)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                dirs.push(entry.path());
            }
        }
        dirs.sort();
        dirs.into_iter().next().ok_or_else(|| {
            CatalogError::Invalid(format!("empty tarball for {location}@{reference}"))
        })
    })();

    match http_attempt {
        Ok(dir) => Ok(dir),
        Err(err) => clone_via_git_fallback(location, branch, token, dest).ok_or(err),
    }
}

fn prepare_github(
    src: &SourceEntry,
    token: Option<&str>,
    pinned_commit: Option<&str>,
) -> Result<PreparedSource, CatalogError> {
    let commit = match pinned_commit.filter(|c| !c.is_empty()) {
        Some(c) => c.to_string(),
        None => resolve_github_commit(&src.location, &src.branch, token)?,
    };
    let tmp = tempfile::tempdir()?;
    let extracted = download_tarball(&src.location, &commit, &src.branch, token, tmp.path())?;
    let root = match &src.subpath {
        Some(sub) if !sub.is_empty() => extracted.join(sub),
        _ => extracted,
    };
    let skills = discover_skills(&root)?;
    Ok(PreparedSource {
        _guard: Some(tmp),
        commit: Some(commit),
        skills,
    })
}

fn source_ref_for(src: &SourceEntry, commit: Option<&str>) -> SourceRef {
    if src.kind == "github" {
        SourceRef::GitHub {
            repo: src.location.clone(),
            git_ref: commit
                .filter(|c| !c.is_empty())
                .unwrap_or(&src.branch)
                .to_string(),
            subpath: src.subpath.clone().filter(|s| !s.is_empty()),
        }
    } else {
        SourceRef::Local {
            path: src.name.clone(),
        }
    }
}

fn build_meta(
    src: &SourceEntry,
    skill: &DiscoveredSkill,
    commit: Option<&str>,
    name: String,
    now: u64,
) -> SkillMeta {
    let source_commit = if src.kind == "github" {
        commit.map(str::to_string)
    } else {
        None
    };
    SkillMeta {
        schema: 1,
        name,
        version: skill.version.clone(),
        description: Some(skill.description.clone()),
        source: Some(source_ref_for(src, commit)),
        source_commit,
        source_path: Some(skill.rel_path.clone()),
        content_hash: Some(skill.content_hash.clone()),
        triggers: skill.triggers.clone(),
        scenarios: skill.scenarios.clone(),
        team: src.team.clone(),
        tier: src.tier.clone(),
        visibility: Some(src.visibility.clone()),
        synced_at: Some(now),
    }
}

fn remove_dir_if_exists(dir: &Path) -> Result<(), CatalogError> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn remove_file_if_exists(file: &Path) -> Result<(), CatalogError> {
    match std::fs::remove_file(file) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn is_restricted_visibility(visibility: &str) -> bool {
    visibility.trim().eq_ignore_ascii_case("restricted")
}

fn canonical_visibility(visibility: &str) -> String {
    let trimmed = visibility.trim();
    if trimmed.is_empty() {
        crate::catalog::default_visibility()
    } else {
        trimmed.to_ascii_lowercase()
    }
}

fn expected_manifest_path(name: &str, restricted: bool) -> String {
    if restricted {
        restricted_pointer_rel(name)
    } else {
        format!("{CATALOG_DIR}/{name}")
    }
}

fn expected_variant_path(source: &str, name: &str, restricted: bool) -> String {
    if restricted {
        format!("{VARIANTS_DIR}/{source}--{name}.json")
    } else {
        format!("{VARIANTS_DIR}/{source}--{name}")
    }
}

fn remove_variant_artifacts(
    repo_root: &Path,
    source: &str,
    name: &str,
) -> Result<(), CatalogError> {
    let dir = repo_root.join(format!("{VARIANTS_DIR}/{source}--{name}"));
    let ptr = repo_root.join(format!("{VARIANTS_DIR}/{source}--{name}.json"));
    remove_dir_if_exists(&dir)?;
    remove_file_if_exists(&ptr)?;
    Ok(())
}

fn remove_primary_if_owned(
    repo_root: &Path,
    cfg: &SourceConfig,
    name: &str,
    source: &str,
) -> Result<bool, CatalogError> {
    let mut removed_any = false;
    let dir = catalog_dir(repo_root).join(name);
    if dir.exists() {
        let owned_by_other = read_meta(&dir)
            .ok()
            .flatten()
            .map(|meta| resolve_meta_source(&meta, cfg).0)
            .is_some_and(|owner| !owner.is_empty() && owner != source);
        if !owned_by_other {
            remove_dir_if_exists(&dir)?;
            removed_any = true;
        }
    }
    let ptr = restricted_pointer_path(repo_root, name);
    if ptr.exists() {
        let owned_by_other = read_json_opt::<RestrictedPointer>(&ptr)
            .ok()
            .flatten()
            .is_some_and(|p| !p.source.is_empty() && p.source != source);
        if !owned_by_other {
            remove_file_if_exists(&ptr)?;
            removed_any = true;
        }
    }
    Ok(removed_any)
}

fn resolve_meta_source(meta: &SkillMeta, cfg: &SourceConfig) -> (String, Option<String>) {
    match &meta.source {
        Some(SourceRef::Local { path }) => (path.clone(), None),
        Some(SourceRef::GitHub { repo, subpath, .. }) => {
            let norm_sub = subpath.as_deref().filter(|s| !s.is_empty());
            let matched = cfg
                .sources
                .iter()
                .find(|s| {
                    s.kind == "github"
                        && s.location.as_str() == repo.as_str()
                        && s.subpath.as_deref().filter(|p| !p.is_empty()) == norm_sub
                })
                .or_else(|| {
                    cfg.sources
                        .iter()
                        .find(|s| s.kind == "github" && s.location.as_str() == repo.as_str())
                })
                .map(|s| s.name.clone())
                .unwrap_or_else(|| repo.clone());
            (matched, Some(repo.clone()))
        }
        Some(SourceRef::Registry { name, .. }) => (name.clone(), None),
        Some(SourceRef::SkillsSh { owner, repo, .. }) => (format!("{owner}/{repo}"), None),
        None => (String::new(), None),
    }
}

fn revoked_matches_entry(rev: &crate::catalog::RevokedEntry, entry: &CatalogEntry) -> bool {
    if let Some(rev_src) = rev
        .source
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if entry.source != rev_src {
            return false;
        }
    }
    entry.name == rev.name
        || variant_canonical_skill_name(&entry.path, &entry.source).as_deref()
            == Some(rev.name.as_str())
}

fn build_pointer(
    src: &SourceEntry,
    skill: &DiscoveredSkill,
    commit: Option<&str>,
) -> RestrictedPointer {
    let (source_repo, source_commit) = if src.kind == "github" {
        (Some(src.location.clone()), commit.map(str::to_string))
    } else {
        (None, None)
    };
    RestrictedPointer {
        schema: 1,
        name: skill.name.clone(),
        description: skill.description.clone(),
        version: skill.version.clone(),
        triggers: skill.triggers.clone(),
        scenarios: skill.scenarios.clone(),
        source: src.name.clone(),
        source_repo,
        source_path: Some(skill.rel_path.clone()),
        source_commit,
        content_hash: skill.content_hash.clone(),
        team: src.team.clone(),
        tier: src.tier.clone(),
        visibility: "restricted".to_string(),
        pointer: true,
    }
}

fn copy_dir_skip_git(src: &Path, dst: &Path) -> Result<(), CatalogError> {
    std::fs::create_dir_all(dst)?;
    for entry in WalkDir::new(src)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| !(e.file_type().is_dir() && is_ignored_dir_name(e.file_name().to_str())))
    {
        let entry =
            entry.map_err(|e| CatalogError::Invalid(format!("walk {}: {e}", src.display())))?;
        let rel = entry
            .path()
            .strip_prefix(src)
            .map_err(|e| CatalogError::Invalid(e.to_string()))?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        let target = dst.join(rel);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&target)?;
        } else if entry.file_type().is_file() {
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn install_skill(
    dest_dir: &Path,
    skill: &DiscoveredSkill,
    meta: &SkillMeta,
) -> Result<(), CatalogError> {
    remove_dir_if_exists(dest_dir)?;
    copy_dir_skip_git(&skill.dir, dest_dir)?;
    let skill_md = dest_dir.join(SKILL_FILE_NAME);
    let raw = std::fs::read_to_string(&skill_md)?;
    let normalized = normalize_str(&raw).map_err(|e| CatalogError::Format(e.to_string()))?;
    std::fs::write(&skill_md, normalized.markdown)?;
    write_meta(dest_dir, meta).map_err(|e| CatalogError::Format(e.to_string()))?;
    Ok(())
}

fn upsert_deprecated(file: &mut crate::catalog::DeprecatedFile, entry: DeprecatedEntry) {
    if let Some(pos) = file.deprecated.iter().position(|d| d.name == entry.name) {
        file.deprecated[pos] = entry;
    } else {
        file.deprecated.push(entry);
    }
}

fn un_deprecate(file: &mut crate::catalog::DeprecatedFile, name: &str) {
    file.deprecated.retain(|d| d.name != name);
}

fn rebuild_manifest(
    repo_root: &Path,
    cfg: &SourceConfig,
    now: u64,
) -> Result<Manifest, CatalogError> {
    let cat = catalog_dir(repo_root);
    let mut entries: Vec<CatalogEntry> = Vec::new();
    if cat.is_dir() {
        let mut dirs: Vec<PathBuf> = Vec::new();
        for entry in std::fs::read_dir(&cat)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('_') {
                continue;
            }
            dirs.push(entry.path());
        }
        dirs.sort();
        for dir in dirs {
            let dir_name = dir
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let Ok(Some(meta)) = read_meta(&dir) else {
                continue;
            };
            let license = std::fs::read_to_string(dir.join(SKILL_FILE_NAME))
                .ok()
                .and_then(|raw| parse_canonical(&raw).ok())
                .and_then(|c| c.license);
            let (source, source_repo) = resolve_meta_source(&meta, cfg);
            let visibility = meta
                .visibility
                .clone()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(crate::catalog::default_visibility);
            let synced_at = meta.synced_at.filter(|t| *t != 0).unwrap_or(now);
            let environment = skillharbor_core::manifest::SkillManifest::from_path(&dir)
                .map(|m| m.environment)
                .unwrap_or_default();
            let configured_tier = cfg
                .sources
                .iter()
                .find(|s| s.name == source)
                .and_then(|s| s.tier.as_deref())
                .or(meta.tier.as_deref());
            let tier = Some(crate::catalog::infer_tier(
                &source,
                meta.team.as_deref(),
                configured_tier,
            ));
            let catalog_hash = hash_directory(&dir).ok();
            entries.push(CatalogEntry {
                name: dir_name.clone(),
                description: meta.description.clone().unwrap_or_default(),
                version: meta.version.clone(),
                license,
                triggers: meta.triggers.clone(),
                scenarios: meta.scenarios.clone(),
                source,
                source_repo,
                source_path: meta.source_path.clone(),
                source_commit: meta.source_commit.clone(),
                content_hash: meta.content_hash.clone().unwrap_or_default(),
                catalog_hash,
                team: meta.team.clone(),
                tier,
                visibility,
                environment,
                path: format!("catalog/{dir_name}"),
                synced_at,
                deprecated: false,
                revoked: false,
                revoked_reason: None,
            });
        }
    }
    let restricted_root = restricted_dir(repo_root);
    if restricted_root.is_dir() {
        let mut files: Vec<PathBuf> = Vec::new();
        for entry in std::fs::read_dir(&restricted_root)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let file_name = entry.file_name().to_string_lossy().to_string();
            if !file_name.ends_with(".json") {
                continue;
            }
            files.push(entry.path());
        }
        files.sort();
        for file in files {
            let Ok(Some(pointer)) = read_json_opt::<RestrictedPointer>(&file) else {
                continue;
            };
            if !pointer.pointer {
                continue;
            }
            let file_name = file
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let visibility = {
                let v = pointer.visibility.trim();
                if v.is_empty() {
                    "restricted".to_string()
                } else {
                    v.to_ascii_lowercase()
                }
            };
            let configured_tier = cfg
                .sources
                .iter()
                .find(|s| s.name == pointer.source)
                .and_then(|s| s.tier.as_deref())
                .or(pointer.tier.as_deref());
            let tier = Some(crate::catalog::infer_tier(
                &pointer.source,
                pointer.team.as_deref(),
                configured_tier,
            ));
            entries.push(CatalogEntry {
                name: pointer.name.clone(),
                description: pointer.description.clone(),
                version: pointer.version.clone(),
                license: None,
                triggers: pointer.triggers.clone(),
                scenarios: pointer.scenarios.clone(),
                source: pointer.source.clone(),
                source_repo: pointer.source_repo.clone(),
                source_path: pointer.source_path.clone(),
                source_commit: pointer.source_commit.clone(),
                content_hash: pointer.content_hash.clone(),
                catalog_hash: None,
                team: pointer.team.clone(),
                tier,
                visibility,
                environment: skillharbor_core::env::EnvironmentSpec::default(),
                path: format!("{RESTRICTED_DIR}/{file_name}"),
                synced_at: now,
                deprecated: false,
                revoked: false,
                revoked_reason: None,
            });
        }
    }
    let variants_root = variants_dir(repo_root);
    if variants_root.is_dir() {
        let mut variant_dirs: Vec<PathBuf> = Vec::new();
        let mut variant_ptrs: Vec<PathBuf> = Vec::new();
        for entry in std::fs::read_dir(&variants_root)? {
            let entry = entry?;
            let ft = entry.file_type()?;
            if ft.is_dir() {
                variant_dirs.push(entry.path());
            } else if ft.is_file() {
                let file_name = entry.file_name().to_string_lossy().to_string();
                if file_name.ends_with(".json") {
                    variant_ptrs.push(entry.path());
                }
            }
        }
        variant_dirs.sort();
        variant_ptrs.sort();

        for dir in variant_dirs {
            if !dir.join(SKILL_FILE_NAME).is_file() {
                continue;
            }
            let Ok(Some(meta)) = read_meta(&dir) else {
                continue;
            };
            let dir_name = dir
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let (meta_source, source_repo) = resolve_meta_source(&meta, cfg);
            let cfg_prefix_source = cfg
                .sources
                .iter()
                .filter(|s| dir_name.starts_with(&format!("{}--", s.name)))
                .max_by_key(|s| s.name.len())
                .map(|s| s.name.clone());
            let source = cfg_prefix_source
                .or_else(|| (!meta_source.is_empty()).then_some(meta_source))
                .or_else(|| {
                    dir_name
                        .split_once("--")
                        .map(|(src, _)| src.to_string())
                        .filter(|s| !s.is_empty())
                })
                .unwrap_or_default();
            let rel_path = format!("{VARIANTS_DIR}/{dir_name}");
            let Some(skill_name) = variant_canonical_skill_name(&rel_path, &source)
                .or_else(|| (!meta.name.trim().is_empty()).then(|| meta.name.trim().to_string()))
            else {
                continue;
            };
            let visibility = meta
                .visibility
                .clone()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(crate::catalog::default_visibility);
            if is_restricted_visibility(&visibility) {
                continue;
            }
            let entry_name = variant_entry_name(&skill_name, &source);
            if entries.iter().any(|e| e.name == entry_name) {
                continue;
            }
            let license = std::fs::read_to_string(dir.join(SKILL_FILE_NAME))
                .ok()
                .and_then(|raw| parse_canonical(&raw).ok())
                .and_then(|c| c.license);
            let synced_at = meta.synced_at.filter(|t| *t != 0).unwrap_or(now);
            let environment = skillharbor_core::manifest::SkillManifest::from_path(&dir)
                .map(|m| m.environment)
                .unwrap_or_default();
            let configured_tier = cfg
                .sources
                .iter()
                .find(|s| s.name == source)
                .and_then(|s| s.tier.as_deref())
                .or(meta.tier.as_deref());
            let tier = Some(crate::catalog::infer_tier(
                &source,
                meta.team.as_deref(),
                configured_tier,
            ));
            let catalog_hash = hash_directory(&dir).ok();
            entries.push(CatalogEntry {
                name: entry_name,
                description: meta.description.clone().unwrap_or_default(),
                version: meta.version.clone(),
                license,
                triggers: meta.triggers.clone(),
                scenarios: meta.scenarios.clone(),
                source,
                source_repo,
                source_path: meta.source_path.clone(),
                source_commit: meta.source_commit.clone(),
                content_hash: meta.content_hash.clone().unwrap_or_default(),
                catalog_hash,
                team: meta.team.clone(),
                tier,
                visibility,
                environment,
                path: rel_path,
                synced_at,
                deprecated: false,
                revoked: false,
                revoked_reason: None,
            });
        }

        for file in variant_ptrs {
            let Ok(Some(pointer)) = read_json_opt::<RestrictedPointer>(&file) else {
                continue;
            };
            if !pointer.pointer {
                continue;
            }
            let file_name = file
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let rel_path = format!("{VARIANTS_DIR}/{file_name}");
            let source = pointer.source.clone();
            let skill_name = variant_canonical_skill_name(&rel_path, &source)
                .unwrap_or_else(|| pointer.name.clone());
            let entry_name = variant_entry_name(&skill_name, &source);
            if entries.iter().any(|e| e.name == entry_name) {
                continue;
            }
            let visibility = {
                let v = pointer.visibility.trim();
                if v.is_empty() {
                    "restricted".to_string()
                } else {
                    v.to_ascii_lowercase()
                }
            };
            let configured_tier = cfg
                .sources
                .iter()
                .find(|s| s.name == source)
                .and_then(|s| s.tier.as_deref())
                .or(pointer.tier.as_deref());
            let tier = Some(crate::catalog::infer_tier(
                &source,
                pointer.team.as_deref(),
                configured_tier,
            ));
            entries.push(CatalogEntry {
                name: entry_name,
                description: pointer.description.clone(),
                version: pointer.version.clone(),
                license: None,
                triggers: pointer.triggers.clone(),
                scenarios: pointer.scenarios.clone(),
                source,
                source_repo: pointer.source_repo.clone(),
                source_path: pointer.source_path.clone(),
                source_commit: pointer.source_commit.clone(),
                content_hash: pointer.content_hash.clone(),
                catalog_hash: None,
                team: pointer.team.clone(),
                tier,
                visibility,
                environment: skillharbor_core::env::EnvironmentSpec::default(),
                path: rel_path,
                synced_at: now,
                deprecated: false,
                revoked: false,
                revoked_reason: None,
            });
        }
    }
    if let Ok(revoked_file) = crate::catalog::load_revoked(repo_root) {
        for rev in &revoked_file.revoked {
            for entry in &mut entries {
                if revoked_matches_entry(rev, entry) {
                    entry.revoked = true;
                    entry.revoked_reason = rev.reason.clone();
                }
            }
        }
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.source.cmp(&b.source)));
    Ok(Manifest {
        schema: MANIFEST_SCHEMA,
        generated_at: now,
        entries,
    })
}

fn short_commit(commit: &str) -> String {
    commit.chars().take(7).collect()
}

fn short_hash(hash: &str) -> String {
    let stripped = hash.strip_prefix("sha256:").unwrap_or(hash);
    let short: String = stripped.chars().take(12).collect();
    if hash.starts_with("sha256:") {
        format!("sha256:{short}")
    } else {
        short
    }
}

fn escape_cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\n', '\r'], " ")
}
