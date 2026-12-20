use std::path::Path;

use skillharbor_catalog::catalog::{save_manifest, CatalogEntry, Manifest};
use skillharbor_install::list_installed;
use skillharbor_mcp::{ops, HarborServer, ServerConfig};
use skillharbor_store::ledger::{Event, Ledger};
use tempfile::TempDir;

struct TestEnv {
    _td: TempDir,
    cfg: ServerConfig,
}

fn write_skill(catalog: &Path, name: &str, desc: &str, triggers: &[&str], body: &str) {
    let dir = catalog.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let trig: String = triggers.iter().map(|t| format!("  - {t}\n")).collect();
    let text = format!(
        "---\nname: {name}\ndescription: {desc}\nversion: \"1.0.0\"\nlicense: MIT\nallowed-tools:\n  - Read\n  - Write\ntriggers:\n{trig}---\n\n{body}\n"
    );
    std::fs::write(dir.join("SKILL.md"), text).unwrap();
}

fn entry(
    name: &str,
    description: &str,
    triggers: &[&str],
    scenarios: &[&str],
    visibility: &str,
    deprecated: bool,
) -> CatalogEntry {
    CatalogEntry {
        name: name.to_string(),
        description: description.to_string(),
        version: Some("1.0.0".to_string()),
        license: Some("MIT".to_string()),
        triggers: triggers.iter().map(|s| s.to_string()).collect(),
        scenarios: scenarios.iter().map(|s| s.to_string()).collect(),
        source: format!("github:acme/skills@main:skills/{name}"),
        source_repo: if visibility == "restricted" {
            Some("org/secret-repo".to_string())
        } else {
            Some("acme/skills".to_string())
        },
        source_path: Some(format!("skills/{name}")),
        source_commit: Some("deadbeef".to_string()),
        content_hash: format!("sha256:{name}-hash"),
        team: Some("core".to_string()),
        visibility: visibility.to_string(),
        path: format!("catalog/{name}"),
        synced_at: 0,
        deprecated,
    }
}

fn temp_cfg() -> TestEnv {
    let td = tempfile::tempdir().unwrap();
    let repo = td.path().join("central");
    let root = td.path().join("project");
    let home = td.path().join("home");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let catalog = repo.join("catalog");

    write_skill(
        &catalog,
        "docx",
        "Create and edit Microsoft Word documents",
        &["word", "docx"],
        "# DOCX\n\nUse this skill to create and edit Microsoft Word documents with styles.",
    );
    write_skill(
        &catalog,
        "weekly-report-writer",
        "Turn meeting notes into a weekly report 写周报",
        &["周报", "weekly"],
        "# Weekly Report Writer\n\nSummarize meeting notes into a weekly report.",
    );
    write_skill(
        &catalog,
        "top-secret",
        "Secret weekly report 写周报 word document",
        &["周报", "secret"],
        "# Top Secret\n\nInternal only.",
    );
    write_skill(
        &catalog,
        "old-skill",
        "Deprecated document tool",
        &["word", "docx"],
        "# Old\n\nDeprecated.",
    );

    let manifest = Manifest {
        schema: 1,
        generated_at: 0,
        entries: vec![
            entry(
                "docx",
                "Create and edit Microsoft Word documents",
                &["word", "docx"],
                &[],
                "org",
                false,
            ),
            entry(
                "weekly-report-writer",
                "Turn meeting notes into a weekly report 写周报",
                &["周报", "weekly"],
                &["写周报"],
                "org",
                false,
            ),
            entry(
                "top-secret",
                "Secret weekly report 写周报 word document",
                &["周报", "secret"],
                &["写周报"],
                "restricted",
                false,
            ),
            entry(
                "old-skill",
                "Deprecated document tool",
                &["word", "docx"],
                &[],
                "org",
                true,
            ),
        ],
    };
    save_manifest(&repo, &manifest).unwrap();
    skillharbor_site::write_static_artifacts(&repo).unwrap();

    let cfg = ServerConfig {
        catalog_repo: repo,
        root,
        home,
        github_token: None,
        actor: "mcp".to_string(),
    };
    TestEnv { _td: td, cfg }
}

fn events(cfg: &ServerConfig) -> Vec<Event> {
    Ledger::new(cfg.ledger_path()).read_all().unwrap()
}

#[test]
fn search_returns_docx_and_logs_ledger() {
    let env = temp_cfg();
    let res = ops::op_search(&env.cfg, "word document", 3).unwrap();
    assert_eq!(res["strategy"], "static-bm25");
    let tokens = res["tokens_estimate"].as_u64().unwrap();
    assert!(tokens <= 300, "tokens_estimate {tokens} exceeds budget");
    let results = res["results"].as_array().unwrap();
    assert!(!results.is_empty());
    assert_eq!(results[0]["name"], "docx");
    assert_eq!(results[0]["restricted"], false);
    assert!(results[0]["description"].is_string());
    assert!(results[0]["source"].is_string());
    assert!(results[0]["scenarios"].is_array());

    let ok = events(&env.cfg)
        .into_iter()
        .any(|e| e.kind == "search" && e.payload["query"] == "word document");
    assert!(ok, "search ledger event missing");
}

