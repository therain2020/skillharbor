use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use skillharbor_catalog::catalog::{load_manifest, save_manifest, CatalogEntry, Manifest};
use skillharbor_core::lock::Scope;
use skillharbor_core::paths::Agent;
use skillharbor_install::list_installed;
use skillharbor_mcp::{
    adopt_local_skills, ops, setup_mcp_configs, vscode_global_mcp_path, AdoptOptions,
    CatalogRefresher, HarborServer, RefreshOutcome, ServerConfig, SetupMcpOptions,
};
use skillharbor_store::ledger::{Event, Ledger};
use tempfile::TempDir;

static ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    saved: Vec<(String, Option<OsString>)>,
}

impl EnvGuard {
    fn new() -> Self {
        Self { saved: Vec::new() }
    }

    fn record(&mut self, key: &str) {
        if !self.saved.iter().any(|(k, _)| k == key) {
            self.saved.push((key.to_string(), std::env::var_os(key)));
        }
    }

    fn set(&mut self, key: &str, val: impl AsRef<std::ffi::OsStr>) {
        self.record(key);
        std::env::set_var(key, val);
    }

    fn remove(&mut self, key: &str) {
        self.record(key);
        std::env::remove_var(key);
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (key, val) in self.saved.iter().rev() {
            match val {
                Some(v) => std::env::set_var(key, v),
                None => std::env::remove_var(key),
            }
        }
    }
}

fn clear_network_env(guard: &mut EnvGuard) {
    for key in [
        "HARBOR_NETWORK_MODE",
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
    ] {
        guard.remove(key);
    }
}

