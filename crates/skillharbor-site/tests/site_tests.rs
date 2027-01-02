use std::fs;
use std::path::Path;

use skillharbor_site::index::{StaticIndex, StaticStats};
use skillharbor_site::{
    build_site, build_static_index, load_scenarios, search_static, tokenize, write_static_artifacts,
};

fn write_file(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content.as_bytes()).unwrap();
}

fn make_repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let manifest = serde_json::json!({
        "schema": 1,
        "generated_at": 1_700_000_000u64,
        "entries": [
            {
                "name": "weekly-report-writer",
                "description": "Turn meeting notes into a weekly report 写周报",
                "version": "1.2.0",
                "license": "MIT",
                "triggers": ["周报", "weekly"],
                "scenarios": ["写周报"],
                "source": "team-a",
                "source_repo": "acme/skills-repo",
                "source_path": "skills/weekly-report-writer",
                "source_commit": "abcdef1234567890",
                "content_hash": "sha256:aaaa",
                "team": "data-team",
                "tier": "team",
                "visibility": "org",
                "path": "catalog/weekly-report-writer",
                "synced_at": 1_700_000_001u64,
                "deprecated": false
            },
            {
                "name": "docx",
                "description": "Create Microsoft Word documents",
                "triggers": ["docx", "word"],
                "scenarios": ["文档"],
                "source": "corp-compliance",
                "tier": "corp",
                "content_hash": "sha256:bbbb",
                "visibility": "org",
                "path": "catalog/docx",
                "synced_at": 1_700_000_002u64
            },
            {
                "name": "secret-skill",
                "description": "Restricted internal skill",
                "triggers": ["secret"],
                "scenarios": [],
                "source": "team-a",
                "content_hash": "sha256:cccc",
                "visibility": "restricted",
                "path": "catalog/secret-skill",
                "synced_at": 1_700_000_003u64
            },
            {
                "name": "old-skill",
                "description": "Deprecated old skill",
                "triggers": ["old"],
                "scenarios": [],
                "source": "team-a",
                "content_hash": "sha256:dddd",
                "visibility": "org",
                "path": "catalog/old-skill",
                "synced_at": 1_700_000_004u64,
                "deprecated": true
            }
        ]
    });
    write_file(
        &root.join("catalog/_index/manifest.json"),
        &serde_json::to_string_pretty(&manifest).unwrap(),
    );
    write_file(
        &root.join("catalog/weekly-report-writer/SKILL.md"),
        "# Weekly Report Writer\n\nTurns notes into weekly reports.",
    );
    write_file(
        &root.join("catalog/docx/SKILL.md"),
        "# docx\n\nMake Word files.\n<script>alert(1)</script>",
    );
    write_file(&root.join("catalog/secret-skill/SKILL.md"), "# secret\n");
    write_file(&root.join("catalog/old-skill/SKILL.md"), "# old\n");
    dir
}

#[test]
fn tokenize_ascii_cjk_and_punctuation() {
    let tokens = tokenize("Hello, World! 写周报 SQL a 12");
    for expected in ["hello", "world", "sql", "12"] {
        assert!(tokens.contains(&expected.to_string()), "missing {expected}");
    }
    assert!(!tokens.contains(&"a".to_string()));
    for expected in ["写", "周", "报", "写周", "周报"] {
        assert!(tokens.contains(&expected.to_string()), "missing {expected}");
    }
    assert!(!tokens.contains(&",".to_string()));
    assert!(!tokens.contains(&"!".to_string()));
    assert_eq!(tokenize("写周报"), vec!["写", "周", "报", "写周", "周报"]);
    assert_eq!(
        tokenize("Weekly Report 写周报"),
        tokenize("Weekly Report 写周报")
    );
    let empty: Vec<String> = tokenize("!@# $%^");
    assert!(empty.is_empty());
}

