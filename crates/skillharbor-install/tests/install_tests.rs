use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use skillharbor_core::hash::hash_directory;
use skillharbor_core::lock::Scope;
use skillharbor_core::paths::Agent;
use skillharbor_core::source::SourceRef;
use skillharbor_install::registry::resolve_registry_skill;
use skillharbor_install::{
    fetch_skill, install_prepared, install_skill, list_installed, uninstall_skill, InstallError,
    InstallOptions, InstallSource,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

#[allow(dead_code)]
struct HomeGuard {
    prev: Option<OsString>,
    _home: tempfile::TempDir,
    _lock: MutexGuard<'static, ()>,
}

impl Drop for HomeGuard {
    fn drop(&mut self) {
        match &self.prev {
            Some(v) => std::env::set_var("HARBOR_HOME", v),
            None => std::env::remove_var("HARBOR_HOME"),
        }
    }
}

fn isolated_home() -> HomeGuard {
    let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let prev = std::env::var_os("HARBOR_HOME");
    let home = tempfile::tempdir().unwrap();
    std::env::set_var("HARBOR_HOME", home.path());
    HomeGuard {
        prev,
        _home: home,
        _lock: lock,
    }
}

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
}

fn docx_fixture() -> PathBuf {
    fixtures_dir().join("benign").join("docx")
}

fn opts(root: &Path, agent: Agent) -> InstallOptions {
    InstallOptions {
        root: root.to_path_buf(),
        scope: Scope::Project,
        agent,
        audit: Some("allow".into()),
    }
}

fn no_temp_leftovers(dir: &Path) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        for entry in rd.filter_map(|e| e.ok()) {
            let name = entry.file_name().to_string_lossy().into_owned();
            assert!(!name.contains(".tmp-"), "leftover temp entry: {name}");
        }
    }
}

#[test]
fn parses_source_specs() {
    let fixture = docx_fixture();
    match InstallSource::parse(fixture.to_str().unwrap()).unwrap() {
        InstallSource::LocalDir(p) => assert_eq!(p, fixture),
        other => panic!("expected LocalDir, got {other:?}"),
    }
    match InstallSource::parse(&format!("local:{}", fixture.display())).unwrap() {
        InstallSource::LocalDir(p) => assert_eq!(p, fixture),
        other => panic!("expected LocalDir, got {other:?}"),
    }
    assert!(matches!(
        InstallSource::parse("local:/definitely/not/here").unwrap(),
        InstallSource::LocalDir(_)
    ));

    assert_eq!(
        InstallSource::parse("anthropics/skills").unwrap(),
        InstallSource::GitHub {
            repo: "anthropics/skills".into(),
            git_ref: "main".into(),
            subpath: None,
        }
    );
    assert_eq!(
        InstallSource::parse("github:owner/repo").unwrap(),
        InstallSource::GitHub {
            repo: "owner/repo".into(),
            git_ref: "main".into(),
            subpath: None,
        }
    );
    assert_eq!(
        InstallSource::parse("owner/repo@dev:skills/x").unwrap(),
        InstallSource::GitHub {
            repo: "owner/repo".into(),
            git_ref: "dev".into(),
            subpath: Some("skills/x".into()),
        }
    );
    assert_eq!(
        InstallSource::parse("github:owner/repo@v1:skills/x").unwrap(),
        InstallSource::GitHub {
            repo: "owner/repo".into(),
            git_ref: "v1".into(),
            subpath: Some("skills/x".into()),
        }
    );
    assert_eq!(
        InstallSource::parse("owner/repo#skills/docx").unwrap(),
        InstallSource::GitHub {
            repo: "owner/repo".into(),
            git_ref: "main".into(),
            subpath: Some("skills/docx".into()),
        }
    );

    assert_eq!(
        InstallSource::parse("owner/repo@dev:skills/x")
            .unwrap()
            .describe(),
        "github:owner/repo@dev:skills/x"
    );
    assert_eq!(
        InstallSource::parse("owner/repo").unwrap().describe(),
        "github:owner/repo@main"
    );
    assert_eq!(
        InstallSource::parse(&format!("local:{}", fixture.display()))
            .unwrap()
            .describe(),
        format!("local:{}", fixture.display())
    );

    for bad in [
        "",
        "   ",
        "justaname",
        "owner/repo/extra",
        "/repo",
        "owner/",
        "local:",
        "@",
        "github:",
        "owner/repo@",
        "owner/repo@dev:",
        "owner/repo#",
        "owner/repo@bad ref",
        "owner/repo#../escape",
        "owner repo/repo",
    ] {
        assert!(InstallSource::parse(bad).is_err(), "should reject {bad:?}");
    }
}

