//! Pure-static GitHub Pages portal builder for skillharbor (Google Material 3 / Cloud design).

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;
use skillharbor_catalog::catalog::{load_manifest, CatalogEntry, CATALOG_DIR};
use skillharbor_core::now_unix;

use crate::index::{
    build_index_from_entries, is_indexed, StaticDoc, StaticIndex, SEARCH_INDEX_FILE,
};
use crate::SiteError;

const APP_JS: &str = include_str!("../assets/app.js");
const STYLE_CSS: &str = include_str!("../assets/style.css");
const SCENARIOS_FILE: &str = "scenarios.yaml";
const SITE_CONFIG_FILE: &str = "site.json";
const DEFAULT_ISSUE_URL: &str = "issues/new?template=skill-gap.yml";

const BRAND_MARK_SVG: &str = r##"<svg class="brand-mark" viewBox="0 0 28 28" fill="none" xmlns="http://www.w3.org/2000/svg" aria-hidden="true"><rect x="2" y="2" width="11" height="11" rx="3.5" fill="#4285F4"/><rect x="15" y="2" width="11" height="11" rx="3.5" fill="#34A853"/><rect x="2" y="15" width="11" height="11" rx="3.5" fill="#FBBC04"/><rect x="15" y="15" width="11" height="11" rx="3.5" fill="#EA4335"/></svg>"##;

