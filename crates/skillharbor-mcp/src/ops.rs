//! Testable operations behind the five MCP tools.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};
use skillharbor_catalog::catalog::{
    infer_tier, load_manifest, tier_badge, CatalogEntry, CATALOG_DIR, VARIANTS_DIR,
};
use skillharbor_core::env::{check_compatibility, HostEnvironment};
use skillharbor_core::github::{active_ca_bundle, github_api_base, github_raw_base};
use skillharbor_core::lock::Scope;
use skillharbor_core::manifest::{SkillManifest, SKILL_FILE_NAME};
use skillharbor_core::paths::Agent;
use skillharbor_core::source::SourceRef;
use skillharbor_install::{
    install_prepared, install_skill, list_installed, FetchedSkill, InstallOptions, InstallSource,
};
use skillharbor_site::index::{StaticIndex, SEARCH_INDEX_FILE};
use skillharbor_site::{search_static, tokenize};

use crate::adopt::{adopted_repo_dir, count_unmanaged_host_skills, HOST_CONTEXT_WARN_THRESHOLD};
use crate::ServerConfig;

const SEARCH_TOKEN_BUDGET: usize = 300;
const RESULT_DESC_LIMIT: usize = 200;
const SKILL_MD_LIMIT: usize = 8000;
const SEARCH_STRATEGY: &str = "static-bm25";
const USER_AGENT: &str = "skillharbor";
const API_VERSION: &str = "2022-11-28";

fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        text.to_string()
    } else {
        text.chars().take(limit).collect()
    }
}

fn is_restricted(entry: &CatalogEntry) -> bool {
    entry.visibility.trim().eq_ignore_ascii_case("restricted")
}

fn parse_scope(raw: Option<&str>) -> Result<Scope, String> {
    let raw = raw.unwrap_or("project");
    Scope::parse(raw)
        .ok_or_else(|| format!("invalid scope `{raw}`: expected `project` or `global`"))
}

/// Detects the default target agent adapter from project/workspace configuration markers.
///
/// Returns the single matching adapter when exactly one client is detected, or `Agent::Every`
/// when multiple clients or no client markers are present.
pub fn detect_default_agent(root: &Path) -> Agent {
    let mut matched = Vec::new();
    if root.join(".vscode").join("mcp.json").is_file()
        || root.join(".github").join("skills").is_dir()
    {
        matched.push(Agent::Copilot);
    }
    if root.join("opencode.json").is_file() || root.join(".opencode").join("skills").is_dir() {
        matched.push(Agent::OpenCode);
    }
    if root.join(".mcp.json").is_file() || root.join(".claude").join("skills").is_dir() {
        matched.push(Agent::Claude);
    }
    if root.join(".agents").join("skills").is_dir() {
        matched.push(Agent::Codex);
    }
    if matched.len() == 1 {
        matched[0]
    } else {
        Agent::Every
    }
}

fn parse_agent(raw: &str) -> Result<Agent, String> {
    Agent::parse(raw).ok_or_else(|| {
        format!(
            "invalid agent `{raw}`: expected `all`, `every`, `skillharbor`, `claude`, `codex`, `copilot`, or `opencode`"
        )
    })
}

fn is_variant_entry(entry: &CatalogEntry) -> bool {
    let normalized = entry.path.trim().replace('\\', "/");
    let trimmed = normalized.trim_start_matches('/');
    trimmed.starts_with(&format!("{VARIANTS_DIR}/"))
}

fn resolve_skill_dir(owning_repo: &Path, entry: &CatalogEntry, name: &str) -> (PathBuf, String) {
    let normalized = entry.path.trim().replace('\\', "/");
    let rel_trimmed = normalized.trim_matches('/');
    let rel_path = Path::new(rel_trimmed);
    let is_safe = !rel_trimmed.is_empty()
        && !rel_path.is_absolute()
        && rel_path
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if is_safe {
        let candidate = owning_repo.join(rel_trimmed);
        if candidate.is_dir() {
            return (candidate, rel_trimmed.to_string());
        }
    }
    (
        owning_repo.join(CATALOG_DIR).join(name),
        format!("{CATALOG_DIR}/{name}"),
    )
}

