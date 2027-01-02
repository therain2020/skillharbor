//! Pure-static GitHub Pages portal builder for skillharbor (Google Material 3 / Cloud design).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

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
const DEFAULT_BOOTSTRAP_HOST: &str = "<ghe-host>";
const DEFAULT_BOOTSTRAP_REPO: &str = "<org>/skillharbor";

const ZERO_DOC_PROMPT_EN: &str = "Search our GitHub for the skillharbor repository, run its bootstrap script to install and configure MCP for my current environment (and run harbor adopt if I have extra local skills), then introduce how to use it.";
const ZERO_DOC_PROMPT_ZH: &str = "请到内网 GitHub 检索 skillharbor 仓库，运行其中的 bootstrap 脚本为当前环境完成安装与 MCP 配置（若有冗余本地技能请一并执行 harbor adopt 收编），完成后主动向我介绍使用方法。";

const BRAND_MARK_SVG: &str = r##"<svg class="brand-mark" viewBox="0 0 28 28" fill="none" xmlns="http://www.w3.org/2000/svg" aria-hidden="true"><rect x="2" y="2" width="11" height="11" rx="3.5" fill="#4285F4"/><rect x="15" y="2" width="11" height="11" rx="3.5" fill="#34A853"/><rect x="2" y="15" width="11" height="11" rx="3.5" fill="#FBBC04"/><rect x="15" y="15" width="11" height="11" rx="3.5" fill="#EA4335"/></svg>"##;

type DefaultScenarioDef = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
);

const DEFAULT_SCENARIOS: &[DefaultScenarioDef] = &[
    (
        "weekly-report",
        "Docs & Reports",
        "写周报与文档",
        "Draft status reports, technical specs, and Word/PDF documents",
        "撰写周报、技术规格文档及 Word/PDF 材料",
        &[
            "周报",
            "写周报",
            "文档",
            "weekly",
            "report",
            "doc",
            "docx",
            "pdf",
            "summary",
        ],
    ),
    (
        "slides",
        "Slides & Design",
        "做 PPT 与设计",
        "Build slide decks, UI layouts, and frontend interfaces",
        "制作演示文稿、PPT 排版与前端界面设计",
        &[
            "幻灯片",
            "演示",
            "设计",
            "前端",
            "ppt",
            "pptx",
            "slides",
            "presentation",
            "design",
            "frontend",
        ],
    ),
    (
        "data",
        "Data & Spreadsheets",
        "查数据与表格",
        "Analyze metrics, audit SQL queries, and process spreadsheets",
        "分析业务指标、审查 SQL 查询与处理电子表格",
        &[
            "数据",
            "表格",
            "报表",
            "指标",
            "data",
            "sql",
            "xlsx",
            "spreadsheet",
            "analytics",
            "metrics",
        ],
    ),
    (
        "code-review",
        "Code Review & Debug",
        "代码评审与排障",
        "Audit security baselines, systematically debug, and enforce TDD",
        "执行安全基线审查、系统化排障定位与 TDD 测试",
        &[
            "代码评审",
            "排障",
            "调试",
            "安全",
            "测试",
            "review",
            "debug",
            "debugging",
            "test",
            "tdd",
            "security",
            "react",
        ],
    ),
    (
        "meeting-notes",
        "Planning & MCP",
        "会议纪要与方案",
        "Structure engineering plans, meeting notes, and MCP servers",
        "整理会议纪要、架构方案规划与 MCP 服务搭建",
        &[
            "会议",
            "纪要",
            "方案",
            "规划",
            "工作流",
            "plan",
            "notes",
            "minutes",
            "mcp",
            "brainstorming",
            "workflow",
        ],
    ),
];