#[test]
fn build_static_index_filters_and_maps_terms() {
    let repo = make_repo();
    let index = build_static_index(repo.path()).unwrap();
    assert_eq!(index.version, 1);
    assert_eq!(index.k1, 1.2);
    assert_eq!(index.b, 0.75);
    assert_eq!(index.docs.len(), 2);
    assert_eq!(index.docs[0].name, "weekly-report-writer");
    assert_eq!(index.docs[0].badge.as_deref(), Some("[Team-Local]"));
    assert_eq!(index.docs[1].name, "docx");
    assert_eq!(index.docs[1].badge.as_deref(), Some("[Corp-Audited]"));
    assert_eq!(index.docs[0].path, "skills/weekly-report-writer/");
    assert!(index.docs.iter().all(|d| d.visibility != "restricted"));
    assert!(!index.docs.iter().any(|d| d.name == "old-skill"));
    assert_eq!(index.doc_len.len(), index.docs.len());
    assert!(index.doc_len.iter().all(|&len| len > 0));
    assert!(index.avg_dl > 0.0);

    let cjk = index.terms.get("周报").expect("周报 term present");
    assert!(cjk.iter().any(|&(doc_id, tf)| doc_id == 0 && tf > 0));
    let weekly = index.terms.get("weekly").expect("weekly term present");
    assert!(weekly.iter().any(|&(doc_id, _)| doc_id == 0));
    for postings in index.terms.values() {
        for &(doc_id, tf) in postings {
            assert!(doc_id < index.docs.len());
            assert!(tf > 0);
        }
    }
}

#[test]
fn search_static_ranks_and_respects_k() {
    let repo = make_repo();
    let index = build_static_index(repo.path()).unwrap();

    let cjk_hits = search_static(&index, "写周报", 10);
    assert!(!cjk_hits.is_empty());
    assert_eq!(cjk_hits[0].name, "weekly-report-writer");
    assert_eq!(cjk_hits[0].doc_id, 0);
    assert!(cjk_hits.iter().all(|h| h.score > 0.0));

    let word_hits = search_static(&index, "word document", 10);
    assert!(!word_hits.is_empty());
    assert_eq!(word_hits[0].name, "docx");
    assert_eq!(word_hits[0].doc_id, 1);
    assert_eq!(word_hits[0].source, "corp-compliance");
    assert!(word_hits.iter().all(|h| h.score > 0.0));

    assert!(search_static(&index, "", 10).is_empty());
    assert!(search_static(&index, "   ", 10).is_empty());
    assert!(search_static(&index, "zzzunknownzzz", 10).is_empty());
    assert!(search_static(&index, "weekly", 0).is_empty());
    assert_eq!(search_static(&index, "weekly", 1).len(), 1);
}

#[test]
fn write_static_artifacts_writes_index_and_stats() {
    let repo = make_repo();
    let written = write_static_artifacts(repo.path()).unwrap();
    assert_eq!(written.len(), 2);

    let index_path = repo.path().join("catalog/_index/search-index.json");
    let stats_path = repo.path().join("catalog/_index/stats.json");
    assert!(index_path.is_file());
    assert!(stats_path.is_file());

    let index: StaticIndex =
        serde_json::from_str(&fs::read_to_string(&index_path).unwrap()).unwrap();
    assert_eq!(index.docs.len(), 2);

    let stats: StaticStats =
        serde_json::from_str(&fs::read_to_string(&stats_path).unwrap()).unwrap();
    assert_eq!(stats.skills, 2);
    assert_eq!(stats.restricted_excluded, 1);
    assert_eq!(stats.deprecated_excluded, 1);
    assert!(stats.sources >= 1);
    assert!(stats.terms > 0);
}

#[test]
fn load_scenarios_defaults_and_custom() {
    let repo = make_repo();
    let defaults = load_scenarios(repo.path());
    assert_eq!(defaults.len(), 5);
    let ids: Vec<&str> = defaults.iter().map(|s| s.id.as_str()).collect();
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
    assert_eq!(defaults[0].name, "Docs & Reports");
    assert!(defaults[0].keywords.contains(&"weekly".to_string()));

    let custom = "\
scenarios:
  - id: custom-one
    name: Custom Scenario
    description: Test scenario
    keywords: [alpha, testing]
  - name: Auto ID Scenario
    keywords: [beta, gamma]
";
    write_file(&repo.path().join("scenarios.yaml"), custom);
    let parsed = load_scenarios(repo.path());
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].id, "custom-one");

    write_file(&repo.path().join("scenarios.yaml"), "scenarios: [unclosed");
    assert_eq!(load_scenarios(repo.path()).len(), 5);

    write_file(&repo.path().join("scenarios.yaml"), "");
    assert_eq!(load_scenarios(repo.path()).len(), 5);
}