fn expected_catalog_hash(catalog_repo: &Path, ce: &CatalogEntry) -> String {
    if let Some(hash) = ce.catalog_hash.as_deref().filter(|s| !s.is_empty()) {
        return hash.to_string();
    }
    if !is_restricted(ce) {
        let (dir, _) = resolve_skill_dir(catalog_repo, ce, &ce.name);
        if dir.is_dir() {
            if let Ok(hash) = skillharbor_core::hash::hash_directory(&dir) {
                return hash;
            }
        }
    }
    ce.expected_installed_hash().to_string()
}

fn search_index_path(repo: &Path) -> std::path::PathBuf {
    repo.join(skillharbor_catalog::catalog::INDEX_DIR)
        .join(SEARCH_INDEX_FILE)
}

fn build_http_client(timeout_secs: u64) -> Result<reqwest::blocking::Client, String> {
    let mut builder =
        reqwest::blocking::Client::builder().timeout(Duration::from_secs(timeout_secs));
    if let Some(ca_path) = active_ca_bundle() {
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
    builder.build().map_err(|e| e.to_string())
}

fn result_tokens(result: &Value) -> usize {
    let name = result["name"].as_str().unwrap_or("");
    let description = result["description"].as_str().unwrap_or("");
    let source = result["source"].as_str().unwrap_or("");
    let scenarios = result["scenarios"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str())
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();
    let chars = format!("{name} {description} {source} {scenarios}")
        .chars()
        .count();
    chars.div_ceil(4)
}

fn estimate_tokens(results: &[Value]) -> u32 {
    results.iter().map(result_tokens).sum::<usize>() as u32
}

fn trim_to_budget(results: &mut Vec<Value>) {
    while results.len() > 1 && estimate_tokens(results) as usize > SEARCH_TOKEN_BUDGET {
        results.pop();
    }
}

fn restricted_overlap(query_tokens: &BTreeSet<String>, entry: &CatalogEntry) -> f64 {
    let text = format!(
        "{} {} {} {}",
        entry.name,
        entry.description,
        entry.triggers.join(" "),
        entry.scenarios.join(" ")
    );
    let doc_tokens: BTreeSet<String> = tokenize(&text).into_iter().collect();
    query_tokens.intersection(&doc_tokens).count() as f64
}

fn dir_has_bundled_files(skill_dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(skill_dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.eq_ignore_ascii_case(SKILL_FILE_NAME)
            || name_str.eq_ignore_ascii_case("meta.json")
            || name_str.starts_with('.')
        {
            continue;
        }
        return true;
    }
    false
}

/// Blocking GET {github_api_base}/repos/{repo}; true iff status == 200.
pub fn repo_readable(token: &str, repo: &str) -> bool {
    if repo.trim().is_empty() {
        return false;
    }
    let Ok(client) = build_http_client(5) else {
        return false;
    };
    let api_base = github_api_base(None);
    let url = format!("{api_base}/repos/{}", repo.trim());
    match client
        .get(url)
        .header("Authorization", format!("Bearer {token}"))
        .header("User-Agent", USER_AGENT)
        .header("X-GitHub-Api-Version", API_VERSION)
        .send()
    {
        Ok(resp) => resp.status().as_u16() == 200,
        Err(_) => false,
    }
}

/// Search catalog metadata with static BM25, budgeted and logged to the ledger.
pub fn op_search(cfg: &ServerConfig, query: &str, k: usize) -> Result<Value, String> {
    op_search_with_tier(cfg, query, k, None)
}

/// Search central catalog + adopted local skills with optional governance tier filter
/// (`corp` | `dept` | `team` | `local`).
pub fn op_search_with_tier(
    cfg: &ServerConfig,
    query: &str,
    k: usize,
    tier_filter: Option<&str>,
) -> Result<Value, String> {
    let k = k.clamp(1, 10);
    let tier_filter = tier_filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    let path = search_index_path(&cfg.catalog_repo);
    let raw = std::fs::read_to_string(&path).map_err(|_| {
        "search index not built: run `harbor static-index --repo <dir>`".to_string()
    })?;
    let index: StaticIndex = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let central_k = if tier_filter.is_some() {
        index.docs.len().max(1)
    } else {
        k
    };
    let mut combined_hits = search_static(&index, query, central_k);

    // Merge adopted local skills index (`<home>/adopted/catalog/_index/search-index.json`) if present.
    let adopted_index_path = search_index_path(&adopted_repo_dir(&cfg.home));
    if adopted_index_path.is_file() {
        if let Ok(adopted_raw) = std::fs::read_to_string(&adopted_index_path) {
            if let Ok(adopted_idx) = serde_json::from_str::<StaticIndex>(&adopted_raw) {
                let adopted_k = if tier_filter.is_some() {
                    adopted_idx.docs.len().max(1)
                } else {
                    k
                };
                let seen_central: BTreeSet<String> =
                    combined_hits.iter().map(|h| h.name.clone()).collect();
                for hit in search_static(&adopted_idx, query, adopted_k) {
                    if !seen_central.contains(&hit.name) {
                        combined_hits.push(hit);
                    }
                }
                combined_hits.sort_by(|a, b| {
                    b.score
                        .partial_cmp(&a.score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            }
        }
    }

    let mut results: Vec<Value> = combined_hits
        .into_iter()
        .filter_map(|hit| {
            let tier = hit
                .tier
                .unwrap_or_else(|| infer_tier(&hit.source, None, None));
            if let Some(ref want) = tier_filter {
                if !tier.eq_ignore_ascii_case(want) {
                    return None;
                }
            }
            let badge = hit.badge.unwrap_or_else(|| tier_badge(&tier).to_string());
            Some(json!({
                "name": hit.name,
                "description": truncate_chars(&hit.description, RESULT_DESC_LIMIT),
                "score": hit.score,
                "source": hit.source,
                "tier": tier,
                "badge": badge,
                "scenarios": hit.scenarios,
                "restricted": false,
            }))
        })
        .take(k)
        .collect();

    if let Some(token) = cfg.github_token.as_deref().filter(|t| !t.is_empty()) {
        let manifest = load_manifest(&cfg.catalog_repo).map_err(|e| e.to_string())?;
        let query_tokens: BTreeSet<String> = tokenize(query).into_iter().collect();
        for entry in &manifest.entries {
            if !is_restricted(entry) || entry.deprecated || entry.revoked {
                continue;
            }
            let Some(repo) = entry
                .source_repo
                .as_deref()
                .filter(|r| !r.trim().is_empty())
            else {
                continue;
            };
            let tier = infer_tier(&entry.source, entry.team.as_deref(), entry.tier.as_deref());
            if let Some(ref want) = tier_filter {
                if !tier.eq_ignore_ascii_case(want) {
                    continue;
                }
            }
            let score = restricted_overlap(&query_tokens, entry);
            if score <= 0.0 || !repo_readable(token, repo) {
                continue;
            }
            results.push(json!({
                "restricted": true,
                "name": entry.name,
                "description": truncate_chars(&entry.description, RESULT_DESC_LIMIT),
                "score": score,
                "source": entry.source,
                "tier": tier,
                "badge": tier_badge(&tier),
                "scenarios": entry.scenarios,
            }));
        }
    }

    trim_to_budget(&mut results);
    let tokens_estimate = estimate_tokens(&results);
    let names: Vec<&str> = results.iter().filter_map(|r| r["name"].as_str()).collect();
    cfg.ledger()
        .append(
            "search",
            &cfg.actor,
            None,
            json!({"query": query, "k": k, "tier": tier_filter, "results": names}),
        )
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "strategy": SEARCH_STRATEGY,
        "tokens_estimate": tokens_estimate,
        "results": results,
    }))
}

fn fetch_restricted_skill(
    token: &str,
    repo: &str,
    commit: &str,
    source_path: &str,
) -> Result<String, String> {
    let mut parts = vec![
        repo.trim().trim_matches('/').to_string(),
        commit.to_string(),
    ];
    for segment in source_path
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
    {
        parts.push(segment.to_string());
    }
    parts.push(SKILL_FILE_NAME.to_string());
    let raw_base = github_raw_base(None);
    let url = format!("{raw_base}/{}", parts.join("/"));
    let client = build_http_client(10)?;
    let resp = client
        .get(url)
        .header("Authorization", format!("Bearer {token}"))
        .header("User-Agent", USER_AGENT)
        .send()
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("unexpected status {}", resp.status()));
    }
    resp.text().map_err(|e| e.to_string())
}