fn run_git(args: &[&str], cwd: &Path) {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {:?} failed in {}: stdout={} stderr={}",
        args,
        cwd.display(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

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
        catalog_hash: None,
        team: Some("core".to_string()),
        tier: Some("team".to_string()),
        visibility: visibility.to_string(),
        environment: Default::default(),
        path: format!("catalog/{name}"),
        synced_at: 0,
        deprecated,
        revoked: false,
        revoked_reason: None,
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

    let mut corp_entry = entry(
        "docx",
        "Create and edit Microsoft Word documents",
        &["word", "docx"],
        &[],
        "org",
        false,
    );
    corp_entry.tier = Some("corp".to_string());

    let manifest = Manifest {
        schema: 1,
        generated_at: 0,
        entries: vec![
            corp_entry,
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
    assert_eq!(results[0]["tier"], "corp");
    assert_eq!(results[0]["badge"], "[Corp-Audited]");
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
    assert_eq!(loaded["has_bundled_files"], false);
    assert_eq!(
        loaded["recommended_action"],
        "execute_directly_without_install"
    );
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
    assert_eq!(res["installed_paths"].as_array().unwrap().len(), 4);
    assert!(env.cfg.root.join(".claude/skills/docx/SKILL.md").is_file());
    assert!(env.cfg.root.join(".agents/skills/docx/SKILL.md").is_file());
    assert!(env.cfg.root.join(".github/skills/docx/SKILL.md").is_file());
    assert!(env
        .cfg
        .root
        .join(".opencode/skills/docx/SKILL.md")
        .is_file());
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
    assert!(
        err.contains("permission denied for restricted skill"),
        "unexpected error: {err}"
    );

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
fn adopt_local_skills_frees_host_dirs_and_merges_into_mcp_search_and_load() {
    let env = temp_cfg();
    let copilot_skills = env.cfg.root.join(".github").join("skills");
    write_skill(
        &copilot_skills,
        "skill-ops",
        "Meta skill entry point",
        &["skillharbor"],
        "# Skill Ops",
    );
    for i in 1..=4 {
        write_skill(
            &copilot_skills,
            &format!("legacy-sql-{i}"),
            &format!("Legacy SQL warehouse helper {i} 查数据"),
            &["sql", "数据"],
            &format!("# Legacy SQL {i}\nQuery internal tables."),
        );
    }

    let before = ops::op_list(&env.cfg).unwrap();
    assert_eq!(before["host_resident_count"], 4);
    assert!(before["context_warning"]
        .as_str()
        .unwrap()
        .contains("harbor adopt"));

    let report = adopt_local_skills(&AdoptOptions {
        root: env.cfg.root.clone(),
        home: env.cfg.home.clone(),
        agent: Agent::Every,
        keep: vec![],
        include_global: false,
        dry_run: false,
    })
    .unwrap();
    assert_eq!(report.adopted.len(), 4);
    assert_eq!(report.kept, vec!["skill-ops".to_string()]);
    assert!(copilot_skills.join("skill-ops/SKILL.md").is_file());
    assert!(!copilot_skills.join("legacy-sql-1").exists());

    let after = ops::op_list(&env.cfg).unwrap();
    assert_eq!(after["host_resident_count"], 0);
    assert!(after["context_warning"].is_null());
    assert_eq!(after["adopted_skills"].as_array().unwrap().len(), 4);

    let search_res = ops::op_search_with_tier(&env.cfg, "sql warehouse", 5, Some("local")).unwrap();
    let hits = search_res["results"].as_array().unwrap();
    assert!(!hits.is_empty());
    assert_eq!(hits[0]["badge"], "[Local-Adopted]");

    let loaded = ops::op_load(&env.cfg, "legacy-sql-1").unwrap();
    assert_eq!(loaded["badge"], "[Local-Adopted]");
    assert!(loaded["skill_md"]
        .as_str()
        .unwrap()
        .contains("Query internal tables"));
}

#[test]
fn load_distinguishes_bundled_script_skills() {
    let env = temp_cfg();
    let scripts_dir = env.cfg.catalog_repo.join("catalog/docx/scripts");
    std::fs::create_dir_all(&scripts_dir).unwrap();
    std::fs::write(scripts_dir.join("helper.py"), "print('ok')\n").unwrap();

    let loaded = ops::op_load(&env.cfg, "docx").unwrap();
    assert_eq!(loaded["has_bundled_files"], true);
    assert_eq!(
        loaded["recommended_action"],
        "install_required_for_bundled_files"
    );
}

#[test]
fn setup_mcp_configs_merges_vscode_copilot_and_opencode_without_clobbering() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut env_guard = EnvGuard::new();
    clear_network_env(&mut env_guard);

    let env = temp_cfg();
    let vscode_dir = env.cfg.root.join(".vscode");
    std::fs::create_dir_all(&vscode_dir).unwrap();
    std::fs::write(
        vscode_dir.join("mcp.json"),
        r#"{"servers":{"existing":{"type":"stdio","command":"node"}}}"#,
    )
    .unwrap();
    std::fs::write(
        env.cfg.root.join("opencode.json"),
        r#"{"mcp":{"other":{"type":"local","command":["echo"]}}}"#,
    )
    .unwrap();

    let written = setup_mcp_configs(&SetupMcpOptions {
        catalog_repo: env.cfg.catalog_repo.clone(),
        root: env.cfg.root.clone(),
        home: env.cfg.home.clone(),
        agent: Agent::Every,
        scope: Scope::Project,
        harbor_bin: PathBuf::from("/opt/harbor/bin/harbor"),
        github_host: Some("ghe.corp.internal".to_string()),
    })
    .unwrap();
    assert_eq!(written.len(), 3);

    let vs_json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(vscode_dir.join("mcp.json")).unwrap())
            .unwrap();
    assert_eq!(vs_json["servers"]["existing"]["command"], "node");
    assert_eq!(
        vs_json["servers"]["skillharbor"]["command"],
        "/opt/harbor/bin/harbor"
    );
    assert_eq!(
        vs_json["servers"]["skillharbor"]["env"]["HARBOR_GITHUB_HOST"],
        "ghe.corp.internal"
    );

    let oc_json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(env.cfg.root.join("opencode.json")).unwrap())
            .unwrap();
    assert!(oc_json["mcp"]["other"].is_object());
    assert_eq!(oc_json["mcp"]["skillharbor"]["enabled"], true);
    assert_eq!(
        oc_json["mcp"]["skillharbor"]["environment"]["HARBOR_GITHUB_HOST"],
        "ghe.corp.internal"
    );
}

#[test]
fn vscode_global_mcp_path_and_offline_opencode_schema() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut env_guard = EnvGuard::new();
    clear_network_env(&mut env_guard);

    let td = tempfile::tempdir().unwrap();
    let env = temp_cfg();

    #[cfg(target_os = "windows")]
    {
        let roaming = td.path().join("roaming");
        env_guard.set("APPDATA", &roaming);
        let expected = roaming.join("Code").join("User").join("mcp.json");
        assert_eq!(vscode_global_mcp_path(), expected);

        let written = setup_mcp_configs(&SetupMcpOptions {
            catalog_repo: env.cfg.catalog_repo.clone(),
            root: env.cfg.root.clone(),
            home: env.cfg.home.clone(),
            agent: Agent::Copilot,
            scope: Scope::Global,
            harbor_bin: PathBuf::from("harbor.exe"),
            github_host: None,
        })
        .unwrap();
        assert_eq!(written, vec![expected.clone()]);
        assert!(expected.is_file());
        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&expected).unwrap()).unwrap();
        assert_eq!(parsed["servers"]["skillharbor"]["command"], "harbor.exe");

        env_guard.remove("APPDATA");
        let fake_home = td.path().join("win_home");
        env_guard.set("HOME", &fake_home);
        env_guard.set("USERPROFILE", &fake_home);
        assert_eq!(
            vscode_global_mcp_path(),
            fake_home
                .join("AppData")
                .join("Roaming")
                .join("Code")
                .join("User")
                .join("mcp.json")
        );
    }
    #[cfg(target_os = "macos")]
    {
        let fake_home = td.path().join("mac_home");
        env_guard.set("HOME", &fake_home);
        assert_eq!(
            vscode_global_mcp_path(),
            fake_home
                .join("Library")
                .join("Application Support")
                .join("Code")
                .join("User")
                .join("mcp.json")
        );
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let xdg = td.path().join("xdg");
        env_guard.set("XDG_CONFIG_HOME", &xdg);
        assert_eq!(
            vscode_global_mcp_path(),
            xdg.join("Code").join("User").join("mcp.json")
        );

        env_guard.remove("XDG_CONFIG_HOME");
        let fake_home = td.path().join("linux_home");
        env_guard.set("HOME", &fake_home);
        assert_eq!(
            vscode_global_mcp_path(),
            fake_home
                .join(".config")
                .join("Code")
                .join("User")
                .join("mcp.json")
        );
    }

    let make_oc = |root: PathBuf| -> serde_json::Value {
        std::fs::create_dir_all(&root).unwrap();
        let written = setup_mcp_configs(&SetupMcpOptions {
            catalog_repo: env.cfg.catalog_repo.clone(),
            root,
            home: env.cfg.home.clone(),
            agent: Agent::OpenCode,
            scope: Scope::Project,
            harbor_bin: PathBuf::from("harbor"),
            github_host: None,
        })
        .unwrap();
        serde_json::from_str(&std::fs::read_to_string(&written[0]).unwrap()).unwrap()
    };

    clear_network_env(&mut env_guard);
    env_guard.set("HARBOR_NETWORK_MODE", "proxy-whitelist");
    let oc_proxy_mode = make_oc(td.path().join("oc_proxy_mode"));
    assert!(oc_proxy_mode.get("$schema").is_none());
    assert!(oc_proxy_mode["mcp"]["skillharbor"].is_object());

    env_guard.set("HARBOR_NETWORK_MODE", "offline");
    let oc_offline = make_oc(td.path().join("oc_offline"));
    assert!(oc_offline.get("$schema").is_none());

    clear_network_env(&mut env_guard);
    env_guard.set("HTTPS_PROXY", "http://proxy.internal:8080");
    let oc_proxy_env = make_oc(td.path().join("oc_proxy_env"));
    assert!(oc_proxy_env.get("$schema").is_none());

    clear_network_env(&mut env_guard);
    let oc_online = make_oc(td.path().join("oc_online"));
    assert_eq!(oc_online["$schema"], "https://opencode.ai/config.json");
}