#[test]
fn search_cjk_and_restricted_excluded_without_token() {
    let env = temp_cfg();
    let res = ops::op_search(&env.cfg, "写周报", 3).unwrap();
    let results = res["results"].as_array().unwrap();
    assert!(results.iter().any(|r| r["name"] == "weekly-report-writer"));
    assert!(
        results.iter().all(|r| r["name"] != "top-secret"),
        "restricted skill leaked into results"
    );
    // Also confirm a query matching the restricted skill's words never returns it.
    let res2 = ops::op_search(&env.cfg, "secret weekly 周报", 5).unwrap();
    let results2 = res2["results"].as_array().unwrap();
    assert!(results2.iter().all(|r| r["name"] != "top-secret"));
}

#[test]
fn search_without_index_errors() {
    let td = tempfile::tempdir().unwrap();
    let cfg = ServerConfig {
        catalog_repo: td.path().to_path_buf(),
        root: td.path().join("root"),
        home: td.path().join("home"),
        github_token: None,
        actor: "mcp".to_string(),
    };
    let err = ops::op_search(&cfg, "word", 3).unwrap_err();
    assert!(
        err.contains("search index not built"),
        "unexpected error: {err}"
    );
}

#[test]
fn load_returns_skill_md_and_errors() {
    let env = temp_cfg();
    let loaded = ops::op_load(&env.cfg, "docx").unwrap();
    assert_eq!(loaded["name"], "docx");
    assert!(loaded["description"]
        .as_str()
        .unwrap()
        .contains("Microsoft Word"));
    assert_eq!(loaded["version"], "1.0.0");
    assert_eq!(loaded["license"], "MIT");
    assert!(loaded["allowed_tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t == "Read"));
    let md = loaded["skill_md"].as_str().unwrap();
    assert!(md.contains("Microsoft Word documents"));
    assert!(md.contains("create and edit Microsoft Word documents with styles"));
    assert_eq!(loaded["restricted"], false);
    assert_eq!(loaded["path"], "catalog/docx");
    assert!(loaded["content_hash"]
        .as_str()
        .unwrap()
        .starts_with("sha256:"));

    let err = ops::op_load(&env.cfg, "missing-skill").unwrap_err();
    assert!(err.contains("skill not found in catalog: missing-skill"));

    let err = ops::op_load(&env.cfg, "top-secret").unwrap_err();
    assert!(
        err.contains("permission denied or fetch failed for restricted skill: top-secret"),
        "unexpected error: {err}"
    );
}

#[test]
fn install_docx_lists_and_restricted_errors() {
    let env = temp_cfg();
    let res = ops::op_install(&env.cfg, "docx", None, None).unwrap();
    assert_eq!(res["name"], "docx");
    assert_eq!(res["replaced"], false);
    assert_eq!(res["source"], "catalog/docx");
    assert!(res["installed_paths"].as_array().unwrap().len() == 2);
    assert!(env.cfg.root.join(".claude/skills/docx/SKILL.md").is_file());
    assert!(env.cfg.root.join(".agents/skills/docx/SKILL.md").is_file());
    assert!(env.cfg.root.join("skills-lock.json").is_file());

    let lock = list_installed(&env.cfg.root).unwrap();
    assert!(lock.find("docx").is_some());

    let listed = ops::op_list(&env.cfg).unwrap();
    let skills = listed["skills"].as_array().unwrap();
    assert_eq!(skills.len(), 1);
    assert_eq!(skills[0]["name"], "docx");
    assert!(skills[0]["installed_path"].is_string());
    assert!(skills[0]["content_hash"].is_string());
    assert!(skills[0]["source"].is_object());
    assert!(skills[0]["audit"].is_null());

    assert!(events(&env.cfg)
        .iter()
        .any(|e| e.kind == "install" && e.subject.as_deref() == Some("docx")));

    let err = ops::op_install(&env.cfg, "top-secret", None, None).unwrap_err();
    assert!(err.contains("restricted skills cannot be installed"));

    let err = ops::op_install(&env.cfg, "docx", Some("bogus"), None).unwrap_err();
    assert!(err.contains("invalid scope"), "unexpected error: {err}");
    let err = ops::op_install(&env.cfg, "docx", None, Some("bogus")).unwrap_err();
    assert!(err.contains("invalid agent"), "unexpected error: {err}");
}

#[test]
fn report_gap_writes_gaps_jsonl() {
    let env = temp_cfg();
    let res = ops::op_report_gap(&env.cfg, "convert markdown to slides", Some("no match")).unwrap();
    assert!(res["gap"]["id"].as_str().unwrap().starts_with("gap-"));
    assert_eq!(res["issue_title"], "[skill-gap] convert markdown to slides");
    assert!(res["next"].is_string());

    let text = std::fs::read_to_string(env.cfg.home.join("gaps.jsonl")).unwrap();
    assert_eq!(text.lines().filter(|l| !l.trim().is_empty()).count(), 1);
    let first: serde_json::Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(first["query"], "convert markdown to slides");
    assert_eq!(first["reason"], "no match");
}

#[test]
fn server_construction_smoke() {
    let env = temp_cfg();
    let _server = HarborServer::new(env.cfg.clone());
    let _serve = skillharbor_mcp::serve_stdio;
}