#[test]
fn build_site_generates_portal_three_guides_tier_filters_and_doc_pages() {
    let repo = make_repo();
    let out = tempfile::tempdir().unwrap();
    let out_dir = out.path().join("site");
    let stats = build_site(repo.path(), &out_dir).unwrap();
    assert_eq!(stats.pages, 3);
    assert_eq!(stats.docs_indexed, 2);
    assert_eq!(stats.out_dir, out_dir.to_string_lossy());

    let index_html = fs::read_to_string(out_dir.join("index.html")).unwrap();
    assert!(index_html.contains("Docs &amp; Reports") || index_html.contains("Docs & Reports"));
    assert!(index_html.contains("__HARBOR_CFG__"));
    assert!(index_html.contains("id=\"search\""));
    assert!(index_html.contains("id=\"results\""));
    assert!(index_html.contains("id=\"gap-link\""));
    assert!(index_html.contains("What do you want your coding agent to do?"));
    assert!(index_html
        .contains("What do you want your coding agent to do? (e.g., PPT, PDF, React, TDD)"));
    assert!(index_html.contains("data-scenario=\"weekly-report\""));
    assert!(index_html.contains("2 skills · 2 sources"));
    assert!(index_html.contains("issues/new?template=skill-gap.yml"));
    assert!(index_html.contains("href=\"style.css\""));
    assert!(index_html.contains("src=\"app.js\""));
    // Verify unified English skillharbor branding, zero-doc prompt, tier filters, and 3 environment guides
    assert!(index_html.contains("Code: skillharbor"));
    assert!(index_html.contains("id=\"zero-doc-prompt\""));
    assert!(index_html.contains("data-tier-filter=\"corp\""));
    assert!(index_html.contains("data-tier-filter=\"dept\""));
    assert!(index_html.contains("data-tier-filter=\"team\""));
    assert!(index_html.contains("VS Code Copilot"));
    assert!(index_html.contains("Google Cloud (GCP) OpenCode"));
    assert!(index_html.contains("Proxy-Whitelist Linux OpenCode"));
    assert!(index_html.contains("HARBOR_NETWORK_MODE=proxy-whitelist"));
    assert!(!index_html.to_ascii_lowercase().contains("spark"));
    assert!(!index_html.contains("secret-skill"));
    assert!(!index_html.contains("old-skill"));

    let weekly_html =
        fs::read_to_string(out_dir.join("skills/weekly-report-writer/index.html")).unwrap();
    assert!(weekly_html.contains("weekly-report-writer"));
    assert!(weekly_html.contains("href=\"../../index.html\""));
    assert!(weekly_html.contains("href=\"../../style.css\""));
    assert!(weekly_html.contains("MCP On-Demand Execution Flow"));
    assert!(weekly_html.contains("skill_search(\"Turn meeting notes into a weekly report...\")"));
    assert!(weekly_html.contains("skill_load(\"weekly-report-writer\")"));
    assert!(weekly_html.contains("skill_install(\"weekly-report-writer\")"));
    assert!(weekly_html.contains("abcdef12"));
    assert!(weekly_html.contains("sha256:aaaa"));
    assert!(weekly_html.contains("<td title=\"1700000001\">2023-11-14 22:13 UTC</td>"));
    assert!(weekly_html.contains("data-team"));
    assert!(weekly_html.contains("1.2.0"));
    assert!(weekly_html.contains("catalog/weekly-report-writer"));

    let docx_html = fs::read_to_string(out_dir.join("skills/docx/index.html")).unwrap();
    assert!(docx_html.contains("docx"));
    assert!(docx_html.contains("skill_search(\"Create Microsoft Word documents\")"));
    assert!(docx_html.contains("<td title=\"1700000002\">2023-11-14 22:13 UTC</td>"));
    assert!(docx_html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!docx_html.contains("<script>alert"));
    assert!(!docx_html.contains("<script src="));
}

