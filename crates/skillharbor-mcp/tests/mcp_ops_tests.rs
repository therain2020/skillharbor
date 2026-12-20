use std::path::{Path, PathBuf};

use serde_json::Value;
use skillharbor_index::build_index;
use skillharbor_install::list_installed;
use skillharbor_mcp::{ops, ServerConfig, SkillharborServer};
use skillharbor_store::ledger::{Event, Ledger};
use tempfile::TempDir;

struct TestEnv {
    _td: TempDir,
    cfg: ServerConfig,
}

fn write_skill(library: &Path, name: &str, desc: &str, triggers: &[&str], body: &str) {
    let dir = library.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let trig: String = triggers.iter().map(|t| format!("  - {t}\n")).collect();
    let text = format!("---\nname: {name}\ndescription: {desc}\ntriggers:\n{trig}---\n\n{body}\n");
    std::fs::write(dir.join("SKILL.md"), text).unwrap();
}

fn temp_cfg() -> TestEnv {
    std::env::remove_var("HARBOR_EMBED_API_URL");
    std::env::remove_var("HARBOR_RERANK_API_URL");
    let td = tempfile::tempdir().unwrap();
    let root = td.path().join("project");
    let home = td.path().join("home");
    let index_dir = home.join("index");
    std::fs::create_dir_all(&root).unwrap();
    let library = home.join("library");
    write_skill(
        &library,
        "docx-tool",
        "Create and edit Microsoft Word documents with styles, headers and footers.",
        &["word", "docx", "report"],
        "# DOCX\n\nUse for Microsoft Word documents.",
    );
    write_skill(
        &library,
        "changelog-writer",
        "Turn a git log into a grouped changelog with release notes.",
        &["changelog", "release notes"],
        "# Changelog Writer\n\nGroup commits into Added / Changed / Fixed.",
    );
    write_skill(
        &library,
        "frontend-design",
        "Design production-ready web interfaces with typography, spacing and motion.",
        &["ui", "design"],
        "# Frontend Design\n\nPick one visual direction and commit to it.",
    );
    build_index(&library, &index_dir).unwrap();
    let cfg = ServerConfig {
        root,
        index_dir,
        home,
        actor: "mcp".to_string(),
    };
    TestEnv { _td: td, cfg }
}

fn fixture(rel: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(rel)
        .to_string_lossy()
        .into_owned()
}

fn events(cfg: &ServerConfig) -> Vec<Event> {
    Ledger::new(cfg.ledger_path()).read_all().unwrap()
}

fn install_docx(cfg: &ServerConfig) -> Value {
    let benign = fixture("benign/docx");
    let audit = ops::op_audit(cfg, &benign).unwrap();
    let hash = audit["content_hash"].as_str().unwrap();
    skillharbor_store::record_approval(&cfg.approvals_path(), "docx", hash, "tester").unwrap();
    ops::op_install(cfg, &benign, None, None).unwrap()
}

#[test]
fn search_returns_metadata_and_logs() {
    let env = temp_cfg();
    let res = ops::op_search(&env.cfg, "Microsoft Word documents", None).unwrap();
    let tokens = res["estimated_tokens"].as_u64().unwrap();
    assert!(tokens <= 300, "estimated_tokens {tokens} exceeds budget");
    let skills = res["skills"].as_array().unwrap();
    assert!(!skills.is_empty());
    assert!(skills.iter().any(|s| s["name"] == "docx-tool"));
    assert!(skills[0]["path"].is_string());
    assert!(res["strategy"].is_string());
    let ok = events(&env.cfg)
        .into_iter()
        .any(|e| e.kind == "search" && e.payload["query"] == "Microsoft Word documents");
    assert!(ok, "search ledger event missing");

    let mut bad = env.cfg.clone();
    bad.index_dir = env.cfg.home.join("no-index");
    let err = ops::op_search(&bad, "word", None).unwrap_err();
    assert_eq!(err, "index not built: run `skillharbor index build`");
}

#[test]
fn audit_benign_allows_and_malicious_denies() {
    let env = temp_cfg();
    let benign = ops::op_audit(&env.cfg, &fixture("benign/docx")).unwrap();
    assert_eq!(benign["name"], "docx");
    assert_eq!(benign["verdict"]["decision"], "allow");
    assert_eq!(benign["trust_tier"], "community");
    assert!(benign["content_hash"]
        .as_str()
        .unwrap()
        .starts_with("sha256:"));

    let malicious = ops::op_audit(&env.cfg, &fixture("malicious/curl-pipe-bash")).unwrap();
    assert_eq!(malicious["name"], "curl-pipe-bash");
    assert_eq!(malicious["verdict"]["decision"], "deny");
    assert!(malicious["verdict"]["score"].as_u64().unwrap() > 0);
    assert!(!malicious["verdict"]["findings"]
        .as_array()
        .unwrap()
        .is_empty());
    assert_eq!(malicious["trust_tier"], "community");
}