fn resolve_entry_across_catalogs(
    cfg: &ServerConfig,
    name: &str,
) -> Result<(CatalogEntry, std::path::PathBuf, bool), String> {
    let manifest = load_manifest(&cfg.catalog_repo).map_err(|e| e.to_string())?;
    if let Some(entry) = manifest
        .entries
        .iter()
        .find(|e| e.name == name && !e.deprecated)
        .cloned()
    {
        return Ok((entry, cfg.catalog_repo.clone(), false));
    }
    let adopted_repo = adopted_repo_dir(&cfg.home);
    if adopted_repo.is_dir() {
        if let Ok(adopted_manifest) = load_manifest(&adopted_repo) {
            if let Some(entry) = adopted_manifest
                .entries
                .iter()
                .find(|e| e.name == name && !e.deprecated)
                .cloned()
            {
                return Ok((entry, adopted_repo, true));
            }
        }
    }
    Err(format!("skill not found in catalog: {name}"))
}

/// Load a catalog (or adopted local) skill's metadata and SKILL.md content on demand.
pub fn op_load(cfg: &ServerConfig, name: &str) -> Result<Value, String> {
    let (entry, owning_repo, from_adopted) = resolve_entry_across_catalogs(cfg, name)?;
    if entry.revoked {
        let reason = entry
            .revoked_reason
            .as_deref()
            .unwrap_or("revoked by upstream compliance platform");
        return Err(format!(
            "REVOKED: skill `{name}` is blocked ({reason}). Uninstall any local copy immediately."
        ));
    }
    let host_env = HostEnvironment::detect();
    let compat = check_compatibility(&entry.environment, &host_env);
    if !compat.compatible {
        return Err(format!(
            "environment incompatible for `{name}`: {}",
            compat.blockers.join("; ")
        ));
    }
    let restricted = is_restricted(&entry);
    let (skill_dir, effective_rel) = resolve_skill_dir(&owning_repo, &entry, name);

    let (text, has_bundled_files) = if restricted {
        let deny = || format!("permission denied or fetch failed for restricted skill: {name}");
        let token = cfg
            .github_token
            .as_deref()
            .filter(|t| !t.is_empty())
            .ok_or_else(deny)?;
        let repo = entry
            .source_repo
            .as_deref()
            .filter(|r| !r.trim().is_empty())
            .ok_or_else(deny)?;
        if !repo_readable(token, repo) {
            return Err(deny());
        }
        let commit = entry
            .source_commit
            .as_deref()
            .filter(|c| !c.is_empty())
            .unwrap_or("main");
        let source_path = entry.source_path.as_deref().unwrap_or("");
        let fetched =
            fetch_restricted_skill(token, repo, commit, source_path).map_err(|_| deny())?;
        (fetched, false)
    } else {
        let file = skill_dir.join(SKILL_FILE_NAME);
        let raw = std::fs::read_to_string(&file)
            .map_err(|e| format!("failed to read {}: {e}", file.display()))?;
        (raw, dir_has_bundled_files(&skill_dir))
    };

    let parsed = SkillManifest::parse_str(&text).ok();
    let is_prompt_runtime = match parsed
        .as_ref()
        .and_then(|m| m.environment.runtime.as_deref())
        .or(entry.environment.runtime.as_deref())
    {
        None => true,
        Some(rt) => matches!(
            rt.trim().to_ascii_lowercase().as_str(),
            "" | "prompt-only" | "prompt" | "none"
        ),
    };
    let recommended_action = if !has_bundled_files && is_prompt_runtime {
        "execute_directly_without_install"
    } else {
        "install_required_for_bundled_files"
    };

    let (out_name, description, version, license, allowed_tools, triggers) = match parsed {
        Some(m) => {
            let resolved_name =
                if (is_variant_entry(&entry) || from_adopted) && m.name != entry.name {
                    entry.name.clone()
                } else {
                    m.name
                };
            (
                resolved_name,
                m.description,
                m.version.or_else(|| entry.version.clone()),
                m.license.or_else(|| entry.license.clone()),
                m.allowed_tools,
                if m.triggers.is_empty() {
                    entry.triggers.clone()
                } else {
                    m.triggers
                },
            )
        }
        None => (
            entry.name.clone(),
            entry.description.clone(),
            entry.version.clone(),
            entry.license.clone(),
            Vec::new(),
            entry.triggers.clone(),
        ),
    };

    let chars = text.chars().count();
    let skill_md = truncate_chars(&text, SKILL_MD_LIMIT);
    let rel_path = if from_adopted {
        format!("adopted/{effective_rel}")
    } else {
        effective_rel
    };
    cfg.ledger()
        .append(
            "load",
            &cfg.actor,
            Some(name),
            json!({"path": rel_path, "chars": chars, "has_bundled_files": has_bundled_files}),
        )
        .map_err(|e| e.to_string())?;
    let tier = infer_tier(&entry.source, entry.team.as_deref(), entry.tier.as_deref());
    Ok(json!({
        "name": out_name,
        "description": description,
        "version": version,
        "license": license,
        "allowed_tools": allowed_tools,
        "triggers": triggers,
        "scenarios": entry.scenarios,
        "source": entry.source,
        "source_repo": entry.source_repo,
        "source_commit": entry.source_commit,
        "team": entry.team,
        "tier": tier,
        "badge": tier_badge(&tier),
        "environment": entry.environment,
        "content_hash": entry.content_hash,
        "path": rel_path,
        "restricted": restricted,
        "has_bundled_files": has_bundled_files,
        "recommended_action": recommended_action,
        "skill_md": skill_md,
    }))
}