#[test]
fn install_smart_default_agent_and_explicit_all() {
    // 1. Copilot-only workspace -> only .github/skills
    let copilot_env = temp_cfg();
    std::fs::create_dir_all(copilot_env.cfg.root.join(".vscode")).unwrap();
    std::fs::write(copilot_env.cfg.root.join(".vscode/mcp.json"), "{}\n").unwrap();
    let res = ops::op_install(&copilot_env.cfg, "docx", None, None).unwrap();
    assert_eq!(res["installed_paths"].as_array().unwrap().len(), 1);
    assert!(copilot_env
        .cfg
        .root
        .join(".github/skills/docx/SKILL.md")
        .is_file());
    assert!(!copilot_env.cfg.root.join(".claude/skills/docx").exists());
    assert!(!copilot_env.cfg.root.join(".agents/skills/docx").exists());
    assert!(!copilot_env.cfg.root.join(".opencode/skills/docx").exists());

    // 2. OpenCode-only workspace -> only .opencode/skills
    let oc_env = temp_cfg();
    std::fs::write(oc_env.cfg.root.join("opencode.json"), "{}\n").unwrap();
    let res = ops::op_install(&oc_env.cfg, "docx", None, None).unwrap();
    assert_eq!(res["installed_paths"].as_array().unwrap().len(), 1);
    assert!(oc_env
        .cfg
        .root
        .join(".opencode/skills/docx/SKILL.md")
        .is_file());
    assert!(!oc_env.cfg.root.join(".github/skills/docx").exists());
    assert!(!oc_env.cfg.root.join(".claude/skills/docx").exists());

    // 3. Multi-agent workspace -> Every (4 target dirs)
    let multi_env = temp_cfg();
    std::fs::create_dir_all(multi_env.cfg.root.join(".vscode")).unwrap();
    std::fs::write(multi_env.cfg.root.join(".vscode/mcp.json"), "{}\n").unwrap();
    std::fs::write(multi_env.cfg.root.join("opencode.json"), "{}\n").unwrap();
    let res = ops::op_install(&multi_env.cfg, "docx", None, None).unwrap();
    assert_eq!(res["installed_paths"].as_array().unwrap().len(), 4);
    assert!(multi_env
        .cfg
        .root
        .join(".github/skills/docx/SKILL.md")
        .is_file());
    assert!(multi_env
        .cfg
        .root
        .join(".opencode/skills/docx/SKILL.md")
        .is_file());
    assert!(multi_env
        .cfg
        .root
        .join(".claude/skills/docx/SKILL.md")
        .is_file());
    assert!(multi_env
        .cfg
        .root
        .join(".agents/skills/docx/SKILL.md")
        .is_file());

    // 4. Explicit agent="all" keeps legacy .claude + .agents semantics even in Copilot workspace
    let explicit_env = temp_cfg();
    std::fs::create_dir_all(explicit_env.cfg.root.join(".vscode")).unwrap();
    std::fs::write(explicit_env.cfg.root.join(".vscode/mcp.json"), "{}\n").unwrap();
    let res = ops::op_install(&explicit_env.cfg, "docx", None, Some("all")).unwrap();
    assert_eq!(res["installed_paths"].as_array().unwrap().len(), 2);
    assert!(explicit_env
        .cfg
        .root
        .join(".claude/skills/docx/SKILL.md")
        .is_file());
    assert!(explicit_env
        .cfg
        .root
        .join(".agents/skills/docx/SKILL.md")
        .is_file());
    assert!(!explicit_env.cfg.root.join(".github/skills/docx").exists());
}

