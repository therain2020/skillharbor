use std::path::{Path, PathBuf};

use skillharbor_core::hash::hash_directory;
use skillharbor_core::source::SourceRef;
use skillharbor_install::publish::{publish_skill, registry_list, resolve_private_skill};
use skillharbor_install::sources::{
    add_source, default_registry_root, fetch_with_sources, load_sources, parse_extended_spec,
    remove_source, save_sources, source_ref_is_private, SourceConfig, SourceEntry,
};
use skillharbor_install::{InstallError, InstallSource};

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures")
}

fn docx_fixture() -> PathBuf {
    fixtures_dir().join("benign").join("docx")
}

fn write_skill(dir: &Path, name: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        format!("---\nname: {name}\ndescription: {name} skill\n---\nbody\n"),
    )
    .unwrap();
}

#[test]
fn sources_config_roundtrip() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("sources.json");

    let missing = load_sources(&path).unwrap();
    assert_eq!(missing, SourceConfig::default());
    assert!(missing.sources.is_empty());

    let added = add_source(&path, "mycorp", "local", "/tmp/skills").unwrap();
    assert_eq!(
        added,
        SourceEntry {
            name: "mycorp".into(),
            kind: "local".into(),
            location: "/tmp/skills".into(),
        }
    );

    let cfg = load_sources(&path).unwrap();
    assert_eq!(cfg.sources, vec![added.clone()]);

    let replaced = add_source(&path, "mycorp", "github", "acme/skills").unwrap();
    let cfg = load_sources(&path).unwrap();
    assert_eq!(cfg.sources.len(), 1);
    assert_eq!(cfg.sources[0], replaced);
    assert_eq!(replaced.kind, "github");

    add_source(&path, "other", "private", "/tmp/priv").unwrap();
    assert_eq!(load_sources(&path).unwrap().sources.len(), 2);

    let removed = remove_source(&path, "mycorp").unwrap();
    assert_eq!(removed.name, "mycorp");
    let cfg = load_sources(&path).unwrap();
    assert_eq!(cfg.sources.len(), 1);
    assert_eq!(cfg.sources[0].name, "other");

    assert!(remove_source(&path, "mycorp").is_err());

    for (name, kind, location) in [
        ("Bad_Name", "local", "/x"),
        ("-bad", "local", "/x"),
        ("ok", "gitlab", "/x"),
        ("ok", "local", "  "),
        ("", "local", "/x"),
    ] {
        assert!(
            add_source(&path, name, kind, location).is_err(),
            "should reject ({name:?}, {kind:?}, {location:?})"
        );
    }

    save_sources(&path, &SourceConfig::default()).unwrap();
    assert!(load_sources(&path).unwrap().sources.is_empty());
}

#[test]
fn parses_extended_specs() {
    let tmp = tempfile::tempdir().unwrap();
    let registry = tmp.path().join("registry");
    write_skill(&registry.join("skills").join("docx"), "docx");

    let empty = SourceConfig::default();

    assert_eq!(
        parse_extended_spec("skills-sh:owner/repo#docx", &empty, &registry).unwrap(),
        InstallSource::GitHub {
            repo: "owner/repo".into(),
            git_ref: "main".into(),
            subpath: Some("docx".into()),
        }
    );
    assert_eq!(
        parse_extended_spec("skills-sh:owner/repo@dev#skills/docx", &empty, &registry).unwrap(),
        InstallSource::GitHub {
            repo: "owner/repo".into(),
            git_ref: "dev".into(),
            subpath: Some("skills/docx".into()),
        }
    );
    assert_eq!(
        parse_extended_spec("skills-sh:owner/repo", &empty, &registry).unwrap(),
        InstallSource::GitHub {
            repo: "owner/repo".into(),
            git_ref: "main".into(),
            subpath: None,
        }
    );

    assert_eq!(
        parse_extended_spec("private:docx", &empty, &registry).unwrap(),
        InstallSource::LocalDir(registry.join("skills").join("docx"))
    );
    assert!(matches!(
        parse_extended_spec("private:missing", &empty, &registry),
        Err(InstallError::NoSkillFound(_))
    ));

    let local_root = tmp.path().join("locals");
    write_skill(&local_root.join("beta"), "beta");
    let gh_root = tmp.path().join("gh");
    write_skill(&gh_root.join("skills").join("gamma"), "gamma");

    let cfg = SourceConfig {
        sources: vec![
            SourceEntry {
                name: "mycorp".into(),
                kind: "local".into(),
                location: local_root.to_string_lossy().into_owned(),
            },
            SourceEntry {
                name: "corp-gh".into(),
                kind: "github".into(),
                location: "acme/skills".into(),
            },
        ],
    };

    assert_eq!(
        parse_extended_spec("src:mycorp/beta", &cfg, &registry).unwrap(),
        InstallSource::LocalDir(local_root.join("beta"))
    );
    assert_eq!(
        parse_extended_spec("src:mycorp", &cfg, &registry).unwrap(),
        InstallSource::LocalDir(local_root.clone())
    );
    assert_eq!(
        parse_extended_spec("src:corp-gh", &cfg, &registry).unwrap(),
        InstallSource::GitHub {
            repo: "acme/skills".into(),
            git_ref: "main".into(),
            subpath: None,
        }
    );
    assert_eq!(
        parse_extended_spec("src:corp-gh/gamma", &cfg, &registry).unwrap(),
        InstallSource::GitHub {
            repo: "acme/skills".into(),
            git_ref: "main".into(),
            subpath: Some("gamma".into()),
        }
    );
    assert!(matches!(
        parse_extended_spec("src:nope/skill", &cfg, &registry),
        Err(InstallError::InvalidSource(_))
    ));

    let fixture = docx_fixture();
    assert_eq!(
        parse_extended_spec(fixture.to_str().unwrap(), &empty, &registry).unwrap(),
        InstallSource::LocalDir(fixture)
    );
    assert_eq!(
        parse_extended_spec("owner/repo#docx", &empty, &registry).unwrap(),
        InstallSource::GitHub {
            repo: "owner/repo".into(),
            git_ref: "main".into(),
            subpath: Some("docx".into()),
        }
    );
    assert!(parse_extended_spec("", &empty, &registry).is_err());
}