#[test]
fn install_malicious_is_denied() {
    let env = temp_cfg();
    let err =
        ops::op_install(&env.cfg, &fixture("malicious/curl-pipe-bash"), None, None).unwrap_err();
    assert!(err.contains("denied"), "unexpected error: {err}");
    assert!(list_installed(&env.cfg.root).unwrap().skills.is_empty());
    assert!(!env.cfg.root.join(".claude").join("skills").exists());
    assert!(events(&env.cfg).iter().any(|e| e.kind == "deny"));
}

#[test]
fn install_benign_requires_approval() {
    let env = temp_cfg();
    let err = ops::op_install(&env.cfg, &fixture("benign/docx"), None, None).unwrap_err();
    assert!(err.contains("approval required"), "unexpected error: {err}");
    assert!(list_installed(&env.cfg.root).unwrap().skills.is_empty());
    assert!(!env.cfg.root.join(".claude").join("skills").exists());
    assert!(events(&env.cfg)
        .iter()
        .any(|e| e.kind == "policy" && e.payload["decision"] == "require_approval"));

    let bad_scope =
        ops::op_install(&env.cfg, &fixture("benign/docx"), Some("bogus"), None).unwrap_err();
    assert!(bad_scope.contains("invalid scope"));
    let bad_agent =
        ops::op_install(&env.cfg, &fixture("benign/docx"), None, Some("bogus")).unwrap_err();
    assert!(bad_agent.contains("invalid agent"));
}

#[test]
fn install_after_approval_succeeds_and_replace_is_reported() {
    let env = temp_cfg();
    let benign = fixture("benign/docx");
    let audit = ops::op_audit(&env.cfg, &benign).unwrap();
    let hash = audit["content_hash"].as_str().unwrap().to_string();
    skillharbor_store::record_approval(&env.cfg.approvals_path(), "docx", &hash, "tester").unwrap();

    let first = ops::op_install(&env.cfg, &benign, None, None).unwrap();
    assert_eq!(first["name"], "docx");
    assert_eq!(first["replaced"], false);
    assert_eq!(first["content_hash"], hash);
    assert!(first["policy_reason"].is_string());
    assert!(first["note"]
        .as_str()
        .unwrap()
        .contains("skillharbor index build"));

    let lock = list_installed(&env.cfg.root).unwrap();
    assert!(lock.find("docx").is_some());
    assert!(events(&env.cfg).iter().any(|e| e.kind == "install"));
    assert!(env.cfg.root.join(".claude/skills/docx/SKILL.md").is_file());
    assert!(env.cfg.root.join(".agents/skills/docx/SKILL.md").is_file());
    assert!(env.cfg.home.join("library/docx/SKILL.md").is_file());

    let second = ops::op_install(&env.cfg, &benign, None, None).unwrap();
    assert_eq!(second["replaced"], true);
}

#[test]
fn load_returns_skill_body_and_errors_for_unknown() {
    let env = temp_cfg();
    install_docx(&env.cfg);
    let loaded = ops::op_load(&env.cfg, "docx").unwrap();
    assert_eq!(loaded["name"], "docx");
    assert!(loaded["description"]
        .as_str()
        .unwrap()
        .contains("Microsoft Word"));
    assert_eq!(loaded["version"], "0.9.1");
    assert_eq!(loaded["license"], "MIT");
    assert!(loaded["allowed_tools"]
        .as_array()
        .unwrap()
        .iter()
        .any(|t| t == "Read"));
    assert!(loaded["body"].as_str().unwrap().contains("Microsoft Word"));
    assert!(loaded["content_hash"]
        .as_str()
        .unwrap()
        .starts_with("sha256:"));
    assert!(loaded["installed_path"].is_string());
    assert!(loaded["source"].is_object());
    assert!(events(&env.cfg).iter().any(|e| e.kind == "load"));

    let err = ops::op_load(&env.cfg, "missing-skill").unwrap_err();
    assert!(err.contains("skill not installed: missing-skill"));
}

#[test]
fn list_returns_installed_skill_metadata() {
    let env = temp_cfg();
    install_docx(&env.cfg);
    let res = ops::op_list(&env.cfg).unwrap();
    let skills = res["skills"].as_array().unwrap();
    assert_eq!(skills.len(), 1);
    let s = &skills[0];
    assert_eq!(s["name"], "docx");
    assert!(s["description"]
        .as_str()
        .unwrap()
        .contains("Microsoft Word"));
    assert!(s["installed_path"].is_string());
    assert!(s["content_hash"].as_str().unwrap().starts_with("sha256:"));
    assert!(s["source"].is_object());
    assert_eq!(s["audit"], "allow");
    assert!(events(&env.cfg).iter().any(|e| e.kind == "list"));
}

#[test]
fn server_construction_smoke() {
    let env = temp_cfg();
    let _server = SkillharborServer::new(env.cfg.clone());
    let _serve = skillharbor_mcp::serve_stdio;
}