const DEFAULT_SCENARIOS: &[(&str, &str, &str, &[&str])] = &[
    (
        "weekly-report",
        "Docs & Reports",
        "Draft status reports, technical specs, and Word/PDF documents",
        &["weekly", "report", "doc", "docx", "pdf", "summary"],
    ),
    (
        "slides",
        "Slides & Design",
        "Build slide decks, UI layouts, and frontend interfaces",
        &["ppt", "pptx", "slides", "presentation", "design", "frontend"],
    ),
    (
        "data",
        "Data & Spreadsheets",
        "Analyze metrics, audit SQL queries, and process spreadsheets",
        &["data", "sql", "xlsx", "spreadsheet", "analytics", "metrics"],
    ),
    (
        "code-review",
        "Code Review & Debug",
        "Audit security baselines, systematically debug, and enforce TDD",
        &["review", "debug", "debugging", "test", "tdd", "security", "react"],
    ),
    (
        "meeting-notes",
        "Planning & MCP",
        "Structure engineering plans, meeting notes, and MCP servers",
        &["plan", "notes", "minutes", "mcp", "brainstorming", "workflow"],
    ),
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Scenario {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[allow(dead_code)]
struct ScenariosFile {
    #[serde(default)]
    scenarios: Vec<Scenario>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SiteStats {
    pub pages: usize,
    pub docs_indexed: usize,
    pub search_index_bytes: usize,
    pub out_dir: String,
}

fn default_scenarios() -> Vec<Scenario> {
    DEFAULT_SCENARIOS
        .iter()
        .map(|(id, name, description, keywords)| Scenario {
            id: (*id).to_string(),
            name: (*name).to_string(),
            keywords: keywords.iter().map(|k| (*k).to_string()).collect(),
            description: Some((*description).to_string()),
        })
        .collect()
}

/// Load repo_root/scenarios.yaml; missing/empty/invalid -> built-in defaults.
pub fn load_scenarios(repo_root: &Path) -> Vec<Scenario> {
    let path = repo_root.join(SCENARIOS_FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return default_scenarios();
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    if text.trim().is_empty() {
        return default_scenarios();
    }
    let value: Value = match serde_yaml_ng::from_str(text) {
        Ok(v) => v,
        Err(_) => return default_scenarios(),
    };
    let items = match &value {
        Value::Mapping(map) => map
            .iter()
            .find(|(k, _)| k.as_str() == Some("scenarios"))
            .and_then(|(_, v)| v.as_sequence()),
        Value::Sequence(seq) => Some(seq),
        _ => None,
    };
    let Some(items) = items else {
        return default_scenarios();
    };
    let mut out = Vec::new();
    for (idx, item) in items.iter().enumerate() {
        if let Some(scenario) = parse_scenario(item, idx) {
            out.push(scenario);
        }
    }
    if out.is_empty() {
        default_scenarios()
    } else {
        out
    }
}

fn parse_scenario(value: &Value, index: usize) -> Option<Scenario> {
    let map = value.as_mapping()?;
    let get = |key: &str| {
        map.iter()
            .find(|(k, _)| k.as_str() == Some(key))
            .map(|(_, v)| v)
    };
    let name = get("name")
        .or_else(|| get("title"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    let id = get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    let description = get("description")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let keywords = match get("keywords") {
        Some(Value::Sequence(seq)) => seq
            .iter()
            .filter_map(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>(),
        Some(Value::String(s)) => s
            .split([',', '，', '、'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    };
    if name.is_empty() && keywords.is_empty() && id.is_empty() {
        return None;
    }
    let name = if name.is_empty() {
        id.to_string()
    } else {
        name.to_string()
    };
    let id = if id.is_empty() {
        derive_id(&name, &keywords, index)
    } else {
        id.to_string()
    };
    Some(Scenario {
        id,
        name,
        keywords,
        description,
    })
}

fn slug(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .split('-')
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

fn derive_id(name: &str, keywords: &[String], index: usize) -> String {
    let from_name = slug(name);
    if !from_name.is_empty() {
        return from_name;
    }
    for keyword in keywords {
        let from_keyword = slug(keyword);
        if !from_keyword.is_empty() {
            return from_keyword;
        }
    }
    format!("scenario-{}", index + 1)
}

fn parse_git_remote_repo(repo_root: &Path) -> Option<(Option<String>, String)> {
    let git_cfg = repo_root.join(".git").join("config");
    let text = std::fs::read_to_string(git_cfg).ok()?;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        let Some(rest) = line.strip_prefix("url") else {
            continue;
        };
        let Some(eq_rest) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let url = eq_rest.trim().trim_matches('"').trim_end_matches(".git");
        if let Some(after_scheme) = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"))
        {
            let mut segs = after_scheme.split('/').filter(|s| !s.is_empty());
            let host = segs.next()?;
            let owner = segs.next()?;
            let repo = segs.next()?;
            return Some((Some(host.to_string()), format!("{owner}/{repo}")));
        }
        if let Some(after_at) = url.strip_prefix("git@") {
            if let Some((host, path)) = after_at.split_once(':') {
                let clean = path.trim_matches('/');
                if clean.split('/').count() == 2 {
                    return Some((Some(host.to_string()), clean.to_string()));
                }
            }
        }
    }
    None
}

fn resolve_issue_url(repo_root: &Path) -> String {
    let path = repo_root.join(SITE_CONFIG_FILE);
    if let Ok(text) = std::fs::read_to_string(&path) {
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(text) {
            let host_override = value
                .get("github_host")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let repo = value
                .get("repo")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .map(|s| s.trim_matches('/'))
                .filter(|s| !s.is_empty());
            if let Some(repo) = repo {
                let web_base = skillharbor_core::github::github_web_base(host_override);
                return format!("{web_base}/{repo}/issues/new?template=skill-gap.yml");
            }
        }
    }
    if let Some((host, repo)) = parse_git_remote_repo(repo_root) {
        let web_base = skillharbor_core::github::github_web_base(host.as_deref());
        return format!("{web_base}/{repo}/issues/new?template=skill-gap.yml");
    }
    DEFAULT_ISSUE_URL.to_string()
}

fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_inline_json(json: &str) -> String {
    let mut out = String::with_capacity(json.len());
    for ch in json.chars() {
        match ch {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            _ => out.push(ch),
        }
    }
    out
}

fn unique_sources(docs: &[StaticDoc]) -> usize {
    docs.iter()
        .map(|d| d.source.as_str())
        .collect::<BTreeSet<_>>()
        .len()
}

fn validate_name(name: &str) -> Result<(), SiteError> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) {
        return Err(SiteError::Invalid(format!("invalid skill name: {name}")));
    }
    Ok(())
}

fn render_index_html(
    index: &StaticIndex,
    scenarios: &[Scenario],
    issue_url: &str,
) -> Result<String, SiteError> {
    let mut chips = String::new();
    for scenario in scenarios {
        chips.push_str(&format!(
            "<button type=\"button\" class=\"chip\" data-scenario=\"{}\" data-keywords=\"{}\">{}</button>\n",
            escape_html(&scenario.id),
            escape_html(&scenario.keywords.join(" ")),
            escape_text(&scenario.name),
        ));
    }
    let cfg = serde_json::json!({
        "issue_url": issue_url,
        "scenarios": scenarios,
        "inline_index": index,
    });
    let cfg_json = escape_inline_json(&serde_json::to_string(&cfg)?);
    let html = format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>skillharbor · Enterprise Agent Skill Registry</title>
<link rel="stylesheet" href="style.css">
</head>
<body>
<div class="google-accent-strip"></div>
<nav class="topbar" aria-label="Global Navigation">
<div class="topbar-inner">
<div class="brand-lockup">
{brand_mark}
<span class="brand-wordmark">skillharbor</span>
<span class="brand-divider"></span>
<span class="brand-subtitle">Enterprise Agent Skill Registry</span>
</div>
<div class="topbar-actions">
<span class="brand-pill">Code: skillharbor</span>
<span class="stat-pill">{skills} skills · {sources} sources</span>
<a id="gap-link-top" class="btn-outlined" href="{issue_url}" target="_blank" rel="noopener">Request a Skill</a>
</div>
</div>
</nav>

<main class="container">
<header class="hero">
<h1>Discover vetted Agent Skills across your enterprise</h1>
<p class="tagline">Zero new infrastructure. One GitHub repository aggregates audited skills across compliance tiers and routes them to VS Code Copilot and OpenCode within a hard 300-token metadata budget.</p>

<div class="search-box">
<svg class="search-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><circle cx="11" cy="11" r="7"/><path d="M20 20l-3.5-3.5" stroke-linecap="round"/></svg>
<input id="search" type="search" placeholder="What do you want your coding agent to do? (e.g., PowerPoint deck, PDF forms, React, TDD)" autocomplete="off" aria-label="Search skills">
<span class="search-kbd">/</span>
</div>

<div class="filter-controls">
<div class="scenarios" aria-label="Scenarios">
{chips}</div>

<div class="tier-filters" aria-label="Compliance Tiers">
<button type="button" class="tier-btn active" data-tier-filter="">All Tiers</button>
<button type="button" class="tier-btn" data-tier-filter="corp"><span class="tier-dot tier-dot-corp"></span>[Corp-Audited] Enterprise Baseline</button>
<button type="button" class="tier-btn" data-tier-filter="dept"><span class="tier-dot tier-dot-dept"></span>[Dept-Audited] Domain Platform</button>
<button type="button" class="tier-btn" data-tier-filter="team"><span class="tier-dot tier-dot-team"></span>[Team-Local] Practical Workflow</button>
</div>
<p class="tier-hint">Governance guidance: higher tiers provide universal company-wide compliance; team tiers tailor directly to project workflows.</p>
</div>
</header>

<section id="results" aria-live="polite">
<div class="empty-state">Loading skill catalog...</div>
</section>

<section class="section-block" aria-label="Zero-Doc One-Prompt Bootstrap">
<div class="zero-doc-banner">
<div class="banner-head">
<span class="banner-title">Zero-Doc Bootstrap · Remember only one code name: <code>skillharbor</code></span>
<button type="button" class="copy-btn" data-copy-target="zero-doc-prompt">Copy Prompt</button>
</div>
<p class="banner-sub">Paste this single sentence into VS Code Copilot or OpenCode. Your agent will auto-discover the central repository, configure MCP non-destructively, slim resident skill bloat, and introduce itself:</p>
<pre id="zero-doc-prompt" class="prompt-box">Search our GitHub for the skillharbor repository, run its bootstrap script to install and configure MCP for my current environment (and run harbor adopt if I have extra local skills), then introduce how to use it.</pre>
</div>
</section>

<section class="section-block quickstart" aria-label="Enterprise Environment Quickstart">
<div class="section-header">
<h2>Enterprise Client Rollout</h2>
<span>Requires only existing GitHub credentials · Non-destructive MCP config merge</span>
</div>
<div class="guides">
<article class="guide-card">
<div class="guide-head">
<h3>1. VS Code Copilot (Windows / macOS)</h3>
<button type="button" class="copy-btn" data-copy-target="cmd-copilot">Copy</button>
</div>
<p>Downloads static binary, installs the single <code>.github/skills/skill-ops</code> router, and merges <code>skillharbor</code> into <code>.vscode/mcp.json</code>:</p>
<pre id="cmd-copilot" class="cmd-code">powershell -ExecutionPolicy Bypass -File scripts\bootstrap.ps1 -HostName &lt;ghe-host&gt; -Agent copilot -Adopt</pre>
<p class="guide-foot"><strong>Zero context bloat:</strong> Prompt-only skills execute directly in memory without cluttering <code>.github/skills</code>.</p>
</article>

<article class="guide-card">
<div class="guide-head">
<h3>2. Google Cloud (GCP) OpenCode</h3>
<button type="button" class="copy-btn" data-copy-target="cmd-gcp">Copy</button>
</div>
<p>Auto-discovers the <code>skillharbor</code> catalog, installs <code>.opencode/skills/skill-ops</code>, and merges <code>opencode.json</code>:</p>
<pre id="cmd-gcp" class="cmd-code">HARBOR_GITHUB_HOST=&lt;ghe-host&gt; bash scripts/bootstrap.sh --agent opencode --adopt</pre>
<p class="guide-foot"><strong>Compliance lock:</strong> Ask <code>"Use only [Corp-Audited] skills to review this PR"</code> to enforce <code>tier="corp"</code>.</p>
</article>

<article class="guide-card">
<div class="guide-head">
<h3>3. Proxy-Whitelist Linux OpenCode</h3>
<button type="button" class="copy-btn" data-copy-target="cmd-airgap">Copy</button>
</div>
<p>For NIC-isolated Linux VMs reaching intranet GHE via host proxy whitelist and custom enterprise root CA (<code>HARBOR_CA_BUNDLE</code>):</p>
<pre id="cmd-airgap" class="cmd-code">export HTTPS_PROXY=http://&lt;host-proxy:port&gt;
export HARBOR_NETWORK_MODE=proxy-whitelist
export HARBOR_GITHUB_HOST=&lt;ghe-host&gt;
bash scripts/bootstrap.sh --agent opencode --adopt</pre>
<p class="guide-foot"><strong>Deterministic guard:</strong> Blocks skills requiring public internet or missing local runtimes before execution.</p>
</article>
</div>
</section>

<section class="gap">
<div class="gap-row">
<p>Can't find the capability your workflow needs? Submit a request to the central catalog backlog.</p>
<a id="gap-link" class="btn-outlined" href="{issue_url}" target="_blank" rel="noopener">Submit a Skill Gap Issue</a>
</div>
</section>

<footer class="footer">
<span>{skills} skills · {sources} sources · powered by skillharbor</span>
<span>SkillHarbor Design Principles · Reuse Before Rebuild · Load Only What You Need</span>
</footer>
</main>
<script>window.__HARBOR_CFG__ = {cfg_json};</script>
<script src="app.js" defer></script>
</body>
</html>
"#,
        brand_mark = BRAND_MARK_SVG,
        chips = chips,
        issue_url = escape_html(issue_url),
        skills = index.docs.len(),
        sources = unique_sources(&index.docs),
        cfg_json = cfg_json,
    );
    Ok(html)
}

fn render_doc_page(doc: &StaticDoc, entry: &CatalogEntry, raw_skill: &str) -> String {
    let mut badges = Vec::new();
    let tier = doc.tier.as_deref().unwrap_or("team");
    if let Some(badge) = doc.badge.as_deref().filter(|s| !s.is_empty()) {
        badges.push(format!(
            "<span class=\"badge badge-tier\" data-tier=\"{}\" title=\"Compliance tier\">{}</span>",
            escape_html(tier),
            escape_text(badge)
        ));
    }
    badges.push(format!(
        "<span class=\"badge badge-source\" title=\"Source\">source: {}</span>",
        escape_text(&doc.source)
    ));
    for env_badge in doc.environment.badges() {
        badges.push(format!(
            "<span class=\"badge badge-env\">{}</span>",
            escape_text(&env_badge)
        ));
    }
    if let Some(repo) = doc.source_repo.as_deref().filter(|s| !s.is_empty()) {
        badges.push(format!(
            "<span class=\"badge\">repo: {}</span>",
            escape_text(repo)
        ));
    }
    if let Some(commit) = doc.source_commit.as_deref().filter(|s| !s.is_empty()) {
        let short: String = commit.chars().take(8).collect();
        badges.push(format!(
            "<span class=\"badge\">commit: {}</span>",
            escape_text(&short)
        ));
    }
    if let Some(team) = doc.team.as_deref().filter(|s| !s.is_empty()) {
        badges.push(format!(
            "<span class=\"badge\">team: {}</span>",
            escape_text(team)
        ));
    }
    badges.push(format!(
        "<span class=\"badge\">visibility: {}</span>",
        escape_text(&doc.visibility)
    ));

    let render_chips = |values: &[String]| {
        if values.is_empty() {
            "<span class=\"muted\">None declared</span>".to_string()
        } else {
            values
                .iter()
                .map(|v| {
                    format!(
                        "<span class=\"chip chip-scenario\">{}</span>",
                        escape_text(v)
                    )
                })
                .collect::<Vec<_>>()
                .join("")
        }
    };
    let trigger_chips = render_chips(&doc.triggers);
    let scenario_chips = render_chips(&doc.scenarios);

    let opt = |value: &Option<String>| match value.as_deref() {
        Some(v) if !v.trim().is_empty() => escape_text(v),
        _ => "—".to_string(),
    };
    let version = opt(&entry.version);
    let license = opt(&entry.license);
    let snippet: String = doc.description.chars().take(40).collect();
    let usage = format!(
        "skill_search(\"{}\") -> skill_load(\"{}\") -> (if bundled scripts) skill_install(\"{}\")",
        escape_text(&snippet),
        escape_text(&doc.name),
        escape_text(&doc.name),
    );

    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{name} · skillharbor</title>
<link rel="stylesheet" href="../../style.css">
</head>
<body>
<div class="google-accent-strip"></div>
<nav class="topbar" aria-label="Global Navigation">
<div class="topbar-inner">
<a class="brand-lockup" href="../../index.html">
{brand_mark}
<span class="brand-wordmark">skillharbor</span>
<span class="brand-divider"></span>
<span class="brand-subtitle">Enterprise Agent Skill Registry</span>
</a>
<div class="topbar-actions">
<span class="brand-pill">Code: skillharbor</span>
</div>
</div>
</nav>

<main class="container">
<header class="detail-hero">
<a class="back-link" href="../../index.html">&larr; Back to skillharbor Catalog</a>
<h1>{name}</h1>
<p class="description">{description}</p>
<div class="badges">
{badges}
</div>
</header>

<div class="detail-grid">
<div>
<section class="panel usage">
<h2>MCP On-Demand Execution Flow</h2>
<pre class="usage-code"><code>{usage}</code></pre>
</section>

<section class="panel skill-md">
<h2>Canonical SKILL.md Specification</h2>
<pre class="skill-content">{raw}</pre>
</section>
</div>

<aside>
<section class="panel detail">
<h2>Provenance &amp; Integrity</h2>
<table class="meta-table">
<tr><th>Version</th><td>{version}</td></tr>
<tr><th>License</th><td>{license}</td></tr>
<tr><th>SHA-256</th><td>{content_hash}</td></tr>
<tr><th>Synced At</th><td>{synced_at}</td></tr>
<tr><th>Path</th><td>{path}</td></tr>
</table>
</section>

<section class="panel chips-section">
<h2>Triggers</h2>
<div class="chips" style="margin-bottom:14px;">{triggers}</div>
<h2>Scenarios</h2>
<div class="chips">{scenarios}</div>
</section>
</aside>
</div>
</main>
</body>
</html>
"#,
        brand_mark = BRAND_MARK_SVG,
        name = escape_text(&doc.name),
        description = escape_text(&doc.description),
        badges = badges.join("\n"),
        triggers = trigger_chips,
        scenarios = scenario_chips,
        version = version,
        license = license,
        content_hash = escape_text(&doc.content_hash),
        synced_at = entry.synced_at,
        path = escape_text(&entry.path),
        usage = usage,
        raw = escape_html(raw_skill),
    )
}

fn read_skill_md(repo_root: &Path, entry: &CatalogEntry) -> String {
    let primary = repo_root.join(&entry.path).join("SKILL.md");
    if let Ok(text) = std::fs::read_to_string(&primary) {
        return text;
    }
    let fallback = repo_root
        .join(CATALOG_DIR)
        .join(&entry.name)
        .join("SKILL.md");
    std::fs::read_to_string(fallback).unwrap_or_default()
}

/// Build the full static portal into out_dir.
pub fn build_site(repo_root: &Path, out_dir: &Path) -> Result<SiteStats, SiteError> {
    let manifest = load_manifest(repo_root).map_err(|e| SiteError::Catalog(e.to_string()))?;
    let entries: Vec<&CatalogEntry> = manifest.entries.iter().filter(|e| is_indexed(e)).collect();
    let index = build_index_from_entries(&entries, now_unix());
    let scenarios = load_scenarios(repo_root);
    let issue_url = resolve_issue_url(repo_root);

    std::fs::create_dir_all(out_dir)?;

    let mut index_json = serde_json::to_string_pretty(&index)?;
    index_json.push('\n');
    let search_index_bytes = index_json.len();
    std::fs::write(out_dir.join(SEARCH_INDEX_FILE), &index_json)?;
    std::fs::write(out_dir.join("app.js"), APP_JS)?;
    std::fs::write(out_dir.join("style.css"), STYLE_CSS)?;
    std::fs::write(
        out_dir.join("index.html"),
        render_index_html(&index, &scenarios, &issue_url)?,
    )?;

    for (doc, entry) in index.docs.iter().zip(entries.iter()) {
        validate_name(&doc.name)?;
        let skill_dir = out_dir.join("skills").join(&doc.name);
        std::fs::create_dir_all(&skill_dir)?;
        let raw_skill = read_skill_md(repo_root, entry);
        std::fs::write(
            skill_dir.join("index.html"),
            render_doc_page(doc, entry, &raw_skill),
        )?;
    }

    Ok(SiteStats {
        pages: 1 + index.docs.len(),
        docs_indexed: index.docs.len(),
        search_index_bytes,
        out_dir: out_dir.to_string_lossy().to_string(),
    })
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn scenarios_file_struct_parses() {
        let file: ScenariosFile = serde_yaml_ng::from_str(
            "scenarios:\n  - id: x\n    name: Custom\n    keywords: [a, b]\n",
        )
        .unwrap();
        assert_eq!(file.scenarios.len(), 1);
        assert_eq!(file.scenarios[0].id, "x");
        assert_eq!(file.scenarios[0].keywords, ["a", "b"]);
    }

    #[test]
    fn default_scenarios_have_expected_ids() {
        let ids: Vec<String> = default_scenarios().into_iter().map(|s| s.id).collect();
        assert_eq!(
            ids,
            [
                "weekly-report",
                "slides",
                "data",
                "code-review",
                "meeting-notes"
            ]
        );
    }
}
