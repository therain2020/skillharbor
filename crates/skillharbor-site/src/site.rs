//! Pure-static GitHub Pages portal builder.

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use skillharbor_catalog::catalog::{load_manifest, CatalogEntry, CATALOG_DIR};
use skillharbor_core::now_unix;
use serde_yaml_ng::Value;

use crate::index::{
    build_index_from_entries, is_indexed, StaticDoc, StaticIndex, SEARCH_INDEX_FILE,
};
use crate::SiteError;

const APP_JS: &str = include_str!("../assets/app.js");
const STYLE_CSS: &str = include_str!("../assets/style.css");
const SCENARIOS_FILE: &str = "scenarios.yaml";
const SITE_CONFIG_FILE: &str = "site.json";
const DEFAULT_ISSUE_URL: &str = "issues/new?template=skill-gap.yml";

const DEFAULT_SCENARIOS: &[(&str, &str, &str, &[&str])] = &[
    (
        "weekly-report",
        "写周报",
        "汇总本周工作进展并生成周报",
        &["周报", "周总结", "weekly"],
    ),
    (
        "slides",
        "做PPT",
        "根据要点快速生成演示文稿",
        &["ppt", "幻灯片", "演示"],
    ),
    (
        "data",
        "查数据",
        "查询数据指标、生成 SQL 并分析结果",
        &["数据", "sql", "报表", "统计"],
    ),
    (
        "code-review",
        "代码评审",
        "评审代码改动并给出风险与改进建议",
        &["代码评审", "review", "pr"],
    ),
    (
        "meeting-notes",
        "会议纪要",
        "将会议记录整理为结构化纪要与待办",
        &["会议纪要", "会议记录", "纪要"],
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

fn resolve_issue_url(repo_root: &Path) -> String {
    let path = repo_root.join(SITE_CONFIG_FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return DEFAULT_ISSUE_URL.to_string();
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        return DEFAULT_ISSUE_URL.to_string();
    };
    let repo = value
        .get("repo")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .map(|s| s.trim_matches('/'))
        .filter(|s| !s.is_empty());
    match repo {
        Some(repo) => format!(
            "https://github.com/{repo}/issues/new?template=skill-gap.yml"
        ),
        None => DEFAULT_ISSUE_URL.to_string(),
    }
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
    });
    let cfg_json = escape_inline_json(&serde_json::to_string(&cfg)?);
    let html = format!(
        r#"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>skillharbor · 技能港</title>
<link rel="stylesheet" href="style.css">
</head>
<body>
<main class="container">
<header class="hero">
<h1>skillharbor · 技能港</h1>
<p class="tagline">按场景或关键词找到团队里已经验证过的 Agent Skill</p>
</header>
<section class="search-box">
<input id="search" type="search" placeholder="你想让 AI 做什么？" autocomplete="off" aria-label="搜索技能">
</section>
<section class="scenarios" aria-label="场景">
{chips}</section>
<section id="results" class="results" aria-live="polite">
<p class="muted">输入关键词搜索，或点击上方场景开始探索。</p>
</section>
<section class="gap">
<p>没找到合适的 skill？<a id="gap-link" href="{issue_url}">提交一个 skill 需求</a></p>
</section>
<footer class="footer">{skills} skills · {sources} sources</footer>
</main>
<script>window.__HARBOR_CFG__ = {cfg_json};</script>
<script src="app.js" defer></script>
</body>
</html>
"#,
        chips = chips,
        issue_url = escape_html(issue_url),
        skills = index.docs.len(),
        sources = unique_sources(&index.docs),
        cfg_json = cfg_json,
    );
    Ok(html)
}

fn render_doc_page(doc: &StaticDoc, entry: &CatalogEntry, raw_skill: &str) -> String {
    let mut badges = vec![format!(
        "<span class=\"badge badge-source\" title=\"source\">source: {}</span>",
        escape_text(&doc.source)
    )];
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
            "<span class=\"muted\">—</span>".to_string()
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
        "skill_search(\"{}\") → skill_load(\"{}\") → skill_install(\"{}\")",
        escape_text(&snippet),
        escape_text(&doc.name),
        escape_text(&doc.name),
    );

    format!(
        r#"<!doctype html>
<html lang="zh-CN">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{name} · skillharbor</title>
<link rel="stylesheet" href="../../style.css">
</head>
<body>
<main class="container">
<header class="detail-header">
<a class="back-link" href="../../index.html">← 返回技能港</a>
<h1>{name}</h1>
<p class="description">{description}</p>
<div class="badges">
{badges}
</div>
</header>
<section class="chips-section">
<h2>触发词</h2>
<div class="chips">{triggers}</div>
<h2>场景</h2>
<div class="chips">{scenarios}</div>
</section>
<section class="detail">
<h2>详情</h2>
<table class="meta-table">
<tr><th>version</th><td>{version}</td></tr>
<tr><th>license</th><td>{license}</td></tr>
<tr><th>content_hash</th><td>{content_hash}</td></tr>
<tr><th>synced_at</th><td>{synced_at}</td></tr>
<tr><th>path</th><td>{path}</td></tr>
</table>
</section>
<section class="usage">
<h2>怎么用</h2>
<pre class="usage-code"><code>{usage}</code></pre>
</section>
<section class="skill-md">
<h2>SKILL.md</h2>
<pre class="skill-content">{raw}</pre>
</section>
</main>
</body>
</html>
"#,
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
            "scenarios:\n  - id: x\n    name: 测试\n    keywords: [a, b]\n",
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
