use std::fs;
use std::path::Path;

use skillharbor_site::index::{StaticIndex, StaticStats};
use skillharbor_site::{
    build_site, build_static_index, load_scenarios, search_static, tokenize,
    write_static_artifacts,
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
                "source": "upstream",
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
    assert_eq!(index.docs[1].name, "docx");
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
    assert_eq!(word_hits[0].source, "upstream");
    assert!(word_hits.iter().all(|h| h.score > 0.0));

    assert!(search_static(&index, "", 10).is_empty());
    assert!(search_static(&index, "   ", 10).is_empty());
    assert!(search_static(&index, "zzzunknownzzz", 10).is_empty());
    assert!(search_static(&index, "weekly", 0).is_empty());
    assert_eq!(search_static(&index, "weekly", 1).len(), 1);

    let mut shared = index.clone();
    shared.terms.insert("shared".to_string(), vec![(0, 1), (1, 1)]);
    shared.doc_len = vec![2, 2];
    shared.avg_dl = 2.0;
    let one = search_static(&shared, "shared", 1);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].doc_id, 0);
    let all = search_static(&shared, "shared", 10);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].doc_id, 0);
    assert_eq!(all[1].doc_id, 1);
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

    let raw: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&stats_path).unwrap()).unwrap();
    assert_eq!(raw["skills"], 2);
    assert_eq!(raw["restricted_excluded"], 1);
    assert_eq!(raw["deprecated_excluded"], 1);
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
    assert_eq!(defaults[0].name, "写周报");
    assert!(defaults[0].keywords.contains(&"周报".to_string()));

    let custom = "\
scenarios:
  - id: custom-one
    name: 自定义场景
    description: 测试用场景
    keywords: [alpha, 测试]
  - name: 无ID场景
    keywords: [beta, gamma]
";
    write_file(&repo.path().join("scenarios.yaml"), custom);
    let parsed = load_scenarios(repo.path());
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].id, "custom-one");
    assert_eq!(parsed[0].name, "自定义场景");
    assert_eq!(parsed[0].keywords, ["alpha", "测试"]);
    assert_eq!(parsed[0].description.as_deref(), Some("测试用场景"));
    assert_eq!(parsed[1].name, "无ID场景");
    assert!(!parsed[1].id.is_empty());
    assert_eq!(parsed[1].keywords, ["beta", "gamma"]);

    write_file(&repo.path().join("scenarios.yaml"), "scenarios: [unclosed");
    assert_eq!(load_scenarios(repo.path()).len(), 5);

    write_file(&repo.path().join("scenarios.yaml"), "");
    assert_eq!(load_scenarios(repo.path()).len(), 5);
}

#[test]
fn build_site_generates_portal_and_doc_pages() {
    let repo = make_repo();
    let out = tempfile::tempdir().unwrap();
    let out_dir = out.path().join("site");
    let stats = build_site(repo.path(), &out_dir).unwrap();
    assert_eq!(stats.pages, 3);
    assert_eq!(stats.docs_indexed, 2);
    assert_eq!(stats.out_dir, out_dir.to_string_lossy());

    let index_json_path = out_dir.join("search-index.json");
    assert!(index_json_path.is_file());
    assert_eq!(
        stats.search_index_bytes,
        fs::read(&index_json_path).unwrap().len()
    );
    let index: StaticIndex =
        serde_json::from_str(&fs::read_to_string(&index_json_path).unwrap()).unwrap();
    assert_eq!(index.docs.len(), 2);

    assert!(out_dir.join("index.html").is_file());
    assert!(out_dir.join("app.js").is_file());
    assert!(out_dir.join("style.css").is_file());
    assert!(out_dir.join("skills/weekly-report-writer/index.html").is_file());
    assert!(out_dir.join("skills/docx/index.html").is_file());
    assert!(!out_dir.join("skills").join("secret-skill").exists());
    assert!(!out_dir.join("skills").join("old-skill").exists());

    let index_html = fs::read_to_string(out_dir.join("index.html")).unwrap();
    assert!(index_html.contains("写周报"));
    assert!(index_html.contains("__HARBOR_CFG__"));
    assert!(index_html.contains("id=\"search\""));
    assert!(index_html.contains("id=\"results\""));
    assert!(index_html.contains("id=\"gap-link\""));
    assert!(index_html.contains("你想让 AI 做什么？"));
    assert!(index_html.contains("data-scenario=\"weekly-report\""));
    assert!(index_html.contains("2 skills · 2 sources"));
    assert!(index_html.contains("issues/new?template=skill-gap.yml"));
    assert!(index_html.contains("href=\"style.css\""));
    assert!(index_html.contains("src=\"app.js\""));
    assert!(!index_html.contains("secret-skill"));
    assert!(!index_html.contains("old-skill"));

    let weekly_html =
        fs::read_to_string(out_dir.join("skills/weekly-report-writer/index.html")).unwrap();
    assert!(weekly_html.contains("weekly-report-writer"));
    assert!(weekly_html.contains("href=\"../../index.html\""));
    assert!(weekly_html.contains("href=\"../../style.css\""));
    assert!(weekly_html.contains("怎么用"));
    assert!(weekly_html.contains("skill_search(\"Turn meeting notes into a weekly report \")"));
    assert!(weekly_html.contains("skill_load(\"weekly-report-writer\")"));
    assert!(weekly_html.contains("skill_install(\"weekly-report-writer\")"));
    assert!(weekly_html.contains("abcdef12"));
    assert!(weekly_html.contains("sha256:aaaa"));
    assert!(weekly_html.contains("data-team"));
    assert!(weekly_html.contains("1.2.0"));
    assert!(weekly_html.contains("catalog/weekly-report-writer"));

    let docx_html = fs::read_to_string(out_dir.join("skills/docx/index.html")).unwrap();
    assert!(docx_html.contains("docx"));
    assert!(docx_html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!docx_html.contains("<script>alert"));
    assert!(!docx_html.contains("<script src="));

    let app_js = fs::read_to_string(out_dir.join("app.js")).unwrap();
    assert!(!app_js.is_empty());
    assert!(app_js.contains("search-index.json"));
    assert!(app_js.contains("&title="));
    assert!(app_js.contains("[skill-gap] "));

    let style = fs::read_to_string(out_dir.join("style.css")).unwrap();
    assert!(!style.is_empty());
}

#[test]
fn build_site_uses_site_json_issue_url() {
    let repo = make_repo();
    write_file(
        &repo.path().join("site.json"),
        r#"{"repo": "acme/skills"}"#,
    );
    let out = tempfile::tempdir().unwrap();
    let stats = build_site(repo.path(), out.path()).unwrap();
    assert_eq!(stats.pages, 3);
    let index_html = fs::read_to_string(out.path().join("index.html")).unwrap();
    assert!(index_html.contains(
        "https://github.com/acme/skills/issues/new?template=skill-gap.yml"
    ));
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
