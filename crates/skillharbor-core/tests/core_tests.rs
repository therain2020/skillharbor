use std::path::PathBuf;

use skillharbor_core::hash::{hash_directory, sha256_hex, sha256_prefixed};
use skillharbor_core::lock::{LockedSkill, Lockfile, Scope};
use skillharbor_core::manifest::SkillManifest;
use skillharbor_core::redact::{redact, redact_json};
use skillharbor_core::source::SourceRef;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
}

#[test]
fn parses_list_style_frontmatter() {
    let p = fixtures_dir().join("benign").join("changelog-writer");
    let m = SkillManifest::from_path(&p).unwrap();
    assert_eq!(m.name, "changelog-writer");
    assert_eq!(m.version.as_deref(), Some("1.2.0"));
    assert_eq!(m.allowed_tools, vec!["Read", "Write", "Bash(git log:*)"]);
    assert_eq!(m.triggers, vec!["changelog", "release notes"]);
    assert!(m.description.contains("changelog"));
    assert!(m.body.contains("git log"));
    assert!(!m.permissions.network);
}

#[test]
fn parses_string_style_allowed_tools_and_permissions() {
    let p = fixtures_dir()
        .join("benign")
        .join("frontend-design")
        .join("SKILL.md");
    let m = SkillManifest::from_path(&p).unwrap();
    assert_eq!(m.name, "frontend-design");
    assert_eq!(m.allowed_tools, vec!["Read", "Write", "Edit"]);

    let p = fixtures_dir().join("benign").join("docx");
    let m = SkillManifest::from_path(&p).unwrap();
    assert_eq!(m.permissions.exec, vec!["python"]);
    assert_eq!(m.permissions.fs, vec!["*.docx"]);
    assert!(!m.permissions.network);
}

#[test]
fn rejects_missing_frontmatter() {
    let p = fixtures_dir().join("invalid").join("no-frontmatter");
    assert!(SkillManifest::from_path(&p).is_err());
}

#[test]
fn rejects_bad_names() {
    for name in ["BadName", "-leading", "trailing-", "double--dash", ""] {
        let md = format!("---\nname: \"{name}\"\ndescription: x\n---\nbody\n");
        assert!(
            SkillManifest::parse_str(&md).is_err(),
            "should reject {name:?}"
        );
    }
}

#[test]
fn rejects_unterminated_frontmatter() {
    let md = "---\nname: abc\ndescription: x\n";
    assert!(SkillManifest::parse_str(md).is_err());
}

#[test]
fn hashes_are_deterministic_and_content_sensitive() {
    let dir = fixtures_dir().join("benign").join("docx");
    let h1 = hash_directory(&dir).unwrap();
    let h2 = hash_directory(&dir).unwrap();
    assert_eq!(h1, h2);
    assert!(h1.starts_with("sha256:"));
    assert_eq!(h1.len(), "sha256:".len() + 64);

    let other = fixtures_dir().join("benign").join("frontend-design");
    assert_ne!(h1, hash_directory(&other).unwrap());

    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert!(sha256_prefixed(b"abc").starts_with("sha256:"));
}