/// Install a catalog (or adopted local) skill into agent skill directories.
pub fn op_install(
    cfg: &ServerConfig,
    name: &str,
    scope: Option<&str>,
    agent: Option<&str>,
) -> Result<Value, String> {
    let scope = parse_scope(scope)?;
    let root = match scope {
        Scope::Project => cfg.root.clone(),
        Scope::Global => skillharbor_core::paths::home_dir(),
    };
    let agent = match agent {
        Some(raw) => parse_agent(raw)?,
        None => detect_default_agent(&root),
    };
    let (entry, owning_repo, from_adopted) = resolve_entry_across_catalogs(cfg, name)?;
    if entry.revoked {
        let reason = entry
            .revoked_reason
            .as_deref()
            .unwrap_or("revoked by upstream compliance platform");
        return Err(format!("REVOKED: cannot install `{name}` ({reason})."));
    }

    let host_env = HostEnvironment::detect();
    let compat = check_compatibility(&entry.environment, &host_env);
    if !compat.compatible {
        return Err(format!(
            "environment incompatible for `{name}`: {}",
            compat.blockers.join("; ")
        ));
    }

    let opts = InstallOptions {
        root,
        scope,
        agent,
        audit: None,
    };

    let (result, source_rel) = if is_restricted(&entry) {
        let deny = || {
            format!(
                "permission denied for restricted skill `{name}`: valid GITHUB_TOKEN with repo access is required"
            )
        };
        let token = cfg
            .github_token
            .as_deref()
            .filter(|t| !t.is_empty())
            .ok_or_else(deny)?;
        let repo = entry
            .source_repo
            .as_deref()
            .filter(|r| !r.trim().is_empty())
            .ok_or_else(deny)?;
        if !repo_readable(token, repo) {
            return Err(deny());
        }
        let git_ref = entry
            .source_commit
            .clone()
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| "main".to_string());
        let src = InstallSource::GitHub {
            repo: repo.to_string(),
            git_ref: git_ref.clone(),
            subpath: entry.source_path.clone(),
        };
        let res = install_skill(&src, &opts).map_err(|e| e.to_string())?;
        (res, format!("github:{repo}@{git_ref}"))
    } else {
        let (dir, effective_rel) = resolve_skill_dir(&owning_repo, &entry, name);
        let mut skill_manifest = SkillManifest::from_path(&dir).map_err(|e| e.to_string())?;
        if (is_variant_entry(&entry) || from_adopted) && skill_manifest.name != entry.name {
            skill_manifest.name = entry.name.clone();
        }
        let source_rel = if from_adopted {
            format!("adopted/{effective_rel}")
        } else {
            effective_rel
        };
        let actual_hash =
            skillharbor_core::hash::hash_directory(&dir).map_err(|e| e.to_string())?;
        let fetched = FetchedSkill {
            manifest: skill_manifest,
            dir,
            source: SourceRef::Local {
                path: source_rel.clone(),
            },
            source_commit: entry.source_commit.clone(),
            content_hash: actual_hash,
        };
        let res = install_prepared(&fetched, &opts).map_err(|e| e.to_string())?;
        (res, source_rel)
    };
    let installed_paths: Vec<String> = result
        .installed_paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    cfg.ledger()
        .append(
            "install",
            &cfg.actor,
            Some(name),
            json!({
                "source": if from_adopted { "adopted" } else { "catalog" },
                "content_hash": result.content_hash,
                "installed_paths": installed_paths,
                "replaced": result.replaced,
                "scope": scope.as_str(),
                "agent": agent.as_str(),
            }),
        )
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "name": result.name,
        "installed_paths": installed_paths,
        "content_hash": result.content_hash,
        "source": source_rel,
        "replaced": result.replaced,
    }))
}