#[test]
fn fetches_local_dir_and_skill_file() {
    let fixture = docx_fixture();
    let work = tempfile::tempdir().unwrap();
    let fetched = fetch_skill(&InstallSource::LocalDir(fixture.clone()), work.path()).unwrap();
    assert_eq!(fetched.manifest.name, "docx");
    assert_eq!(fetched.dir, fixture);
    assert!(fetched.content_hash.starts_with("sha256:"));
    assert_eq!(fetched.content_hash, hash_directory(&fixture).unwrap());
    assert!(fetched.source_commit.is_none());
    assert!(matches!(fetched.source, SourceRef::Local { .. }));

    let from_file = fetch_skill(
        &InstallSource::LocalDir(fixture.join("SKILL.md")),
        work.path(),
    )
    .unwrap();
    assert_eq!(from_file.dir, fixture);
    assert_eq!(from_file.content_hash, fetched.content_hash);

    let missing = fetch_skill(
        &InstallSource::LocalDir(work.path().join("nope")),
        work.path(),
    );
    assert!(missing.is_err());
}

#[test]
fn installs_local_skill_for_all_agents() {
    let _env = isolated_home();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let fetched = fetch_skill(
        &InstallSource::LocalDir(docx_fixture()),
        &tmp.path().join("work"),
    )
    .unwrap();

    let result = install_prepared(&fetched, &opts(root, Agent::All)).unwrap();
    assert_eq!(result.name, "docx");
    assert!(!result.replaced);
    assert_eq!(result.installed_paths.len(), 2);
    assert_eq!(result.content_hash, fetched.content_hash);

    for dir in [
        root.join(".claude").join("skills").join("docx"),
        root.join(".agents").join("skills").join("docx"),
    ] {
        assert!(dir.join("SKILL.md").is_file(), "missing {}", dir.display());
        assert_eq!(hash_directory(&dir).unwrap(), fetched.content_hash);
    }

    let lock = list_installed(root).unwrap();
    assert_eq!(lock.skills.len(), 1);
    let entry = lock.find("docx").unwrap();
    assert_eq!(entry.name, "docx");
    assert_eq!(entry.installed_path, ".claude/skills/docx");
    assert_eq!(entry.content_hash, fetched.content_hash);
    assert!(entry.content_hash.starts_with("sha256:"));
    assert_eq!(entry.audit.as_deref(), Some("allow"));
    assert_eq!(entry.scope, Scope::Project);
    assert_eq!(entry.agent, "all");
    assert!(matches!(entry.source, SourceRef::Local { .. }));
}

#[test]
fn installs_for_claude_only() {
    let _env = isolated_home();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let result = install_skill(
        &InstallSource::LocalDir(docx_fixture()),
        &opts(root, Agent::Claude),
    )
    .unwrap();
    assert_eq!(result.installed_paths.len(), 1);
    assert!(root
        .join(".claude")
        .join("skills")
        .join("docx")
        .join("SKILL.md")
        .is_file());
    assert!(!root.join(".agents").join("skills").join("docx").exists());
    let lock = list_installed(root).unwrap();
    assert_eq!(lock.find("docx").unwrap().agent, "claude");
    no_temp_leftovers(&root.join(".claude").join("skills"));
}

#[test]
fn reinstall_replaces_and_keeps_single_lock_entry() {
    let _env = isolated_home();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let o = opts(root, Agent::All);
    let source = InstallSource::LocalDir(docx_fixture());

    let first = install_skill(&source, &o).unwrap();
    assert!(!first.replaced);

    let stale = root
        .join(".claude")
        .join("skills")
        .join("docx")
        .join("stale.txt");
    std::fs::write(&stale, "old content").unwrap();

    let second = install_skill(&source, &o).unwrap();
    assert!(second.replaced);
    assert_eq!(second.content_hash, first.content_hash);
    assert!(!stale.exists(), "stale file should be replaced");
    assert!(root
        .join(".claude")
        .join("skills")
        .join("docx")
        .join("SKILL.md")
        .is_file());

    let lock = list_installed(root).unwrap();
    assert_eq!(lock.skills.len(), 1);
    assert_eq!(lock.find("docx").unwrap().content_hash, first.content_hash);
    no_temp_leftovers(&root.join(".claude").join("skills"));
    no_temp_leftovers(&root.join(".agents").join("skills"));
}