#[test]
fn publishes_to_private_registry() {
    let tmp = tempfile::tempdir().unwrap();
    let registry = tmp.path().join("registry");
    let fixture = docx_fixture();
    let expected_hash = hash_directory(&fixture).unwrap();

    assert!(registry_list(&registry).unwrap().skills.is_empty());
    assert!(publish_skill(&tmp.path().join("does-not-exist"), &registry).is_err());

    let entry = publish_skill(&fixture, &registry).unwrap();
    assert_eq!(entry.name, "docx");
    assert_eq!(entry.content_hash, expected_hash);
    assert_eq!(entry.version.as_deref(), Some("0.9.1"));
    assert!(entry.description.is_some());
    assert!(entry.published_at > 0);

    assert!(registry
        .join("skills")
        .join("docx")
        .join("SKILL.md")
        .is_file());
    assert!(registry.join("index.json").is_file());

    let index = registry_list(&registry).unwrap();
    assert_eq!(index.version, 1);
    assert_eq!(index.skills, vec![entry.clone()]);

    let dir = resolve_private_skill("docx", &registry).unwrap();
    assert_eq!(dir, registry.join("skills").join("docx"));
    assert_eq!(hash_directory(&dir).unwrap(), expected_hash);
    assert!(resolve_private_skill("missing", &registry).is_err());
    assert!(resolve_private_skill("../escape", &registry).is_err());

    let again = publish_skill(&fixture, &registry).unwrap();
    assert_eq!(again.name, "docx");
    assert_eq!(again.content_hash, expected_hash);
    let index = registry_list(&registry).unwrap();
    assert_eq!(index.skills.len(), 1);
    assert_eq!(index.skills[0].name, "docx");

    let skills_dir = registry.join("skills");
    for e in std::fs::read_dir(&skills_dir)
        .unwrap()
        .filter_map(|e| e.ok())
    {
        let n = e.file_name().to_string_lossy().into_owned();
        assert!(!n.contains(".tmp-"), "leftover temp entry: {n}");
        assert!(!n.contains(".old-"), "leftover old entry: {n}");
    }
}

#[test]
fn fetches_private_registry_skill() {
    let tmp = tempfile::tempdir().unwrap();
    let registry = tmp.path().join("registry");
    publish_skill(&docx_fixture(), &registry).unwrap();
    let work = tmp.path().join("work");

    let fetched =
        fetch_with_sources("private:docx", &work, &SourceConfig::default(), &registry).unwrap();
    assert_eq!(fetched.manifest.name, "docx");
    assert_eq!(
        fetched.source,
        SourceRef::Registry {
            name: "docx".into(),
            registry: Some("private".into()),
        }
    );
    assert!(source_ref_is_private(&fetched.source));
    assert!(fetched.content_hash.starts_with("sha256:"));
    assert!(fetched.source_commit.is_none());

    assert!(fetch_with_sources(
        "private:missing",
        &work,
        &SourceConfig::default(),
        &registry,
    )
    .is_err());
    assert!(!default_registry_root().as_os_str().is_empty());
}

#[test]
fn fetches_from_local_named_source() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join("mycorp-skills");
    write_skill(&base.join("skills").join("alpha"), "alpha");
    write_skill(&base.join("skills").join("beta"), "beta");

    let cfg_path = tmp.path().join("sources.json");
    add_source(&cfg_path, "mycorp", "local", base.to_str().unwrap()).unwrap();
    let cfg = load_sources(&cfg_path).unwrap();

    let work = tmp.path().join("work");
    let registry = tmp.path().join("registry");
    let fetched = fetch_with_sources("src:mycorp/beta", &work, &cfg, &registry).unwrap();
    assert_eq!(fetched.manifest.name, "beta");
    assert_eq!(fetched.dir, base.join("skills").join("beta"));
    assert!(matches!(fetched.source, SourceRef::Local { .. }));
    assert!(fetched.content_hash.starts_with("sha256:"));

    let fetched = fetch_with_sources("src:mycorp/alpha", &work, &cfg, &registry).unwrap();
    assert_eq!(fetched.manifest.name, "alpha");
}