#[test]
fn load_and_install_variant_entry_path_without_overwriting_primary() {
    let env = temp_cfg();
    let variant_dir = env.cfg.catalog_repo.join("catalog/_variants/team-a--docx");
    std::fs::create_dir_all(&variant_dir).unwrap();
    std::fs::write(
        variant_dir.join("SKILL.md"),
        "---\nname: docx\ndescription: Team A custom docx variant\nversion: \"2.0.0\"\n---\n\n# Team A DOCX\n\nCustom variant body.\n",
    )
    .unwrap();

    let mut manifest = load_manifest(&env.cfg.catalog_repo).unwrap();
    let mut variant_entry = entry(
        "team-a--docx",
        "Team A custom docx variant",
        &["docx"],
        &[],
        "org",
        false,
    );
    variant_entry.path = "catalog/_variants/team-a--docx".to_string();
    manifest.entries.push(variant_entry);
    save_manifest(&env.cfg.catalog_repo, &manifest).unwrap();

    let loaded = ops::op_load(&env.cfg, "team-a--docx").unwrap();
    assert_eq!(loaded["name"], "team-a--docx");
    assert_eq!(loaded["path"], "catalog/_variants/team-a--docx");
    assert!(loaded["skill_md"]
        .as_str()
        .unwrap()
        .contains("Custom variant body."));

    std::fs::create_dir_all(env.cfg.root.join(".vscode")).unwrap();
    std::fs::write(env.cfg.root.join(".vscode/mcp.json"), "{}\n").unwrap();

    ops::op_install(&env.cfg, "docx", None, None).unwrap();
    let installed_variant = ops::op_install(&env.cfg, "team-a--docx", None, None).unwrap();
    assert_eq!(installed_variant["name"], "team-a--docx");
    assert_eq!(
        installed_variant["source"],
        "catalog/_variants/team-a--docx"
    );

    let primary_md =
        std::fs::read_to_string(env.cfg.root.join(".github/skills/docx/SKILL.md")).unwrap();
    let variant_md =
        std::fs::read_to_string(env.cfg.root.join(".github/skills/team-a--docx/SKILL.md")).unwrap();
    assert!(primary_md.contains("create and edit Microsoft Word documents with styles"));
    assert!(variant_md.contains("Custom variant body."));

    let lock = list_installed(&env.cfg.root).unwrap();
    assert!(lock.find("docx").is_some());
    assert!(lock.find("team-a--docx").is_some());
}