#[test]
fn lockfile_roundtrip_and_upsert() {
    let dir = std::env::temp_dir().join(format!("skillharbor-core-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("skills-lock.json");

    let mut lock = Lockfile::load(&path).unwrap();
    assert_eq!(lock.version, 1);
    assert!(lock.skills.is_empty());

    let entry = LockedSkill {
        name: "docx".into(),
        source: SourceRef::GitHub {
            repo: "anthropics/skills".into(),
            git_ref: "main".into(),
            subpath: Some("skills/docx".into()),
        },
        scope: Scope::Project,
        agent: "claude".into(),
        installed_path: ".claude/skills/docx".into(),
        content_hash: "sha256:abc".into(),
        source_ref: Some("deadbeef".into()),
        installed_at: 1,
        signature: None,
        audit: Some("allow".into()),
    };
    assert!(lock.upsert(entry).is_none());
    lock.save(&path).unwrap();

    let loaded = Lockfile::load(&path).unwrap();
    assert_eq!(
        loaded.find("docx").unwrap().installed_path,
        ".claude/skills/docx"
    );
    assert_eq!(loaded.version, 1);

    let mut loaded = loaded;
    let replaced = loaded.remove("docx").unwrap();
    assert_eq!(replaced.name, "docx");
    assert!(loaded.find("docx").is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn redacts_common_secret_shapes() {
    let text = "token sk-abcdefghijklmnopqrstuvwxyz and AKIAABCDEFGHIJKLMNOP";
    let out = redact(text);
    assert!(out.contains("[REDACTED:openai-key]"));
    assert!(out.contains("[REDACTED:aws-key]"));
    assert!(!out.contains("abcdefghijklmnop"));
    assert!(!out.contains("AKIAABCDEFGHIJKLMNOP"));

    let j = serde_json::json!({ "note": "ghp_1234567890abcdefghijklmnop", "n": 1 });
    let r = redact_json(&j);
    assert!(r["note"]
        .as_str()
        .unwrap()
        .contains("[REDACTED:github-token]"));
    assert_eq!(r["n"], 1);
}

#[test]
fn resolves_ghe_hosts_and_tarball_urls() {
    use skillharbor_core::github::{github_api_base, github_raw_base, github_tarball_url};

    assert_eq!(
        github_api_base(Some("github.com")),
        "https://api.github.com"
    );
    assert_eq!(
        github_api_base(Some("github.internal.corp")),
        "https://github.internal.corp/api/v3"
    );
    assert_eq!(
        github_raw_base(Some("github.internal.corp")),
        "https://github.internal.corp/raw"
    );
    assert_eq!(
        github_tarball_url(Some("github.internal.corp"), "org/skills", "main"),
        "https://github.internal.corp/api/v3/repos/org/skills/tarball/main"
    );
}

#[test]
fn checks_environment_compatibility_for_proxy_linux() {
    use skillharbor_core::env::{check_compatibility, EnvironmentSpec, HostEnvironment};

    let host = HostEnvironment {
        os: "linux".into(),
        has_python3: false,
        has_node: false,
        network_mode: "proxy-whitelist".into(),
        proxy: Some("HTTPS_PROXY=http://proxy.corp:8080".into()),
    };

    let ok_spec = EnvironmentSpec {
        runtime: Some("prompt-only".into()),
        network: Some("offline".into()),
        os: vec!["linux".into(), "windows".into()],
    };
    assert!(check_compatibility(&ok_spec, &host).compatible);

    let bad_spec = EnvironmentSpec {
        runtime: Some("python3".into()),
        network: Some("internet".into()),
        os: vec!["macos".into()],
    };
    let report = check_compatibility(&bad_spec, &host);
    assert!(!report.compatible);
    assert_eq!(report.blockers.len(), 3);
}

#[test]
fn supports_copilot_opencode_and_every_agent_adapters() {
    use skillharbor_core::paths::{skill_target_dirs, Agent};

    let root = std::path::Path::new("/tmp/proj");
    assert_eq!(Agent::parse("copilot"), Some(Agent::Copilot));
    assert_eq!(Agent::parse("opencode"), Some(Agent::OpenCode));
    assert_eq!(Agent::parse("every"), Some(Agent::Every));
    assert_eq!(Agent::parse("skillharbor"), Some(Agent::Every));
    assert_eq!(
        skill_target_dirs(root, Agent::Copilot),
        vec![root.join(".github").join("skills")]
    );
    assert_eq!(
        skill_target_dirs(root, Agent::OpenCode),
        vec![root.join(".opencode").join("skills")]
    );
    assert_eq!(skill_target_dirs(root, Agent::Every).len(), 4);
}
