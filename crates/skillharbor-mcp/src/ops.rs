//! Testable operations behind the five MCP tools.

use std::collections::BTreeSet;
use std::time::Duration;

use serde_json::{json, Value};
use skillharbor_catalog::catalog::{load_manifest, CatalogEntry};
use skillharbor_core::lock::Scope;
use skillharbor_core::manifest::{SkillManifest, SKILL_FILE_NAME};
use skillharbor_core::paths::Agent;
use skillharbor_core::source::SourceRef;
use skillharbor_install::{install_prepared, list_installed, FetchedSkill, InstallOptions};
use skillharbor_site::index::{StaticIndex, SEARCH_INDEX_FILE};
use skillharbor_site::{search_static, tokenize};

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

fn parse_agent(raw: Option<&str>) -> Result<Agent, String> {
    let raw = raw.unwrap_or("all");
    Agent::parse(raw)
        .ok_or_else(|| format!("invalid agent `{raw}`: expected `all`, `claude`, or `codex`"))
}

fn search_index_path(cfg: &ServerConfig) -> std::path::PathBuf {
    cfg.catalog_repo
        .join(skillharbor_catalog::catalog::INDEX_DIR)
        .join(SEARCH_INDEX_FILE)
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

/// Blocking GET https://api.github.com/repos/{repo}; true iff status == 200.
pub fn repo_readable(token: &str, repo: &str) -> bool {
    if repo.trim().is_empty() {
        return false;
    }
    let client = match reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
    {
        Ok(client) => client,
        Err(_) => return false,
    };
    let url = format!("https://api.github.com/repos/{}", repo.trim());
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
    let k = k.clamp(1, 10);
    let path = search_index_path(cfg);
    let raw = std::fs::read_to_string(&path).map_err(|_| {
        "search index not built: run `harbor static-index --repo <dir>`".to_string()
    })?;
    let index: StaticIndex = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let hits = search_static(&index, query, k);

    let mut results: Vec<Value> = hits
        .into_iter()
        .map(|hit| {
            json!({
                "name": hit.name,
                "description": truncate_chars(&hit.description, RESULT_DESC_LIMIT),
                "score": hit.score,
                "source": hit.source,
                "scenarios": hit.scenarios,
                "restricted": false,
            })
        })
        .collect();

    if let Some(token) = cfg.github_token.as_deref().filter(|t| !t.is_empty()) {
        let manifest = load_manifest(&cfg.catalog_repo).map_err(|e| e.to_string())?;
        let query_tokens: BTreeSet<String> = tokenize(query).into_iter().collect();
        for entry in &manifest.entries {
            if !is_restricted(entry) || entry.deprecated {
                continue;
            }
            let Some(repo) = entry
                .source_repo
                .as_deref()
                .filter(|r| !r.trim().is_empty())
            else {
                continue;
            };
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
            json!({"query": query, "k": k, "results": names}),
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
    let url = format!("https://raw.githubusercontent.com/{}", parts.join("/"));
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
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

/// Load a catalog skill's metadata and SKILL.md content on demand.
pub fn op_load(cfg: &ServerConfig, name: &str) -> Result<Value, String> {
    let manifest = load_manifest(&cfg.catalog_repo).map_err(|e| e.to_string())?;
    let entry = manifest
        .entries
        .iter()
        .find(|e| e.name == name && !e.deprecated)
        .cloned()
        .ok_or_else(|| format!("skill not found in catalog: {name}"))?;
    let restricted = is_restricted(&entry);

    let text = if restricted {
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
        fetch_restricted_skill(token, repo, commit, source_path).map_err(|_| deny())?
    } else {
        let file = cfg
            .catalog_repo
            .join(skillharbor_catalog::catalog::CATALOG_DIR)
            .join(name)
            .join(SKILL_FILE_NAME);
        std::fs::read_to_string(&file)
            .map_err(|e| format!("failed to read {}: {e}", file.display()))?
    };

    let parsed = SkillManifest::parse_str(&text).ok();
    let (out_name, description, version, license, allowed_tools, triggers) = match parsed {
        Some(m) => (
            m.name,
            m.description,
            m.version.or_else(|| entry.version.clone()),
            m.license.or_else(|| entry.license.clone()),
            m.allowed_tools,
            if m.triggers.is_empty() {
                entry.triggers.clone()
            } else {
                m.triggers
            },
        ),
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
    let rel_path = format!("{}/{}", skillharbor_catalog::catalog::CATALOG_DIR, name);
    cfg.ledger()
        .append(
            "load",
            &cfg.actor,
            Some(name),
            json!({"path": rel_path, "chars": chars}),
        )
        .map_err(|e| e.to_string())?;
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
        "content_hash": entry.content_hash,
        "path": rel_path,
        "restricted": restricted,
        "skill_md": skill_md,
    }))
}

/// Install a catalog skill into agent skill directories.
pub fn op_install(
    cfg: &ServerConfig,
    name: &str,
    scope: Option<&str>,
    agent: Option<&str>,
) -> Result<Value, String> {
    let scope = parse_scope(scope)?;
    let agent = parse_agent(agent)?;
    let manifest = load_manifest(&cfg.catalog_repo).map_err(|e| e.to_string())?;
    let entry = manifest
        .entries
        .iter()
        .find(|e| e.name == name && !e.deprecated)
        .ok_or_else(|| format!("skill not found in catalog: {name}"))?;
    if is_restricted(entry) {
        return Err(
            "restricted skills cannot be installed directly from the catalog index; use `harbor install <source>`"
                .to_string(),
        );
    }

    let dir = cfg
        .catalog_repo
        .join(skillharbor_catalog::catalog::CATALOG_DIR)
        .join(name);
    let skill_manifest = SkillManifest::from_path(&dir).map_err(|e| e.to_string())?;
    let source_rel = format!("{}/{}", skillharbor_catalog::catalog::CATALOG_DIR, name);
    let fetched = FetchedSkill {
        manifest: skill_manifest,
        dir,
        source: SourceRef::Local {
            path: source_rel.clone(),
        },
        source_commit: entry.source_commit.clone(),
        content_hash: entry.content_hash.clone(),
    };
    let root = match scope {
        Scope::Project => cfg.root.clone(),
        Scope::Global => skillharbor_core::paths::home_dir(),
    };
    let opts = InstallOptions {
        root,
        scope,
        agent,
        audit: None,
    };
    let result = install_prepared(&fetched, &opts).map_err(|e| e.to_string())?;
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
                "source": "catalog",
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

/// List skills installed in the project lockfile.
pub fn op_list(cfg: &ServerConfig) -> Result<Value, String> {
    let lock = list_installed(&cfg.root).map_err(|e| e.to_string())?;
    let skills: Vec<Value> = lock
        .skills
        .iter()
        .map(|entry| {
            json!({
                "name": entry.name,
                "installed_path": entry.installed_path,
                "content_hash": entry.content_hash,
                "source": entry.source,
                "audit": entry.audit,
            })
        })
        .collect();
    Ok(json!({"skills": skills}))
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