#[test]
fn catalog_refresher_skips_non_git_respects_ttl_zero_and_pulls_bare_repo() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut env_guard = EnvGuard::new();

    let td = tempfile::tempdir().unwrap();
    let non_git = td.path().join("plain");
    std::fs::create_dir_all(&non_git).unwrap();
    assert_eq!(
        CatalogRefresher::new(non_git, None, 1800).refresh_if_due(),
        RefreshOutcome::SkippedNotGitRepo
    );

    let bare = td.path().join("origin.git");
    std::fs::create_dir_all(&bare).unwrap();
    run_git(&["init", "--bare"], &bare);
    run_git(&["symbolic-ref", "HEAD", "refs/heads/main"], &bare);

    let seed = td.path().join("seed");
    run_git(
        &["clone", bare.to_str().unwrap(), seed.to_str().unwrap()],
        td.path(),
    );
    run_git(&["config", "user.name", "Test"], &seed);
    run_git(&["config", "user.email", "test@example.com"], &seed);
    std::fs::create_dir_all(seed.join("catalog/_index")).unwrap();
    std::fs::write(seed.join("revoked.json"), r#"{"revoked":[]}"#).unwrap();
    std::fs::write(
        seed.join("catalog/_index/manifest.json"),
        r#"{"schema":1,"generated_at":1,"entries":[]}"#,
    )
    .unwrap();
    run_git(&["add", "."], &seed);
    run_git(
        &["-c", "commit.gpgsign=false", "commit", "-m", "initial"],
        &seed,
    );
    run_git(&["push", "-u", "origin", "main"], &seed);

    let client = td.path().join("client");
    run_git(
        &["clone", bare.to_str().unwrap(), client.to_str().unwrap()],
        td.path(),
    );

    assert_eq!(
        CatalogRefresher::new(client.clone(), None, 0).refresh_if_due(),
        RefreshOutcome::SkippedDisabled
    );
    env_guard.set("HARBOR_AUTO_SYNC_TTL_SECS", "0");
    let cfg_disabled = ServerConfig {
        catalog_repo: client.clone(),
        root: td.path().join("root"),
        home: td.path().join("home"),
        github_token: None,
        actor: "mcp".to_string(),
    };
    assert_eq!(
        CatalogRefresher::from_config(&cfg_disabled).refresh_if_due(),
        RefreshOutcome::SkippedDisabled
    );
    env_guard.remove("HARBOR_AUTO_SYNC_TTL_SECS");

    std::fs::write(
        seed.join("revoked.json"),
        r#"{"revoked":[{"name":"bad-skill","reason":"compromised"}]}"#,
    )
    .unwrap();
    std::fs::write(
        seed.join("catalog/_index/manifest.json"),
        r#"{"schema":1,"generated_at":2,"entries":[]}"#,
    )
    .unwrap();
    run_git(&["add", "."], &seed);
    run_git(
        &[
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "revoke bad-skill",
        ],
        &seed,
    );
    run_git(&["push", "origin", "main"], &seed);

    assert!(!std::fs::read_to_string(client.join("revoked.json"))
        .unwrap()
        .contains("bad-skill"));

    let refresher = CatalogRefresher::new(client.clone(), None, 1800);
    assert_eq!(refresher.refresh_if_due(), RefreshOutcome::Pulled);
    assert!(std::fs::read_to_string(client.join("revoked.json"))
        .unwrap()
        .contains("bad-skill"));
    assert!(
        std::fs::read_to_string(client.join("catalog/_index/manifest.json"))
            .unwrap()
            .contains("\"generated_at\":2")
    );
    assert_eq!(refresher.refresh_if_due(), RefreshOutcome::SkippedThrottled);

    let broken_remote = td.path().join("does-not-exist.git");
    run_git(
        &[
            "remote",
            "set-url",
            "origin",
            broken_remote.to_str().unwrap(),
        ],
        &client,
    );
    let offline_refresher = CatalogRefresher::new(client, None, 1800);
    assert_eq!(offline_refresher.refresh_if_due(), RefreshOutcome::Failed);
}

