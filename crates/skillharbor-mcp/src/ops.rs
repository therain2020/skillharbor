//! Testable operations behind the five MCP tools.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use skillharbor_audit::scan::audit_dir;
use skillharbor_audit::{Decision as AuditDecision, Verdict};
use skillharbor_core::lock::Scope;
use skillharbor_core::manifest::{SkillManifest, SKILL_FILE_NAME};
use skillharbor_core::paths::Agent;
use skillharbor_index::{route, RouteOptions};
use skillharbor_install::{
    fetch_skill, install_prepared, list_installed, FetchedSkill, InstallOptions, InstallSource,
};
use skillharbor_store::policy::{
    evaluate, is_approved, load_policy, trust_tier_for, PolicyConfig, PolicyDecision, PolicyInput,
};
use tempfile::TempDir;

use crate::ServerConfig;

const BODY_CHAR_LIMIT: usize = 8000;
const SEARCH_TOKEN_BUDGET: usize = 300;

fn decision_str(decision: &AuditDecision) -> &'static str {
    match decision {
        AuditDecision::Allow => "allow",
        AuditDecision::Warn => "warn",
        AuditDecision::Deny => "deny",
    }
}

fn parse_scope(raw: Option<&str>) -> Result<Scope, String> {
    match raw.unwrap_or("project").to_ascii_lowercase().as_str() {
        "project" => Ok(Scope::Project),
        "global" => Ok(Scope::Global),
        other => Err(format!(
            "invalid scope `{other}`: expected `project` or `global`"
        )),
    }
}

fn parse_agent(raw: Option<&str>) -> Result<Agent, String> {
    match raw.unwrap_or("all").to_ascii_lowercase().as_str() {
        "all" => Ok(Agent::All),
        "claude" => Ok(Agent::Claude),
        "codex" => Ok(Agent::Codex),
        other => Err(format!(
            "invalid agent `{other}`: expected `all`, `claude`, or `codex`"
        )),
    }
}

/// Fetches a source into a temp dir and audits it. The returned `TempDir`
/// guard keeps extracted GitHub sources alive for the caller.
fn fetch_and_audit(
    cfg: &ServerConfig,
    source: &str,
) -> Result<(TempDir, FetchedSkill, Verdict, PolicyConfig), String> {
    let src = InstallSource::parse(source).map_err(|e| e.to_string())?;
    let work = tempfile::tempdir().map_err(|e| e.to_string())?;
    let fetched = fetch_skill(&src, work.path()).map_err(|e| e.to_string())?;
    let verdict = audit_dir(&fetched.dir).map_err(|e| e.to_string())?;
    let policy = load_policy(&cfg.policy_path()).map_err(|e| e.to_string())?;
    Ok((work, fetched, verdict, policy))
}

fn resolve_installed_dir(root: &Path, installed_path: &str) -> PathBuf {
    let path = PathBuf::from(installed_path);
    if path.is_absolute() {
        path
    } else {
        root.join(path)
    }
}

fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() > limit {
        let mut out: String = text.chars().take(limit).collect();
        out.push_str("\n...[truncated]");
        out
    } else {
        text.to_string()
    }
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Best-effort refresh of `<home>/library/<name>` so the index source stays current.
fn sync_library(cfg: &ServerConfig, name: &str, src: &Path) {
    let dest = cfg.home.join("library").join(name);
    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if dest.exists() {
        let _ = std::fs::remove_dir_all(&dest);
    }
    let _ = copy_dir(src, &dest);
}

/// Search indexed skills: metadata only, budgeted, logged to the ledger.
pub fn op_search(cfg: &ServerConfig, query: &str, k: Option<u32>) -> Result<Value, String> {
    let k = k.unwrap_or(5).clamp(1, 10) as usize;
    let opts = RouteOptions {
        k,
        token_budget: SEARCH_TOKEN_BUDGET,
        use_dense: true,
        use_rerank: true,
    };
    let result = route(&cfg.index_dir, query, &opts).map_err(|e| match e {
        skillharbor_index::IndexError::NotIndexed(_) => {
            "index not built: run `skillharbor index build`".to_string()
        }
        other => other.to_string(),
    })?;
    let names: Vec<&str> = result.skills.iter().map(|s| s.name.as_str()).collect();
    cfg.ledger()
        .append(
            "search",
            &cfg.actor,
            None,
            json!({"query": query, "k": k, "results": names}),
        )
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "strategy": result.strategy,
        "estimated_tokens": result.estimated_tokens,
        "skills": result.skills,
    }))
}

/// Fetch and statically audit a skill source without installing it.
pub fn op_audit(cfg: &ServerConfig, source: &str) -> Result<Value, String> {
    let (_work, fetched, verdict, policy) = fetch_and_audit(cfg, source)?;
    let name = fetched.manifest.name.clone();
    let trust_tier = trust_tier_for(&policy, None, None);
    let decision = decision_str(&verdict.decision);
    cfg.ledger()
        .append(
            "audit",
            &cfg.actor,
            Some(&name),
            json!({
                "source": source,
                "decision": decision,
                "score": verdict.score,
                "findings": verdict.findings.len(),
                "content_hash": fetched.content_hash,
            }),
        )
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "name": name,
        "source": source,
        "content_hash": fetched.content_hash,
        "verdict": verdict,
        "trust_tier": trust_tier,
    }))
}