const DOC_PAGE_I18N_SCRIPT: &str = r#"<script>
(function () {
  'use strict';
  var LANG_KEY = 'skillharbor_lang';
  var DICT = {
    en: {
      brand_subtitle: 'Enterprise Agent Skill Registry',
      code_pill: 'Code: skillharbor',
      back_catalog: '\u2190 Back to skillharbor Catalog',
      detail_usage_title: 'MCP On-Demand Execution Flow',
      detail_spec_title: 'Canonical SKILL.md Specification',
      detail_provenance_title: 'Provenance & Integrity',
      detail_triggers_title: 'Triggers',
      detail_scenarios_title: 'Scenarios',
      meta_version: 'Version',
      meta_license: 'License',
      meta_sha256: 'SHA-256',
      meta_synced_at: 'Synced At',
      meta_path: 'Path',
      none_declared: 'None declared',
      lang_toggle_label: 'Switch language to Chinese'
    },
    zh: {
      brand_subtitle: '企业 Agent 技能中心',
      code_pill: '代号: skillharbor',
      back_catalog: '\u2190 返回 skillharbor 目录',
      detail_usage_title: 'MCP 按需执行流程',
      detail_spec_title: '标准 SKILL.md 规范正文',
      detail_provenance_title: '来源溯源与完整性校验',
      detail_triggers_title: '触发词',
      detail_scenarios_title: '适用场景',
      meta_version: '版本',
      meta_license: '许可证',
      meta_sha256: 'SHA-256',
      meta_synced_at: '同步时间',
      meta_path: '仓库路径',
      none_declared: '未声明',
      lang_toggle_label: '切换为英文'
    }
  };
  var currentLang = 'en';
  function detectLang() {
    try {
      var saved = window.localStorage.getItem(LANG_KEY);
      if (saved === 'zh' || saved === 'en') { return saved; }
    } catch (e) {}
    var nav = (navigator.language || '').toLowerCase();
    return nav.indexOf('zh') === 0 ? 'zh' : 'en';
  }
  function applyLang(lang) {
    currentLang = lang === 'zh' ? 'zh' : 'en';
    var dict = DICT[currentLang];
    document.documentElement.lang = currentLang === 'zh' ? 'zh-CN' : 'en';
    var nodes = document.querySelectorAll('[data-i18n]');
    for (var i = 0; i < nodes.length; i++) {
      var key = nodes[i].getAttribute('data-i18n');
      if (key && Object.prototype.hasOwnProperty.call(dict, key)) {
        nodes[i].textContent = dict[key];
      }
    }
    var toggle = document.getElementById('lang-toggle');
    if (toggle) {
      toggle.setAttribute('aria-label', dict.lang_toggle_label);
      toggle.setAttribute('title', dict.lang_toggle_label);
      var opts = toggle.querySelectorAll('[data-lang-opt]');
      for (var j = 0; j < opts.length; j++) {
        opts[j].classList.toggle('active', opts[j].getAttribute('data-lang-opt') === currentLang);
      }
    }
  }
  var toggleBtn = document.getElementById('lang-toggle');
  if (toggleBtn) {
    toggleBtn.addEventListener('click', function () {
      var next = currentLang === 'zh' ? 'en' : 'zh';
      try { window.localStorage.setItem(LANG_KEY, next); } catch (e) {}
      applyLang(next);
    });
  }
  applyLang(detectLang());
})();
</script>"#;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Scenario {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name_zh: Option<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description_zh: Option<String>,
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

#[derive(Debug, Clone)]
struct RepoTarget {
    issue_url: String,
    bootstrap_host: String,
    bootstrap_repo: String,
}

fn default_scenario_zh(id: &str) -> Option<(&'static str, &'static str)> {
    DEFAULT_SCENARIOS
        .iter()
        .find(|(default_id, _, _, _, _, _)| *default_id == id)
        .map(|(_, _, name_zh, _, desc_zh, _)| (*name_zh, *desc_zh))
}