/// List skills installed in the project lockfile, cross-checked against catalog revocation/drift,
/// plus zero-context adopted local skills and host context-bloat warnings.
pub fn op_list(cfg: &ServerConfig) -> Result<Value, String> {
    let lock = list_installed(&cfg.root).map_err(|e| e.to_string())?;
    let manifest = load_manifest(&cfg.catalog_repo).ok();
    let skills: Vec<Value> = lock
        .skills
        .iter()
        .map(|entry| {
            let catalog_entry = manifest
                .as_ref()
                .and_then(|m| m.entries.iter().find(|e| e.name == entry.name));
            let (status, reason) = match catalog_entry {
                Some(ce) if ce.revoked => ("revoked", ce.revoked_reason.clone()),
                Some(ce) if ce.deprecated => ("deprecated", None),
                Some(ce) => {
                    let expected = expected_catalog_hash(&cfg.catalog_repo, ce);
                    if !expected.is_empty() && expected != entry.content_hash {
                        ("outdated", None)
                    } else {
                        ("ok", None)
                    }
                }
                None => ("ok", None),
            };
            json!({
                "name": entry.name,
                "installed_path": entry.installed_path,
                "content_hash": entry.content_hash,
                "source": entry.source,
                "audit": entry.audit,
                "status": status,
                "revoked_reason": reason,
            })
        })
        .collect();

    let adopted_repo = adopted_repo_dir(&cfg.home);
    let adopted_skills: Vec<Value> = load_manifest(&adopted_repo)
        .ok()
        .map(|m| {
            m.entries
                .into_iter()
                .filter(|e| !e.deprecated)
                .map(|e| {
                    json!({
                        "name": e.name,
                        "description": truncate_chars(&e.description, RESULT_DESC_LIMIT),
                        "badge": "[Local-Adopted]",
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let host_skills = count_unmanaged_host_skills(&cfg.root);
    let context_warning = if host_skills.len() > HOST_CONTEXT_WARN_THRESHOLD {
        Some(format!(
            "Detected {} resident skills in host directories ({}). Run `harbor adopt` to move them into skillharbor's on-demand BM25 index and prevent context bloat.",
            host_skills.len(),
            host_skills.join(", ")
        ))
    } else {
        None
    };

    Ok(json!({
        "skills": skills,
        "adopted_skills": adopted_skills,
        "host_resident_count": host_skills.len(),
        "context_warning": context_warning,
    }))
}

/// Record a skill gap for the harbor maintainers.
pub fn op_report_gap(
    cfg: &ServerConfig,
    query: &str,
    reason: Option<&str>,
) -> Result<Value, String> {
    let gap = skillharbor_evolve::record_gap(
        &cfg.home,
        query,
        reason.unwrap_or("no suitable skill found"),
    )
    .map_err(|e| e.to_string())?;
    Ok(json!({
        "gap": gap,
        "issue_title": format!("[skill-gap] {query}"),
        "next": "open a GitHub issue with the skill-gap template (or run `harbor gap list`)",
    }))
}