/// Fetch, audit, evaluate policy, and install a skill.
pub fn op_install(
    cfg: &ServerConfig,
    source: &str,
    scope: Option<&str>,
    agent: Option<&str>,
) -> Result<Value, String> {
    let scope = parse_scope(scope)?;
    let agent = parse_agent(agent)?;
    let (_work, fetched, verdict, policy) = fetch_and_audit(cfg, source)?;
    let name = fetched.manifest.name.clone();
    let content_hash = fetched.content_hash.clone();
    let trust_tier = trust_tier_for(&policy, None, None);
    let input = PolicyInput {
        skill: name.clone(),
        trust_tier,
        publisher: None,
        audit_decision: Some(decision_str(&verdict.decision).to_string()),
        finding_severities: verdict
            .findings
            .iter()
            .map(|f| f.severity.as_str().to_string())
            .collect(),
        rule_ids: verdict.findings.iter().map(|f| f.rule_id.clone()).collect(),
        signed: false,
    };
    let policy_reason = match evaluate(&policy, &input) {
        PolicyDecision::Deny { reason } => {
            cfg.ledger()
                .append(
                    "deny",
                    &cfg.actor,
                    Some(&name),
                    json!({
                        "reason": reason,
                        "decision": "deny",
                        "score": verdict.score,
                        "content_hash": content_hash,
                        "source": source,
                    }),
                )
                .map_err(|e| e.to_string())?;
            let mut msg = format!("denied: {reason}");
            for f in verdict.findings.iter().take(3) {
                msg.push_str(&format!(
                    "\n- [{}] {} {}:{} {}",
                    f.severity.as_str(),
                    f.rule_id,
                    f.file,
                    f.line,
                    f.message
                ));
            }
            return Err(msg);
        }
        PolicyDecision::RequireApproval { reason } => {
            let approved = is_approved(&cfg.approvals_path(), &name, &content_hash)
                .map_err(|e| e.to_string())?;
            if approved {
                format!("approved: {reason}")
            } else {
                cfg.ledger()
                    .append(
                        "policy",
                        &cfg.actor,
                        Some(&name),
                        json!({"decision": "require_approval", "reason": reason}),
                    )
                    .map_err(|e| e.to_string())?;
                return Err(format!(
                    "approval required: {reason}. Ask a human to run: skillharbor approve {name} {content_hash}"
                ));
            }
        }
        PolicyDecision::Allow { reason } => reason,
    };

    let root = match scope {
        Scope::Project => cfg.root.clone(),
        Scope::Global => skillharbor_core::paths::home_dir(),
    };
    let opts = InstallOptions {
        root,
        scope,
        agent,
        audit: Some("allow".to_string()),
    };
    let result = install_prepared(&fetched, &opts).map_err(|e| e.to_string())?;
    sync_library(cfg, &name, &fetched.dir);

    let installed_paths: Vec<String> = result
        .installed_paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    cfg.ledger()
        .append(
            "install",
            &cfg.actor,
            Some(&name),
            json!({
                "source": source,
                "content_hash": result.content_hash,
                "installed_paths": installed_paths,
                "scope": scope.as_str(),
                "agent": agent.as_str(),
                "replaced": result.replaced,
                "policy_reason": policy_reason,
            }),
        )
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "name": result.name,
        "installed_paths": installed_paths,
        "content_hash": result.content_hash,
        "source_commit": result.source_commit,
        "replaced": result.replaced,
        "policy_reason": policy_reason,
        "note": "re-run `skillharbor index build` to make it searchable",
    }))
}

/// Load an installed skill's SKILL.md content (capped at 8000 chars).
pub fn op_load(cfg: &ServerConfig, name: &str) -> Result<Value, String> {
    let lock = list_installed(&cfg.root).map_err(|e| e.to_string())?;
    let entry = lock
        .find(name)
        .cloned()
        .ok_or_else(|| format!("skill not installed: {name}"))?;
    let dir = resolve_installed_dir(&cfg.root, &entry.installed_path);
    let skill_file = dir.join(SKILL_FILE_NAME);
    let raw = std::fs::read_to_string(&skill_file)
        .map_err(|e| format!("failed to read {}: {e}", skill_file.display()))?;
    let manifest = SkillManifest::parse_str(&raw).map_err(|e| e.to_string())?;
    let body = truncate_chars(&raw, BODY_CHAR_LIMIT);
    let body_len = body.chars().count();
    cfg.ledger()
        .append(
            "load",
            &cfg.actor,
            Some(name),
            json!({"path": dir.to_string_lossy(), "chars": body_len}),
        )
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "name": manifest.name,
        "description": manifest.description,
        "version": manifest.version,
        "license": manifest.license,
        "allowed_tools": manifest.allowed_tools,
        "body": body,
        "content_hash": entry.content_hash,
        "installed_path": entry.installed_path,
        "source": entry.source,
    }))
}

/// List skills installed in the project lockfile.
pub fn op_list(cfg: &ServerConfig) -> Result<Value, String> {
    let lock = list_installed(&cfg.root).map_err(|e| e.to_string())?;
    let mut skills = Vec::with_capacity(lock.skills.len());
    for entry in &lock.skills {
        let dir = resolve_installed_dir(&cfg.root, &entry.installed_path);
        let description = SkillManifest::from_path(&dir)
            .map(|m| m.description)
            .unwrap_or_default();
        skills.push(json!({
            "name": entry.name,
            "description": description,
            "installed_path": entry.installed_path,
            "content_hash": entry.content_hash,
            "source": entry.source.clone(),
            "audit": entry.audit.clone(),
        }));
    }
    cfg.ledger()
        .append("list", &cfg.actor, None, json!({"count": skills.len()}))
        .map_err(|e| e.to_string())?;
    Ok(json!({"skills": skills}))
}