#[test]
fn build_site_uses_site_json_issue_url() {
    let repo = make_repo();
    write_file(&repo.path().join("site.json"), r#"{"repo": "acme/skills"}"#);
    let out = tempfile::tempdir().unwrap();
    let stats = build_site(repo.path(), out.path()).unwrap();
    assert_eq!(stats.pages, 3);
    let index_html = fs::read_to_string(out.path().join("index.html")).unwrap();
    assert!(index_html.contains("https://github.com/acme/skills/issues/new?template=skill-gap.yml"));
    assert!(index_html.contains("__HARBOR_CFG__"));
}

#[test]
fn build_site_handles_missing_skill_md_and_catalog_manifest() {
    let repo = make_repo();
    fs::remove_file(repo.path().join("catalog/docx/SKILL.md")).unwrap();
    let out = tempfile::tempdir().unwrap();
    let stats = build_site(repo.path(), out.path()).unwrap();
    assert_eq!(stats.docs_indexed, 2);
    let docx_html = fs::read_to_string(out.path().join("skills/docx/index.html")).unwrap();
    assert!(docx_html.contains("docx"));
}

#[test]
fn load_scenarios_bilingual_defaults_fallback_and_custom() {
    let repo = make_repo();
    let defaults = load_scenarios(repo.path());
    assert_eq!(defaults.len(), 5);
    let names_zh: Vec<&str> = defaults
        .iter()
        .map(|s| s.name_zh.as_deref().unwrap())
        .collect();
    assert_eq!(
        names_zh,
        [
            "写周报与文档",
            "做 PPT 与设计",
            "查数据与表格",
            "代码评审与排障",
            "会议纪要与方案"
        ]
    );
    assert!(defaults
        .iter()
        .all(|s| s.description_zh.as_deref().is_some_and(|d| !d.is_empty())));
    assert!(defaults[0].keywords.contains(&"周报".to_string()));
    assert!(defaults[0].keywords.contains(&"写周报".to_string()));
    assert!(defaults[0].keywords.contains(&"文档".to_string()));
    assert!(defaults[0].keywords.contains(&"weekly".to_string()));
    assert!(defaults[0].keywords.contains(&"docx".to_string()));

    let index = build_static_index(repo.path()).unwrap();
    let mixed_hits = search_static(&index, &defaults[0].keywords.join(" "), 10);
    let hit_names: Vec<&str> = mixed_hits.iter().map(|h| h.name.as_str()).collect();
    assert!(hit_names.contains(&"weekly-report-writer"));
    assert!(hit_names.contains(&"docx"));

    let legacy_and_custom = "\
scenarios:
  - id: weekly-report
    name: Docs & Reports
    keywords: [weekly, report]
  - id: slides
    name: Slides & Design
    keywords: [ppt, slides]
  - id: data
    name: Data & Spreadsheets
    keywords: [data, sql]
  - id: code-review
    name: Code Review & Debug
    keywords: [review, debug]
  - id: meeting-notes
    name: Planning & MCP
    keywords: [plan, notes]
  - id: custom-bi
    name: Custom BI
    name_zh: 自定义商业智能
    description: Custom BI dashboards
    description_zh: 定制化数据分析看板
    keywords: [bi, 看板]
";
    write_file(&repo.path().join("scenarios.yaml"), legacy_and_custom);
    let parsed = load_scenarios(repo.path());
    assert_eq!(parsed.len(), 6);
    assert_eq!(parsed[0].name_zh.as_deref(), Some("写周报与文档"));
    assert_eq!(parsed[1].name_zh.as_deref(), Some("做 PPT 与设计"));
    assert_eq!(parsed[2].name_zh.as_deref(), Some("查数据与表格"));
    assert_eq!(parsed[3].name_zh.as_deref(), Some("代码评审与排障"));
    assert_eq!(parsed[4].name_zh.as_deref(), Some("会议纪要与方案"));
    assert_eq!(parsed[5].name_zh.as_deref(), Some("自定义商业智能"));
    assert_eq!(
        parsed[5].description_zh.as_deref(),
        Some("定制化数据分析看板")
    );
}

#[test]
fn build_site_includes_bilingual_toggle_i18n_and_prompts() {
    let repo = make_repo();
    let out = tempfile::tempdir().unwrap();
    build_site(repo.path(), out.path()).unwrap();

    let index_html = fs::read_to_string(out.path().join("index.html")).unwrap();
    let app_js = fs::read_to_string(out.path().join("app.js")).unwrap();
    let style_css = fs::read_to_string(out.path().join("style.css")).unwrap();

    assert!(index_html.contains("id=\"lang-toggle\""));
    assert!(index_html.contains("中文"));
    assert!(index_html.contains(">EN<"));
    assert!(index_html.contains("data-i18n=\"brand_subtitle\""));
    assert!(index_html.contains("data-i18n=\"hero_title\""));
    assert!(index_html.contains("data-i18n-placeholder=\"search_placeholder\""));
    assert!(index_html.contains("data-i18n=\"tier_hint\""));
    assert!(index_html.contains("data-i18n=\"gap_prompt\""));
    assert!(index_html.contains("data-i18n=\"footer_principles\""));
    assert!(index_html.contains("data-name-en=\"Docs &amp; Reports\""));
    assert!(index_html.contains("data-name-zh=\"写周报与文档\""));
    assert!(
        index_html.contains("data-prompt-en=\"Search our GitHub for the skillharbor repository")
    );
    assert!(index_html.contains("data-prompt-zh=\"请到内网 GitHub 检索 skillharbor 仓库"));
    assert!(index_html.contains("id=\"stat-pill\""));
    assert!(index_html.contains("id=\"footer-stats\""));
    assert!(!index_html.to_ascii_lowercase().contains("spark"));

    assert!(app_js.contains("skillharbor_lang"));
    assert!(app_js.contains("navigator.language"));
    assert!(app_js.contains("企业 Agent 技能中心"));
    assert!(app_js.contains("本地离线预览"));
    assert!(!app_js.to_ascii_lowercase().contains("spark"));

    assert!(style_css.contains(".lang-btn"));
    assert!(!style_css.to_ascii_lowercase().contains("spark"));
}

#[test]
fn build_site_renders_clone_free_remote_bootstrap_commands() {
    // Unbound repo falls back to <ghe-host> and <org>/skillharbor placeholders
    let unbound = make_repo();
    let unbound_out = tempfile::tempdir().unwrap();
    build_site(unbound.path(), unbound_out.path()).unwrap();
    let unbound_html = fs::read_to_string(unbound_out.path().join("index.html")).unwrap();
    assert!(unbound_html.contains("$curlArgs = @();"));
    assert!(unbound_html.contains("if ($env:HARBOR_CA_BUNDLE)"));
    assert!(unbound_html.contains("'--cacert', \"$env:HARBOR_CA_BUNDLE\""));
    assert!(unbound_html.contains("if ($env:GITHUB_TOKEN)"));
    assert!(unbound_html.contains("'-H', \"Authorization: Bearer $env:GITHUB_TOKEN\""));
    assert!(unbound_html.contains("curl.exe -fsSL @curlArgs \"https://&lt;ghe-host&gt;/&lt;org&gt;/skillharbor/raw/main/scripts/bootstrap.ps1\""));
    assert!(unbound_html.contains("$env:TEMP\\skillharbor-bootstrap.ps1"));
    assert!(unbound_html.contains("powershell -ExecutionPolicy Bypass -File"));
    assert!(unbound_html.contains(
        "-HostName \"&lt;ghe-host&gt;\" -Repo \"&lt;org&gt;/skillharbor\" -Agent copilot -Adopt"
    ));
    assert!(unbound_html.contains("curl -fsSL ${HARBOR_CA_BUNDLE:+--cacert \"$HARBOR_CA_BUNDLE\"} ${GITHUB_TOKEN:+-H \"Authorization: Bearer $GITHUB_TOKEN\"} \"https://&lt;ghe-host&gt;/&lt;org&gt;/skillharbor/raw/main/scripts/bootstrap.sh\" | HARBOR_GITHUB_HOST=\"&lt;ghe-host&gt;\" bash -s -- --repo \"&lt;org&gt;/skillharbor\" --agent opencode --adopt"));
    assert!(unbound_html.contains("export HTTPS_PROXY="));
    assert!(unbound_html.contains("export HARBOR_NETWORK_MODE=proxy-whitelist"));
    assert!(unbound_html.contains("export HARBOR_GITHUB_HOST=\"&lt;ghe-host&gt;\""));
    assert!(unbound_html.contains("export HARBOR_CA_BUNDLE="));
    assert!(unbound_html.contains("curl -fsSL ${HARBOR_CA_BUNDLE:+--cacert \"$HARBOR_CA_BUNDLE\"} ${GITHUB_TOKEN:+-H \"Authorization: Bearer $GITHUB_TOKEN\"} \"https://&lt;ghe-host&gt;/&lt;org&gt;/skillharbor/raw/main/scripts/bootstrap.sh\" | bash -s -- --repo \"&lt;org&gt;/skillharbor\" --agent opencode --adopt"));

    // site.json with github_host + repo binds all three remote commands
    let site_bound = make_repo();
    write_file(
        &site_bound.path().join("site.json"),
        r#"{"github_host": "https://ghe.corp.example/", "repo": "platform/skillharbor"}"#,
    );
    let site_out = tempfile::tempdir().unwrap();
    build_site(site_bound.path(), site_out.path()).unwrap();
    let site_html = fs::read_to_string(site_out.path().join("index.html")).unwrap();
    assert!(site_html.contains(
        "https://ghe.corp.example/platform/skillharbor/issues/new?template=skill-gap.yml"
    ));
    assert!(site_html
        .contains("https://ghe.corp.example/platform/skillharbor/raw/main/scripts/bootstrap.ps1"));
    assert!(site_html
        .contains("https://ghe.corp.example/platform/skillharbor/raw/main/scripts/bootstrap.sh"));
    assert!(site_html.contains(
        "-HostName \"ghe.corp.example\" -Repo \"platform/skillharbor\" -Agent copilot -Adopt"
    ));
    assert!(site_html.contains("HARBOR_GITHUB_HOST=\"ghe.corp.example\" bash -s -- --repo \"platform/skillharbor\" --agent opencode --adopt"));
    assert!(site_html.contains("export HARBOR_GITHUB_HOST=\"ghe.corp.example\""));

    // .git/config fallback handles SSH remote and preserves repo names ending in g/i/t
    let git_bound = make_repo();
    write_file(
        &git_bound.path().join(".git/config"),
        "[remote \"origin\"]\n\turl = git@git.corp.local:eng/toolkit.git\n",
    );
    let git_out = tempfile::tempdir().unwrap();
    build_site(git_bound.path(), git_out.path()).unwrap();
    let git_html = fs::read_to_string(git_out.path().join("index.html")).unwrap();
    assert!(
        git_html.contains("https://git.corp.local/eng/toolkit/issues/new?template=skill-gap.yml")
    );
    assert!(git_html.contains("https://git.corp.local/eng/toolkit/raw/main/scripts/bootstrap.ps1"));
    assert!(git_html.contains("https://git.corp.local/eng/toolkit/raw/main/scripts/bootstrap.sh"));
    assert!(git_html
        .contains("-HostName \"git.corp.local\" -Repo \"eng/toolkit\" -Agent copilot -Adopt"));
}

#[test]
fn build_site_detail_page_bilingual_and_xss_escaping() {
    let repo = make_repo();
    write_file(
        &repo.path().join("site.json"),
        r#"{"github_host": "evil.example\"><script>alert(1)</script>", "repo": "acme/demo</pre><script>alert(2)</script>"}"#,
    );
    write_file(
        &repo.path().join("scenarios.yaml"),
        "\
scenarios:
  - id: xss
    name: \"Bad <img src=x onerror=alert(1)>\"
    name_zh: \"中文<script>alert(3)</script>\"
    description_zh: \"描述\\\"<script>alert(4)</script>\"
    keywords: [xss]
",
    );
    let out = tempfile::tempdir().unwrap();
    build_site(repo.path(), out.path()).unwrap();

    let index_html = fs::read_to_string(out.path().join("index.html")).unwrap();
    assert!(!index_html.contains("<script>alert("));
    assert!(!index_html.contains("</pre><script>"));
    assert!(!index_html.contains("<img src=x onerror="));
    assert!(index_html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(index_html.contains("&lt;script&gt;alert(3)&lt;/script&gt;"));
    assert!(index_html.contains("&lt;img src=x onerror=alert(1)&gt;"));

    let detail_html = fs::read_to_string(out.path().join("skills/docx/index.html")).unwrap();
    assert!(detail_html.contains("id=\"lang-toggle\""));
    assert!(detail_html.contains("skillharbor_lang"));
    assert!(detail_html.contains("navigator.language"));
    assert!(detail_html.contains("data-i18n=\"back_catalog\""));
    assert!(detail_html.contains("data-i18n=\"detail_usage_title\""));
    assert!(detail_html.contains("data-i18n=\"detail_provenance_title\""));
    assert!(detail_html.contains("data-i18n=\"meta_version\""));
    assert!(detail_html.contains("返回 skillharbor 目录"));
    assert!(detail_html.contains("来源溯源与完整性校验"));
    assert!(!detail_html.contains("<script src="));
    assert!(!detail_html.to_ascii_lowercase().contains("spark"));
}

#[test]
fn build_site_ux_polish_utc_word_boundary_and_js_parity() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let manifest = serde_json::json!({
        "schema": 1,
        "generated_at": 1_709_210_040u64,
        "entries": [
            {
                "name": "audit-helper",
                "description": "Automate enterprise compliance audit reviews for teams",
                "version": "2.0.0",
                "license": "Apache-2.0",
                "triggers": ["audit"],
                "scenarios": ["code-review"],
                "source": "corp-sec",
                "tier": "corp",
                "content_hash": "sha256:1111",
                "visibility": "org",
                "path": "catalog/audit-helper",
                "synced_at": 1_709_210_040u64
            },
            {
                "name": "unsynced-skill",
                "description": "Short local helper",
                "triggers": ["local"],
                "scenarios": [],
                "source": "local-adopted",
                "tier": "local",
                "content_hash": "sha256:2222",
                "visibility": "org",
                "path": "catalog/unsynced-skill",
                "synced_at": 0u64
            }
        ]
    });
    write_file(
        &root.join("catalog/_index/manifest.json"),
        &serde_json::to_string_pretty(&manifest).unwrap(),
    );
    write_file(&root.join("catalog/audit-helper/SKILL.md"), "# audit\n");
    write_file(&root.join("catalog/unsynced-skill/SKILL.md"), "# local\n");

    let out = tempfile::tempdir().unwrap();
    build_site(root, out.path()).unwrap();

    // Word-boundary snippet truncation + UTC-formatted Synced At with raw unix title
    let audit_html = fs::read_to_string(out.path().join("skills/audit-helper/index.html")).unwrap();
    assert!(audit_html.contains("skill_search(\"Automate enterprise compliance audit...\")"));
    assert!(!audit_html.contains("audit rev\""));
    assert!(audit_html.contains("<td title=\"1709210040\">2024-02-29 12:34 UTC</td>"));

    // Zero synced_at renders em-dash with raw title="0"
    let unsynced_html =
        fs::read_to_string(out.path().join("skills/unsynced-skill/index.html")).unwrap();
    assert!(unsynced_html.contains("<td title=\"0\">—</td>"));
    assert!(unsynced_html.contains("skill_search(\"Short local helper\")"));

    // Shortened EN search placeholder and 56px right padding to clear '/' keycap
    let index_html = fs::read_to_string(out.path().join("index.html")).unwrap();
    let app_js = fs::read_to_string(out.path().join("app.js")).unwrap();
    let style_css = fs::read_to_string(out.path().join("style.css")).unwrap();
    assert!(index_html
        .contains("What do you want your coding agent to do? (e.g., PPT, PDF, React, TDD)"));
    assert!(
        app_js.contains("What do you want your coding agent to do? (e.g., PPT, PDF, React, TDD)")
    );
    assert!(style_css.contains("padding: 0 56px 0 48px;"));

    // app.js tie-break parity: SCORE_TIE_EPSILON, primary-first isVariantDoc before tierRank, localeCompare, doc_id
    assert!(app_js.contains("var SCORE_TIE_EPSILON = 1e-9;"));
    assert!(app_js.contains("function isVariantDoc(doc)"));
    assert!(app_js.contains("function compareTiedDocs(da, db, idA, idB)"));
    let cmp_start = app_js.find("function compareTiedDocs").unwrap();
    let cmp_body = &app_js[cmp_start..cmp_start + 400];
    let variant_pos = cmp_body.find("isVariantDoc").unwrap();
    let tier_pos = cmp_body.find("tierRank").unwrap();
    let name_pos = cmp_body.find("localeCompare").unwrap();
    assert!(variant_pos < tier_pos && tier_pos < name_pos);
    assert!(app_js.contains("tVal === 'local' || tVal === 'adopted'"));
    assert!(app_js.contains("return 4;"));

    // Clear stale scenario chip highlight on manual input
    let input_listener_pos = app_js.find("input.addEventListener('input'").unwrap();
    let input_listener_body = &app_js[input_listener_pos..input_listener_pos + 220];
    assert!(input_listener_body.contains("chips[c].classList.remove('active')"));

    // Cross-lingual Chinese-to-English scenario fallback
    assert!(app_js.contains("function findScenarioFallbackQuery(query)"));
    assert!(app_js.contains("if (!hits.length && query.trim())"));
    assert!(app_js.contains("var fallbackQuery = findScenarioFallbackQuery(query);"));
}