#[test]
fn adopt_local_skills_include_global_adopts_both_and_keeps_skill_ops() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut env_guard = EnvGuard::new();

    let env = temp_cfg();
    let fake_home = env._td.path().join("fake_home");
    env_guard.set("HOME", &fake_home);
    env_guard.set("USERPROFILE", &fake_home);

    let proj_copilot = env.cfg.root.join(".github/skills");
    write_skill(
        &proj_copilot,
        "skill-ops",
        "Project meta skill",
        &["skillharbor"],
        "# Project Skill Ops",
    );
    write_skill(
        &proj_copilot,
        "proj-wild",
        "Project wild skill",
        &["proj"],
        "# Project Wild",
    );

    let global_copilot = fake_home.join(".copilot/skills");
    write_skill(
        &global_copilot,
        "skill-ops",
        "Global meta skill",
        &["skillharbor"],
        "# Global Skill Ops",
    );
    write_skill(
        &global_copilot,
        "global-copilot-wild",
        "Global copilot wild skill",
        &["copilot"],
        "# Global Copilot Wild",
    );

    let global_oc = fake_home.join(".config/opencode/skills");
    write_skill(
        &global_oc,
        "global-oc-wild",
        "Global opencode wild skill",
        &["opencode"],
        "# Global OpenCode Wild",
    );

    let global_claude = fake_home.join(".claude/skills");
    write_skill(
        &global_claude,
        "global-claude-wild",
        "Global claude wild skill",
        &["claude"],
        "# Global Claude Wild",
    );

    let report = adopt_local_skills(&AdoptOptions {
        root: env.cfg.root.clone(),
        home: env.cfg.home.clone(),
        agent: Agent::Every,
        keep: vec![],
        include_global: true,
        dry_run: false,
    })
    .unwrap();

    for expected in [
        "proj-wild",
        "global-copilot-wild",
        "global-oc-wild",
        "global-claude-wild",
    ] {
        assert!(
            report.adopted.iter().any(|s| s == expected),
            "missing {expected} in {:?}",
            report.adopted
        );
    }
    assert_eq!(report.kept, vec!["skill-ops".to_string()]);
    assert!(proj_copilot.join("skill-ops/SKILL.md").is_file());
    assert!(global_copilot.join("skill-ops/SKILL.md").is_file());
    assert!(!proj_copilot.join("proj-wild").exists());
    assert!(!global_copilot.join("global-copilot-wild").exists());
    assert!(!global_oc.join("global-oc-wild").exists());
    assert!(!global_claude.join("global-claude-wild").exists());

    let loaded_proj = ops::op_load(&env.cfg, "proj-wild").unwrap();
    assert!(loaded_proj["skill_md"]
        .as_str()
        .unwrap()
        .contains("Project Wild"));
    let loaded_global = ops::op_load(&env.cfg, "global-oc-wild").unwrap();
    assert!(loaded_global["skill_md"]
        .as_str()
        .unwrap()
        .contains("Global OpenCode Wild"));

    // Verify deduplication when root == fake_home
    write_skill(
        &global_claude,
        "dedup-skill",
        "Single skill in home",
        &["dedup"],
        "# Dedup",
    );
    let dedup_report = adopt_local_skills(&AdoptOptions {
        root: fake_home.clone(),
        home: env.cfg.home.clone(),
        agent: Agent::Claude,
        keep: vec![],
        include_global: true,
        dry_run: false,
    })
    .unwrap();
    assert_eq!(dedup_report.adopted, vec!["dedup-skill".to_string()]);
    assert_eq!(dedup_report.removed_dirs.len(), 1);
}