#[test]
fn uninstalls_dirs_and_lock_entry() {
    let _env = isolated_home();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let o = opts(root, Agent::All);
    let source = InstallSource::LocalDir(docx_fixture());

    install_skill(&source, &o).unwrap();
    let removed = uninstall_skill("docx", root, Scope::Project).unwrap();
    assert_eq!(removed.name, "docx");
    assert!(!root.join(".claude").join("skills").join("docx").exists());
    assert!(!root.join(".agents").join("skills").join("docx").exists());
    let lock = list_installed(root).unwrap();
    assert!(lock.find("docx").is_none());

    let second = uninstall_skill("docx", root, Scope::Project);
    assert!(second.is_err());

    install_skill(&source, &o).unwrap();
    let err = uninstall_skill("docx", root, Scope::Global).expect_err("scope mismatch must fail");
    assert!(err.to_string().contains("scope"), "unexpected: {err}");
    assert!(list_installed(root).unwrap().find("docx").is_some());
}

#[test]
fn install_fails_when_target_is_a_file() {
    let _env = isolated_home();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let skills_dir = root.join(".claude").join("skills");
    std::fs::create_dir_all(&skills_dir).unwrap();
    let blocker = skills_dir.join("docx");
    std::fs::write(&blocker, "not a directory").unwrap();

    let err = install_skill(
        &InstallSource::LocalDir(docx_fixture()),
        &opts(root, Agent::All),
    )
    .expect_err("install must fail");
    assert!(
        matches!(err, InstallError::TargetConflict(_)),
        "got {err:?}"
    );
    assert!(blocker.is_file(), "blocking file must be preserved");
    assert!(!root.join(".agents").join("skills").join("docx").exists());
    assert!(list_installed(root).unwrap().find("docx").is_none());
    assert!(!root.join("skills-lock.json").exists());
    no_temp_leftovers(&skills_dir);
    no_temp_leftovers(&root.join(".agents").join("skills"));
}

#[test]
fn install_fails_on_second_target_without_partial_install() {
    let _env = isolated_home();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let agents_skills = root.join(".agents").join("skills");
    std::fs::create_dir_all(&agents_skills).unwrap();
    let blocker = agents_skills.join("docx");
    std::fs::write(&blocker, "not a directory").unwrap();

    let res = install_skill(
        &InstallSource::LocalDir(docx_fixture()),
        &opts(root, Agent::All),
    );
    assert!(matches!(res, Err(InstallError::TargetConflict(_))));
    assert!(!root.join(".claude").join("skills").join("docx").exists());
    assert!(list_installed(root).unwrap().find("docx").is_none());
    no_temp_leftovers(&root.join(".claude").join("skills"));
    no_temp_leftovers(&agents_skills);
}

#[test]
fn detects_modified_installed_content() {
    let _env = isolated_home();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let result = install_skill(
        &InstallSource::LocalDir(docx_fixture()),
        &opts(root, Agent::Claude),
    )
    .unwrap();

    let lock = list_installed(root).unwrap();
    let entry = lock.find("docx").unwrap();
    assert_eq!(entry.content_hash, result.content_hash);

    let installed = root.join(".claude").join("skills").join("docx");
    assert_eq!(hash_directory(&installed).unwrap(), entry.content_hash);

    let skill_md = installed.join("SKILL.md");
    let mut content = std::fs::read_to_string(&skill_md).unwrap();
    content.push_str("\n# tampered\n");
    std::fs::write(&skill_md, content).unwrap();

    let after = hash_directory(&installed).unwrap();
    assert_ne!(after, entry.content_hash);
}

#[test]
fn resolves_registry_skill_from_library() {
    let tmp = tempfile::tempdir().unwrap();
    let library = tmp.path().join("library");

    assert!(resolve_registry_skill("docx", &library).is_err());

    let dir = library.join("docx");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        "---\nname: docx\ndescription: docx skill\n---\nbody\n",
    )
    .unwrap();

    let resolved = resolve_registry_skill("docx", &library).unwrap();
    assert_eq!(resolved, dir);
    assert!(resolve_registry_skill("missing", &library).is_err());
    assert!(resolve_registry_skill("../escape", &library).is_err());

    let fetched = fetch_skill(&InstallSource::LocalDir(resolved), tmp.path()).unwrap();
    assert_eq!(fetched.manifest.name, "docx");
}