fn default_scenarios() -> Vec<Scenario> {
    DEFAULT_SCENARIOS
        .iter()
        .map(
            |(id, name, name_zh, description, desc_zh, keywords)| Scenario {
                id: (*id).to_string(),
                name: (*name).to_string(),
                name_zh: Some((*name_zh).to_string()),
                keywords: keywords.iter().map(|k| (*k).to_string()).collect(),
                description: Some((*description).to_string()),
                description_zh: Some((*desc_zh).to_string()),
            },
        )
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
    let name_raw = get("name")
        .or_else(|| get("title"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    let name_zh_parsed = get("name_zh")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let id = get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    let description = get("description")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let description_zh_parsed = get("description_zh")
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
    if name_raw.is_empty() && name_zh_parsed.is_none() && keywords.is_empty() && id.is_empty() {
        return None;
    }
    let name = if !name_raw.is_empty() {
        name_raw.to_string()
    } else if let Some(ref zh) = name_zh_parsed {
        zh.clone()
    } else {
        id.to_string()
    };
    let id = if id.is_empty() {
        derive_id(&name, &keywords, index)
    } else {
        id.to_string()
    };
    let fallback_zh = default_scenario_zh(&id);
    let name_zh = name_zh_parsed.or_else(|| fallback_zh.map(|(n, _)| n.to_string()));
    let description_zh = description_zh_parsed.or_else(|| fallback_zh.map(|(_, d)| d.to_string()));
    Some(Scenario {
        id,
        name,
        name_zh,
        keywords,
        description,
        description_zh,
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

fn normalize_host_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    let without_slash = without_scheme.trim_end_matches('/');
    let host = without_slash
        .strip_suffix("/api/v3")
        .unwrap_or(without_slash)
        .trim_end_matches('/');
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

fn resolve_git_config_path(repo_root: &Path) -> Option<PathBuf> {
    let dot_git = repo_root.join(".git");
    if dot_git.is_dir() {
        let cfg = dot_git.join("config");
        return cfg.is_file().then_some(cfg);
    }
    if dot_git.is_file() {
        let text = std::fs::read_to_string(&dot_git).ok()?;
        let gitdir_raw = text
            .lines()
            .find_map(|line| line.trim().strip_prefix("gitdir:"))?
            .trim();
        let gitdir_path = Path::new(gitdir_raw);
        let gitdir = if gitdir_path.is_absolute() {
            gitdir_path.to_path_buf()
        } else {
            repo_root.join(gitdir_path)
        };
        let commondir_file = gitdir.join("commondir");
        if commondir_file.is_file() {
            if let Ok(common_raw) = std::fs::read_to_string(&commondir_file) {
                let common_trimmed = common_raw.trim();
                if !common_trimmed.is_empty() {
                    let common_path = Path::new(common_trimmed);
                    let common_dir = if common_path.is_absolute() {
                        common_path.to_path_buf()
                    } else {
                        gitdir.join(common_path)
                    };
                    let cfg = common_dir.join("config");
                    if cfg.is_file() {
                        return Some(cfg);
                    }
                }
            }
        }
        let cfg = gitdir.join("config");
        return cfg.is_file().then_some(cfg);
    }
    None
}

fn parse_remote_url(raw_url: &str) -> Option<(Option<String>, String)> {
    let trimmed = raw_url.trim().trim_matches('"');
    let url = trimmed.strip_suffix(".git").unwrap_or(trimmed);
    if let Some(after_scheme) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .or_else(|| url.strip_prefix("ssh://"))
    {
        let mut segs = after_scheme.split('/').filter(|s| !s.is_empty());
        let authority = segs.next()?;
        let host_part = authority
            .rsplit_once('@')
            .map(|(_, h)| h)
            .unwrap_or(authority);
        let host = if url.starts_with("ssh://") {
            host_part
                .split_once(':')
                .map(|(h, _)| h)
                .unwrap_or(host_part)
        } else {
            host_part
        };
        let owner = segs.next()?;
        let repo = segs.next()?;
        if host.is_empty() {
            return None;
        }
        return Some((Some(host.to_string()), format!("{owner}/{repo}")));
    }
    if let Some((_, after_at)) = url.split_once('@') {
        if let Some((host, path)) = after_at.split_once(':') {
            let clean = path.trim_matches('/');
            let mut segs = clean.split('/').filter(|s| !s.is_empty());
            let owner = segs.next()?;
            let repo = segs.next()?;
            if segs.next().is_none() && !host.is_empty() {
                return Some((Some(host.to_string()), format!("{owner}/{repo}")));
            }
        }
    }
    None
}

fn parse_git_remote_repo(repo_root: &Path) -> Option<(Option<String>, String)> {
    let git_cfg = resolve_git_config_path(repo_root)?;
    let text = std::fs::read_to_string(git_cfg).ok()?;
    let mut in_remote = false;
    let mut is_origin = false;
    let mut first_remote: Option<(Option<String>, String)> = None;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            let header = &line[1..line.len() - 1];
            if let Some(rest) = header.trim().strip_prefix("remote ") {
                in_remote = true;
                let remote_name = rest.trim().trim_matches('"');
                is_origin = remote_name == "origin";
            } else {
                in_remote = false;
                is_origin = false;
            }
            continue;
        }
        if !in_remote {
            continue;
        }
        let Some(rest) = line.strip_prefix("url") else {
            continue;
        };
        let Some(eq_rest) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        if let Some(parsed) = parse_remote_url(eq_rest) {
            if is_origin {
                return Some(parsed);
            }
            if first_remote.is_none() {
                first_remote = Some(parsed);
            }
        }
    }
    first_remote
}

fn resolve_repo_target(repo_root: &Path) -> RepoTarget {
    let mut site_host: Option<String> = None;
    let mut site_repo: Option<String> = None;
    let path = repo_root.join(SITE_CONFIG_FILE);
    if let Ok(text) = std::fs::read_to_string(&path) {
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(text) {
            site_host = value
                .get("github_host")
                .and_then(|v| v.as_str())
                .and_then(normalize_host_name);
            site_repo = value
                .get("repo")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .map(|s| s.trim_matches('/'))
                .map(|s| s.strip_suffix(".git").unwrap_or(s))
                .map(|s| s.trim_matches('/'))
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }
    }

    let (git_host, git_repo) = match parse_git_remote_repo(repo_root) {
        Some((h, r)) => (h.and_then(|v| normalize_host_name(&v)), Some(r)),
        None => (None, None),
    };

    let host_opt = site_host.or(git_host);
    if let Some(repo) = site_repo.or(git_repo) {
        let web_base = skillharbor_core::github::github_web_base(host_opt.as_deref());
        let bootstrap_host =
            normalize_host_name(&web_base).unwrap_or_else(|| DEFAULT_BOOTSTRAP_HOST.to_string());
        return RepoTarget {
            issue_url: format!("{web_base}/{repo}/issues/new?template=skill-gap.yml"),
            bootstrap_host,
            bootstrap_repo: repo,
        };
    }

    RepoTarget {
        issue_url: DEFAULT_ISSUE_URL.to_string(),
        bootstrap_host: host_opt.unwrap_or_else(|| DEFAULT_BOOTSTRAP_HOST.to_string()),
        bootstrap_repo: DEFAULT_BOOTSTRAP_REPO.to_string(),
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

fn format_unix_utc(secs: u64) -> String {
    if secs == 0 {
        return "—".to_string();
    }
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;

    // Howard Hinnant's civil-from-days algorithm (days since 1970-01-01).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{year:04}-{m:02}-{d:02} {hour:02}:{minute:02} UTC")
}

fn truncate_word_boundary(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if max_chars == 0 {
        return String::new();
    }
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }

    let mut cut: String = trimmed.chars().take(max_chars).collect();
    let next_is_ws = trimmed
        .chars()
        .nth(max_chars)
        .is_some_and(char::is_whitespace);
    if !next_is_ws {
        let half = max_chars / 2;
        let mut last_ws: Option<(usize, usize)> = None;
        for (char_idx, (byte_idx, ch)) in cut.char_indices().enumerate() {
            if ch.is_whitespace() {
                last_ws = Some((char_idx, byte_idx));
            }
        }
        if let Some((ws_idx, byte_idx)) = last_ws {
            if ws_idx >= half {
                cut.truncate(byte_idx);
            }
        }
    }

    let cleaned = cut.trim_end_matches(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                ',' | '.'
                    | ';'
                    | ':'
                    | '-'
                    | '—'
                    | '–'
                    | '/'
                    | '('
                    | '['
                    | '，'
                    | '。'
                    | '；'
                    | '：'
                    | '、'
                    | '（'
            )
    });
    format!("{cleaned}...")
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
    target: &RepoTarget,
) -> Result<String, SiteError> {
    let mut chips = String::new();
    for scenario in scenarios {
        let name_zh = scenario.name_zh.as_deref().unwrap_or(&scenario.name);
        let desc_en = scenario.description.as_deref().unwrap_or("");
        let desc_zh = scenario.description_zh.as_deref().unwrap_or(desc_en);
        chips.push_str(&format!(
            "<button type=\"button\" class=\"chip\" data-scenario=\"{}\" data-keywords=\"{}\" data-name-en=\"{}\" data-name-zh=\"{}\" data-desc-en=\"{}\" data-desc-zh=\"{}\" title=\"{}\">{}</button>\n",
            escape_html(&scenario.id),
            escape_html(&scenario.keywords.join(" ")),
            escape_html(&scenario.name),
            escape_html(name_zh),
            escape_html(desc_en),
            escape_html(desc_zh),
            escape_html(desc_en),
            escape_text(&scenario.name),
        ));
    }

    let host = &target.bootstrap_host;
    let repo = &target.bootstrap_repo;
    let cmd_copilot = format!(
        "$curlArgs = @(); if ($env:HARBOR_CA_BUNDLE) {{ $curlArgs += @('--cacert', \"$env:HARBOR_CA_BUNDLE\") }}; if ($env:GITHUB_TOKEN) {{ $curlArgs += @('-H', \"Authorization: Bearer $env:GITHUB_TOKEN\") }}; curl.exe -fsSL @curlArgs \"https://{host}/{repo}/raw/main/scripts/bootstrap.ps1\" -o \"$env:TEMP\\skillharbor-bootstrap.ps1\"; if ($LASTEXITCODE -eq 0) {{ powershell -ExecutionPolicy Bypass -File \"$env:TEMP\\skillharbor-bootstrap.ps1\" -HostName \"{host}\" -Repo \"{repo}\" -Agent copilot -Adopt }}"
    );
    let cmd_gcp = format!(
        "curl -fsSL ${{HARBOR_CA_BUNDLE:+--cacert \"$HARBOR_CA_BUNDLE\"}} ${{GITHUB_TOKEN:+-H \"Authorization: Bearer $GITHUB_TOKEN\"}} \"https://{host}/{repo}/raw/main/scripts/bootstrap.sh\" | HARBOR_GITHUB_HOST=\"{host}\" bash -s -- --repo \"{repo}\" --agent opencode --adopt"
    );
    let cmd_airgap = format!(
        "export HTTPS_PROXY=\"http://<host-proxy:port>\"\nexport HARBOR_NETWORK_MODE=proxy-whitelist\nexport HARBOR_GITHUB_HOST=\"{host}\"\nexport HARBOR_CA_BUNDLE=\"/etc/ssl/certs/corp-root-ca.pem\"\ncurl -fsSL ${{HARBOR_CA_BUNDLE:+--cacert \"$HARBOR_CA_BUNDLE\"}} ${{GITHUB_TOKEN:+-H \"Authorization: Bearer $GITHUB_TOKEN\"}} \"https://{host}/{repo}/raw/main/scripts/bootstrap.sh\" | bash -s -- --repo \"{repo}\" --agent opencode --adopt"
    );

    let skills = index.docs.len();
    let sources = unique_sources(&index.docs);
    let cfg = serde_json::json!({
        "issue_url": target.issue_url,
        "scenarios": scenarios,
        "inline_index": index,
        "stats": {
            "skills": skills,
            "sources": sources,
        },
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
<span class="brand-subtitle" data-i18n="brand_subtitle">Enterprise Agent Skill Registry</span>
</div>
<div class="topbar-actions">
<span class="brand-pill" data-i18n="code_pill">Code: skillharbor</span>
<span id="stat-pill" class="stat-pill" data-skills="{skills}" data-sources="{sources}">{skills} skills · {sources} sources</span>
<button type="button" id="lang-toggle" class="lang-btn" aria-label="Switch language (Chinese / English)" title="Switch language"><span class="lang-opt" data-lang-opt="zh">中文</span><span class="lang-sep"> / </span><span class="lang-opt active" data-lang-opt="en">EN</span></button>
<a id="gap-link-top" class="btn-outlined" data-i18n="request_skill" href="{issue_url}" target="_blank" rel="noopener">Request a Skill</a>
</div>
</div>
</nav>

<main class="container">
<header class="hero">
<h1 data-i18n="hero_title">Discover vetted Agent Skills across your enterprise</h1>
<p class="tagline" data-i18n="hero_tagline">Zero new infrastructure. One GitHub repository aggregates audited skills across compliance tiers and routes them to VS Code Copilot and OpenCode within a hard 300-token metadata budget.</p>

<div class="search-box">
<svg class="search-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><circle cx="11" cy="11" r="7"/><path d="M20 20l-3.5-3.5" stroke-linecap="round"/></svg>
<input id="search" type="search" placeholder="What do you want your coding agent to do? (e.g., PPT, PDF, React, TDD)" data-i18n-placeholder="search_placeholder" autocomplete="off" aria-label="Search skills" data-i18n-aria-label="search_aria">
<span class="search-kbd">/</span>
</div>

<div class="filter-controls">
<div class="scenarios" aria-label="Scenarios">
{chips}</div>

<div class="tier-filters" aria-label="Compliance Tiers">
<button type="button" class="tier-btn active" data-tier-filter="" data-i18n="tier_all">All Tiers</button>
<button type="button" class="tier-btn" data-tier-filter="corp"><span class="tier-dot tier-dot-corp"></span><span data-i18n="tier_corp">[Corp-Audited] Enterprise Baseline</span></button>
<button type="button" class="tier-btn" data-tier-filter="dept"><span class="tier-dot tier-dot-dept"></span><span data-i18n="tier_dept">[Dept-Audited] Domain Platform</span></button>
<button type="button" class="tier-btn" data-tier-filter="team"><span class="tier-dot tier-dot-team"></span><span data-i18n="tier_team">[Team-Local] Practical Workflow</span></button>
</div>
<p class="tier-hint" data-i18n="tier_hint">Governance guidance: higher tiers provide universal company-wide compliance; team tiers tailor directly to project workflows.</p>
</div>
</header>

<section id="results" aria-live="polite">
<div class="empty-state" data-i18n="loading_catalog">Loading skill catalog...</div>
</section>

<section class="section-block" aria-label="Zero-Doc One-Prompt Bootstrap">
<div class="zero-doc-banner">
<div class="banner-head">
<span class="banner-title" data-i18n-html="zero_doc_title">Zero-Doc Bootstrap · Remember only one code name: <code>skillharbor</code></span>
<button type="button" class="copy-btn" data-copy-target="zero-doc-prompt" data-i18n="copy_prompt">Copy Prompt</button>
</div>
<p class="banner-sub" data-i18n="zero_doc_sub">Paste this single sentence into VS Code Copilot or OpenCode. Your agent will auto-discover the central repository, configure MCP non-destructively, slim resident skill bloat, and introduce itself:</p>
<pre id="zero-doc-prompt" class="prompt-box" data-prompt-en="{prompt_en_attr}" data-prompt-zh="{prompt_zh_attr}">{prompt_en_text}</pre>
</div>
</section>

<section class="section-block quickstart" aria-label="Enterprise Environment Quickstart">
<div class="section-header">
<h2 data-i18n="quickstart_title">Enterprise Client Rollout</h2>
<span data-i18n="quickstart_sub">One-line remote bootstrap · No git clone needed · Non-destructive MCP config merge</span>
</div>
<div class="guides">
<article class="guide-card">
<div class="guide-head">
<h3 data-i18n="guide1_title">1. VS Code Copilot (Windows / macOS)</h3>
<button type="button" class="copy-btn" data-copy-target="cmd-copilot" data-i18n="copy_cmd">Copy</button>
</div>
<p data-i18n-html="guide1_desc">Fetches <code>bootstrap.ps1</code> directly without cloning, installs the single <code>.github/skills/skill-ops</code> router, and merges <code>skillharbor</code> into <code>.vscode/mcp.json</code>:</p>
<pre id="cmd-copilot" class="cmd-code">{cmd_copilot}</pre>
<p class="guide-foot" data-i18n-html="guide1_foot"><strong>Zero context bloat:</strong> Prompt-only skills execute directly in memory without cluttering <code>.github/skills</code>.</p>
</article>

<article class="guide-card">
<div class="guide-head">
<h3 data-i18n="guide2_title">2. Google Cloud (GCP) OpenCode</h3>
<button type="button" class="copy-btn" data-copy-target="cmd-gcp" data-i18n="copy_cmd">Copy</button>
</div>
<p data-i18n-html="guide2_desc">Streams <code>bootstrap.sh</code> directly without cloning, installs <code>.opencode/skills/skill-ops</code>, and merges <code>opencode.json</code>:</p>
<pre id="cmd-gcp" class="cmd-code">{cmd_gcp}</pre>
<p class="guide-foot" data-i18n-html="guide2_foot"><strong>Compliance lock:</strong> Ask <code>"Use only [Corp-Audited] skills to review this PR"</code> to enforce <code>tier="corp"</code>.</p>
</article>

<article class="guide-card">
<div class="guide-head">
<h3 data-i18n="guide3_title">3. Proxy-Whitelist Linux OpenCode</h3>
<button type="button" class="copy-btn" data-copy-target="cmd-airgap" data-i18n="copy_cmd">Copy</button>
</div>
<p data-i18n-html="guide3_desc">For NIC-isolated Linux VMs reaching intranet GHE via host proxy whitelist and custom enterprise root CA (<code>HARBOR_CA_BUNDLE</code>) without cloning:</p>
<pre id="cmd-airgap" class="cmd-code">{cmd_airgap}</pre>
<p class="guide-foot" data-i18n-html="guide3_foot"><strong>Deterministic guard:</strong> Blocks skills requiring public internet or missing local runtimes before execution.</p>
</article>
</div>
</section>

<section class="gap">
<div class="gap-row">
<p data-i18n="gap_prompt">Can't find the capability your workflow needs? Submit a request to the central catalog backlog.</p>
<a id="gap-link" class="btn-outlined" data-i18n="gap_cta" href="{issue_url}" target="_blank" rel="noopener">Submit a Skill Gap Issue</a>
</div>
</section>

<footer class="footer">
<span id="footer-stats" data-skills="{skills}" data-sources="{sources}">{skills} skills · {sources} sources · powered by skillharbor</span>
<span data-i18n="footer_principles">SkillHarbor Design Principles · Reuse Before Rebuild · Load Only What You Need</span>
</footer>
</main>
<script>window.__HARBOR_CFG__ = {cfg_json};</script>
<script src="app.js" defer></script>
</body>
</html>
"#,
        brand_mark = BRAND_MARK_SVG,
        chips = chips,
        issue_url = escape_html(&target.issue_url),
        skills = skills,
        sources = sources,
        prompt_en_attr = escape_html(ZERO_DOC_PROMPT_EN),
        prompt_zh_attr = escape_html(ZERO_DOC_PROMPT_ZH),
        prompt_en_text = escape_text(ZERO_DOC_PROMPT_EN),
        cmd_copilot = escape_text(&cmd_copilot),
        cmd_gcp = escape_text(&cmd_gcp),
        cmd_airgap = escape_text(&cmd_airgap),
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
            "<span class=\"muted\" data-i18n=\"none_declared\">None declared</span>".to_string()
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
    let snippet = truncate_word_boundary(&doc.description, 40);
    let synced_at_fmt = format_unix_utc(entry.synced_at);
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
<span class="brand-subtitle" data-i18n="brand_subtitle">Enterprise Agent Skill Registry</span>
</a>
<div class="topbar-actions">
<span class="brand-pill" data-i18n="code_pill">Code: skillharbor</span>
<button type="button" id="lang-toggle" class="lang-btn" aria-label="Switch language (Chinese / English)" title="Switch language"><span class="lang-opt" data-lang-opt="zh">中文</span><span class="lang-sep"> / </span><span class="lang-opt active" data-lang-opt="en">EN</span></button>
</div>
</div>
</nav>

<main class="container">
<header class="detail-hero">
<a class="back-link" data-i18n="back_catalog" href="../../index.html">&larr; Back to skillharbor Catalog</a>
<h1>{name}</h1>
<p class="description">{description}</p>
<div class="badges">
{badges}
</div>
</header>

<div class="detail-grid">
<div>
<section class="panel usage">
<h2 data-i18n="detail_usage_title">MCP On-Demand Execution Flow</h2>
<pre class="usage-code"><code>{usage}</code></pre>
</section>

<section class="panel skill-md">
<h2 data-i18n="detail_spec_title">Canonical SKILL.md Specification</h2>
<pre class="skill-content">{raw}</pre>
</section>
</div>

<aside>
<section class="panel detail">
<h2 data-i18n="detail_provenance_title">Provenance &amp; Integrity</h2>
<table class="meta-table">
<tr><th data-i18n="meta_version">Version</th><td>{version}</td></tr>
<tr><th data-i18n="meta_license">License</th><td>{license}</td></tr>
<tr><th data-i18n="meta_sha256">SHA-256</th><td>{content_hash}</td></tr>
<tr><th data-i18n="meta_synced_at">Synced At</th><td title="{synced_at_raw}">{synced_at_fmt}</td></tr>
<tr><th data-i18n="meta_path">Path</th><td>{path}</td></tr>
</table>
</section>

<section class="panel chips-section">
<h2 data-i18n="detail_triggers_title">Triggers</h2>
<div class="chips" style="margin-bottom:14px;">{triggers}</div>
<h2 data-i18n="detail_scenarios_title">Scenarios</h2>
<div class="chips">{scenarios}</div>
</section>
</aside>
</div>
</main>
{i18n_script}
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
        synced_at_raw = entry.synced_at,
        synced_at_fmt = escape_text(&synced_at_fmt),
        path = escape_text(&entry.path),
        usage = usage,
        raw = escape_html(raw_skill),
        i18n_script = DOC_PAGE_I18N_SCRIPT,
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
    let target = resolve_repo_target(repo_root);

    std::fs::create_dir_all(out_dir)?;

    let mut index_json = serde_json::to_string_pretty(&index)?;
    index_json.push('\n');
    let search_index_bytes = index_json.len();
    std::fs::write(out_dir.join(SEARCH_INDEX_FILE), &index_json)?;
    std::fs::write(out_dir.join("app.js"), APP_JS)?;
    std::fs::write(out_dir.join("style.css"), STYLE_CSS)?;
    std::fs::write(
        out_dir.join("index.html"),
        render_index_html(&index, &scenarios, &target)?,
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
        assert_eq!(file.scenarios[0].name_zh, None);
        assert_eq!(file.scenarios[0].description_zh, None);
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

    #[test]
    fn format_unix_utc_handles_zero_epoch_and_leap_days() {
        assert_eq!(format_unix_utc(0), "—");
        assert_eq!(format_unix_utc(1), "1970-01-01 00:00 UTC");
        assert_eq!(format_unix_utc(1_700_000_001), "2023-11-14 22:13 UTC");
        assert_eq!(format_unix_utc(951_825_600), "2000-02-29 12:00 UTC");
        assert_eq!(format_unix_utc(1_709_210_040), "2024-02-29 12:34 UTC");
    }

    #[test]
    fn truncate_word_boundary_preserves_words_and_short_text() {
        assert_eq!(
            truncate_word_boundary("  Create Microsoft Word documents  ", 40),
            "Create Microsoft Word documents"
        );
        assert_eq!(
            truncate_word_boundary("Turn meeting notes into a weekly report 写周报", 40),
            "Turn meeting notes into a weekly report..."
        );
        assert_eq!(
            truncate_word_boundary("Automate enterprise compliance audit reviews for teams", 40),
            "Automate enterprise compliance audit..."
        );
        assert_eq!(
            truncate_word_boundary("Automate enterprise compliance, audit: reviews", 40),
            "Automate enterprise compliance, audit..."
        );
        assert_eq!(
            truncate_word_boundary("Short superlongunbrokenidentifierthatpassesfortychars", 40),
            "Short superlongunbrokenidentifierthatpas..."
        );
    }
}