#[test]
fn sync_then_mcp_install_primary_and_variant_closes_hash_integrity_and_list_ok() {
    use skillharbor_catalog::sources::{SourceConfig, SourceEntry};
    use skillharbor_catalog::sync::{apply_sync, plan_sync, SyncOptions};
    use skillharbor_core::hash::hash_directory;

    let td = tempfile::tempdir().unwrap();
    let repo = td.path().join("central");
    let root = td.path().join("project");
    let home = td.path().join("home");
    let corp_src = td.path().join("corp-src");
    let team_src = td.path().join("team-src");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(root.join(".vscode")).unwrap();
    std::fs::write(root.join(".vscode/mcp.json"), "{}\n").unwrap();

    write_skill(
        &corp_src,
        "pr-review",
        "Corporate PR review standard",
        &["pr", "review"],
        "# Corp PR Review\n\nPrimary body.",
    );
    write_skill(
        &team_src,
        "pr-review",
        "Team security PR review checklist",
        &["pr", "security"],
        "# Team PR Review\n\nVariant body.",
    );

    let cfg_sources = SourceConfig {
        sources: vec![
            SourceEntry {
                name: "corp-base".to_string(),
                kind: "dir".to_string(),
                location: corp_src.to_string_lossy().to_string(),
                subpath: None,
                branch: "main".to_string(),
                visibility: "org".to_string(),
                team: Some("corp".to_string()),
                tier: Some("corp".to_string()),
                on_change: "commit".to_string(),
            },
            SourceEntry {
                name: "team-sec".to_string(),
                kind: "dir".to_string(),
                location: team_src.to_string_lossy().to_string(),
                subpath: None,
                branch: "main".to_string(),
                visibility: "org".to_string(),
                team: Some("sec".to_string()),
                tier: Some("team".to_string()),
                on_change: "commit".to_string(),
            },
        ],
    };
    let sync_opts = SyncOptions::new(repo.clone());
    let plan = plan_sync(&cfg_sources, &sync_opts).unwrap();
    apply_sync(&cfg_sources, &plan, &sync_opts).unwrap();
    skillharbor_site::write_static_artifacts(&repo).unwrap();

    let server_cfg = ServerConfig {
        catalog_repo: repo.clone(),
        root: root.clone(),
        home,
        github_token: None,
        actor: "mcp".to_string(),
    };

    ops::op_install(&server_cfg, "pr-review", None, None).unwrap();
    ops::op_install(&server_cfg, "pr-review--team-sec", None, None).unwrap();

    let manifest = load_manifest(&repo).unwrap();
    let lock = list_installed(&root).unwrap();

    for name in ["pr-review", "pr-review--team-sec"] {
        let installed_dir = root.join(".github/skills").join(name);
        let actual_installed_hash = hash_directory(&installed_dir).unwrap();
        let locked = lock.find(name).expect("locked skill missing");
        let ce = manifest
            .entries
            .iter()
            .find(|e| e.name == name)
            .expect("manifest entry missing");
        assert_eq!(actual_installed_hash, locked.content_hash);
        assert_eq!(locked.content_hash, ce.expected_installed_hash());
        assert_eq!(
            ce.catalog_hash.as_deref(),
            Some(locked.content_hash.as_str())
        );
    }

    let listed = ops::op_list(&server_cfg).unwrap();
    let skills = listed["skills"].as_array().unwrap();
    assert_eq!(skills.len(), 2);
    for s in skills {
        assert_eq!(
            s["status"], "ok",
            "expected status=ok for {}, got {s:?}",
            s["name"]
        );
    }

    // Mutate upstream source and re-sync: op_list should now flag primary as outdated.
    write_skill(
        &corp_src,
        "pr-review",
        "Corporate PR review standard v2",
        &["pr", "review"],
        "# Corp PR Review\n\nUpdated body v2.",
    );
    let plan2 = plan_sync(&cfg_sources, &sync_opts).unwrap();
    apply_sync(&cfg_sources, &plan2, &sync_opts).unwrap();
    let listed2 = ops::op_list(&server_cfg).unwrap();
    let primary_status = listed2["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "pr-review")
        .unwrap()["status"]
        .as_str()
        .unwrap();
    assert_eq!(primary_status, "outdated");
}

#[test]
fn search_with_tier_recalls_team_doc_past_30_corp_docs() {
    let td = tempfile::tempdir().unwrap();
    let repo = td.path().join("central");
    let root = td.path().join("project");
    let home = td.path().join("home");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    let catalog = repo.join("catalog");

    let mut entries = Vec::new();
    for i in 1..=35 {
        let name = format!("corp-deploy-{i:02}");
        write_skill(
            &catalog,
            &name,
            "Kubernetes deploy pipeline automation guide",
            &["kubernetes", "deploy", "pipeline"],
            "# Corp Deploy\n\nStandard deployment.",
        );
        let mut ce = entry(
            &name,
            "Kubernetes deploy pipeline automation guide",
            &["kubernetes", "deploy", "pipeline"],
            &["deploy"],
            "org",
            false,
        );
        ce.source = "corp-platform".to_string();
        ce.tier = Some("corp".to_string());
        entries.push(ce);
    }

    write_skill(
        &catalog,
        "team-k8s-canary",
        "Team canary deploy pipeline for kubernetes rollouts",
        &["kubernetes", "deploy"],
        "# Team Canary\n\nTeam rollout steps.",
    );
    let mut team_ce = entry(
        "team-k8s-canary",
        "Team canary deploy pipeline for kubernetes rollouts",
        &["kubernetes", "deploy"],
        &[],
        "org",
        false,
    );
    team_ce.source = "team-infra".to_string();
    team_ce.tier = Some("team".to_string());
    entries.push(team_ce);

    save_manifest(
        &repo,
        &Manifest {
            schema: 1,
            generated_at: 1,
            entries,
        },
    )
    .unwrap();
    skillharbor_site::write_static_artifacts(&repo).unwrap();

    let cfg = ServerConfig {
        catalog_repo: repo,
        root,
        home,
        github_token: None,
        actor: "mcp".to_string(),
    };

    let res =
        ops::op_search_with_tier(&cfg, "kubernetes deploy pipeline", 5, Some("team")).unwrap();
    let results = res["results"].as_array().unwrap();
    assert!(
        results
            .iter()
            .any(|r| r["name"] == "team-k8s-canary" && r["tier"] == "team"),
        "expected team-k8s-canary to be recalled despite >30 corp docs, got: {results:?}"
    );
}

#[test]
fn adopt_preserves_variant_folder_name_and_prunes_lockfile() {
    use skillharbor_core::hash::hash_directory;

    let env = temp_cfg();
    let variant_dir = env
        .cfg
        .catalog_repo
        .join("catalog/_variants/corp-sec--pr-review");
    std::fs::create_dir_all(&variant_dir).unwrap();
    std::fs::write(
        variant_dir.join("SKILL.md"),
        "---\nname: pr-review\ndescription: Corp security PR review variant\nversion: \"1.0.0\"\n---\n\n# Corp Sec PR Review\n\nVariant-specific rules.\n",
    )
    .unwrap();

    write_skill(
        &env.cfg.catalog_repo.join("catalog"),
        "pr-review",
        "Primary PR review",
        &["pr"],
        "# Primary PR Review\n\nPrimary rules.",
    );

    let mut manifest = load_manifest(&env.cfg.catalog_repo).unwrap();
    manifest.entries.push(entry(
        "pr-review",
        "Primary PR review",
        &["pr"],
        &[],
        "org",
        false,
    ));
    let mut variant_entry = entry(
        "pr-review--corp-sec",
        "Corp security PR review variant",
        &["pr"],
        &[],
        "org",
        false,
    );
    variant_entry.path = "catalog/_variants/corp-sec--pr-review".to_string();
    manifest.entries.push(variant_entry);
    save_manifest(&env.cfg.catalog_repo, &manifest).unwrap();

    std::fs::create_dir_all(env.cfg.root.join(".vscode")).unwrap();
    std::fs::write(env.cfg.root.join(".vscode/mcp.json"), "{}\n").unwrap();

    ops::op_install(&env.cfg, "docx", None, None).unwrap();
    ops::op_install(&env.cfg, "pr-review", None, None).unwrap();
    ops::op_install(&env.cfg, "pr-review--corp-sec", None, None).unwrap();

    let lock_before = list_installed(&env.cfg.root).unwrap();
    assert!(lock_before.find("docx").is_some());
    assert!(lock_before.find("pr-review").is_some());
    assert!(lock_before.find("pr-review--corp-sec").is_some());

    let report = adopt_local_skills(&AdoptOptions {
        root: env.cfg.root.clone(),
        home: env.cfg.home.clone(),
        agent: Agent::Every,
        keep: vec!["docx".to_string()],
        include_global: false,
        dry_run: false,
    })
    .unwrap();

    assert!(
        report.adopted.iter().any(|s| s == "pr-review"),
        "missing primary pr-review in {:?}",
        report.adopted
    );
    assert!(
        report.adopted.iter().any(|s| s == "pr-review--corp-sec"),
        "missing variant pr-review--corp-sec in {:?}",
        report.adopted
    );
    assert_eq!(report.kept, vec!["docx".to_string()]);

    let adopted_repo = env.cfg.home.join("adopted");
    let adopted_manifest = load_manifest(&adopted_repo).unwrap();
    let adopted_primary = adopted_manifest
        .entries
        .iter()
        .find(|e| e.name == "pr-review")
        .expect("adopted primary missing");
    let adopted_variant = adopted_manifest
        .entries
        .iter()
        .find(|e| e.name == "pr-review--corp-sec")
        .expect("adopted variant missing");
    assert_eq!(
        adopted_primary.catalog_hash.as_deref(),
        Some(
            hash_directory(&adopted_repo.join("catalog/pr-review"))
                .unwrap()
                .as_str()
        )
    );
    assert_eq!(
        adopted_variant.catalog_hash.as_deref(),
        Some(
            hash_directory(&adopted_repo.join("catalog/pr-review--corp-sec"))
                .unwrap()
                .as_str()
        )
    );

    let lock_after = list_installed(&env.cfg.root).unwrap();
    assert!(
        lock_after.find("docx").is_some(),
        "kept skill docx must stay in lockfile"
    );
    assert!(
        lock_after.find("pr-review").is_none(),
        "adopted primary pr-review should be pruned from lockfile"
    );
    assert!(
        lock_after.find("pr-review--corp-sec").is_none(),
        "adopted variant pr-review--corp-sec should be pruned from lockfile"
    );
}

#[test]
fn server_construction_smoke() {
    let env = temp_cfg();
    let _server = HarborServer::new(env.cfg.clone());
    let _serve = skillharbor_mcp::serve_stdio;
}
