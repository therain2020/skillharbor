use std::fs;
use std::path::Path;

use skillharbor_catalog::*;
use tempfile::TempDir;

fn write_skill(root: &Path, rel: &str, name: &str, desc: &str) {
    let dir = root.join(rel);
    fs::create_dir_all(&dir).unwrap();
    let content = format!(
        "---\nname: {name}\ndescription: {desc}\nversion: 0.1.0\nlicense: MIT\ntriggers:\n  - {name}\n---\n# {name}\n\n{desc} body line 1.\nBody line 2.\n"
    );
    fs::write(dir.join("SKILL.md"), content).unwrap();
}

fn dir_source(name: &str, location: &Path) -> SourceEntry {
    SourceEntry {
        name: name.to_string(),
        kind: "dir".to_string(),
        location: location.to_string_lossy().to_string(),
        subpath: None,
        branch: "main".to_string(),
        visibility: "org".to_string(),
        team: Some(name.to_string()),
        tier: None,
        on_change: "commit".to_string(),
    }
}

fn cfg_with(sources: Vec<SourceEntry>) -> SourceConfig {
    SourceConfig { sources }
}

fn write_body_skill(root: &Path, rel: &str, name: &str, desc: &str, marker: &str) {
    let dir = root.join(rel);
    fs::create_dir_all(&dir).unwrap();
    let content = format!(
        "---\nname: {name}\ndescription: {desc}\nversion: 0.1.0\nlicense: MIT\ntriggers:\n  - {name}\n---\n# {name}\n\n{marker}\n"
    );
    fs::write(dir.join("SKILL.md"), content).unwrap();
}

fn restricted_source(name: &str, location: &Path) -> SourceEntry {
    SourceEntry {
        visibility: "restricted".to_string(),
        ..dir_source(name, location)
    }
}

fn read_json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn sources_add_list_remove_roundtrip() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("sources.yaml");

    assert!(load_sources(&path).unwrap().sources.is_empty());

    let entry = dir_source("team-a", Path::new("D:/repos/team-a"));
    let invalid_name = SourceEntry {
        name: "Bad Name".to_string(),
        ..entry.clone()
    };
    assert!(add_source(&path, invalid_name).is_err());
    let invalid_kind = SourceEntry {
        kind: "ftp".to_string(),
        ..entry.clone()
    };
    assert!(add_source(&path, invalid_kind).is_err());
    let invalid_change = SourceEntry {
        on_change: "whenever".to_string(),
        ..entry.clone()
    };
    assert!(add_source(&path, invalid_change).is_err());
    let invalid_gh = SourceEntry {
        name: "gh".to_string(),
        kind: "github".to_string(),
        location: "not-owner-repo".to_string(),
        ..entry.clone()
    };
    assert!(add_source(&path, invalid_gh).is_err());

    let added = add_source(&path, entry.clone()).unwrap();
    assert_eq!(added, entry);
    let loaded = load_sources(&path).unwrap();
    assert_eq!(loaded.sources, vec![entry.clone()]);

    let mut replacement = entry.clone();
    replacement.location = "D:/repos/team-a-v2".to_string();
    add_source(&path, replacement.clone()).unwrap();
    let loaded = load_sources(&path).unwrap();
    assert_eq!(loaded.sources.len(), 1);
    assert_eq!(loaded.sources[0], replacement);

    let removed = remove_source(&path, "team-a").unwrap();
    assert_eq!(removed.name, "team-a");
    assert!(load_sources(&path).unwrap().sources.is_empty());
    assert!(matches!(
        remove_source(&path, "team-a"),
        Err(CatalogError::SourceNotFound(_))
    ));

    let cfg = cfg_with(vec![entry]);
    save_sources(&path, &cfg).unwrap();
    assert_eq!(load_sources(&path).unwrap(), cfg);

    fs::write(&path, "  \n").unwrap();
    assert!(load_sources(&path).unwrap().sources.is_empty());
    fs::write(&path, "# only comments\n").unwrap();
    assert!(load_sources(&path).unwrap().sources.is_empty());
}

#[test]
fn dir_sync_plan_and_apply_lifecycle() {
    let repo = TempDir::new().unwrap();
    let src = TempDir::new().unwrap();
    write_skill(src.path(), "alpha", "alpha", "Alpha skill");
    write_skill(src.path(), "beta", "beta", "Beta skill");
    write_skill(src.path(), "gamma", "gamma", "Gamma skill");

    let cfg = cfg_with(vec![dir_source("team-a", src.path())]);
    let opts = SyncOptions::new(repo.path().to_path_buf());

    let plan = plan_sync(&cfg, &opts).unwrap();
    assert!(plan.skipped_sources.is_empty());
    assert_eq!(plan.changes.iter().filter(|c| c.kind == "added").count(), 3);
    assert!(plan.conflicts.is_empty());

    let stats = apply_sync(&cfg, &plan, &opts).unwrap();
    assert_eq!(stats.added, 3);
    assert_eq!(stats.manifest_entries, 3);
    for name in ["alpha", "beta", "gamma"] {
        let dir = repo.path().join("catalog").join(name);
        assert!(
            dir.join("SKILL.md").is_file(),
            "missing SKILL.md for {name}"
        );
        assert!(
            dir.join("meta.json").is_file(),
            "missing meta.json for {name}"
        );
    }
    let manifest = load_manifest(repo.path()).unwrap();
    assert_eq!(manifest.entries.len(), 3);
    assert!(manifest
        .entries
        .iter()
        .all(|e| e.path == format!("catalog/{}", e.name) && !e.deprecated));
    assert!(manifest.entries.iter().all(|e| e.source == "team-a"));
    assert!(manifest
        .entries
        .iter()
        .all(|e| e.content_hash.starts_with("sha256:")));

    let plan2 = plan_sync(&cfg, &opts).unwrap();
    assert_eq!(plan2.changes.len(), 3);
    assert!(plan2.changes.iter().all(|c| c.kind == "unchanged"));

    fs::write(repo.path().join("sync-plan.json"), "placeholder").unwrap();
    let stats2 = apply_sync(&cfg, &plan2, &opts).unwrap();
    assert_eq!(
        stats2.added + stats2.changed + stats2.renamed + stats2.removed,
        0
    );
    let saved_plan: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(repo.path().join("sync-plan.json")).unwrap())
            .unwrap();
    assert!(saved_plan["changes"].is_array());

    let alpha_md = src.path().join("alpha").join("SKILL.md");
    let mut text = fs::read_to_string(&alpha_md).unwrap();
    text.push_str("Extra appended line.\n");
    fs::write(&alpha_md, text).unwrap();
    write_skill(src.path(), "delta", "delta", "Delta skill");
    fs::remove_dir_all(src.path().join("gamma")).unwrap();

    let plan3 = plan_sync(&cfg, &opts).unwrap();
    let changed: Vec<&SkillChange> = plan3
        .changes
        .iter()
        .filter(|c| c.kind == "changed")
        .collect();
    assert_eq!(changed.len(), 1);
    assert_eq!(changed[0].name, "alpha");
    assert!(changed[0].files_changed >= 1);
    assert!(changed[0].lines_added >= 1);
    assert!(changed[0].diff_summary.contains("SKILL.md"));
    assert_eq!(
        plan3.changes.iter().filter(|c| c.kind == "added").count(),
        1
    );
    assert_eq!(
        plan3.changes.iter().filter(|c| c.kind == "removed").count(),
        1
    );

    let stats3 = apply_sync(&cfg, &plan3, &opts).unwrap();
    assert_eq!(stats3.added, 1);
    assert_eq!(stats3.changed, 1);
    assert_eq!(stats3.removed, 1);
    assert!(!repo.path().join("catalog").join("gamma").exists());
    let manifest3 = load_manifest(repo.path()).unwrap();
    assert_eq!(manifest3.entries.len(), 3);
    assert!(manifest3.entries.iter().all(|e| e.name != "gamma"));
    let deprecated = load_deprecated(repo.path()).unwrap();
    assert!(deprecated.deprecated.iter().any(|d| d.name == "gamma"));

    let old_dir = src.path().join("delta");
    let new_dir = src.path().join("epsilon");
    fs::rename(&old_dir, &new_dir).unwrap();
    let md = new_dir.join("SKILL.md");
    let renamed_text = fs::read_to_string(&md)
        .unwrap()
        .replace("name: delta", "name: epsilon");
    fs::write(&md, renamed_text).unwrap();

    let plan4 = plan_sync(&cfg, &opts).unwrap();
    let renamed: Vec<&SkillChange> = plan4
        .changes
        .iter()
        .filter(|c| c.kind == "renamed")
        .collect();
    assert_eq!(renamed.len(), 1);
    assert_eq!(renamed[0].name, "epsilon");
    assert_eq!(renamed[0].renamed_from.as_deref(), Some("delta"));
    assert_eq!(
        plan4.changes.iter().filter(|c| c.kind == "removed").count(),
        0
    );
    assert_eq!(
        plan4.changes.iter().filter(|c| c.kind == "added").count(),
        0
    );

    let stats4 = apply_sync(&cfg, &plan4, &opts).unwrap();
    assert_eq!(stats4.renamed, 1);
    assert!(!repo.path().join("catalog").join("delta").exists());
    assert!(repo
        .path()
        .join("catalog")
        .join("epsilon")
        .join("SKILL.md")
        .is_file());
    let manifest4 = load_manifest(repo.path()).unwrap();
    assert!(manifest4.entries.iter().all(|e| e.name != "delta"));
    assert!(manifest4.entries.iter().any(|e| e.name == "epsilon"));
}

#[test]
fn conflicts_recommendation_and_variants() {
    let repo = TempDir::new().unwrap();
    let src_a = TempDir::new().unwrap();
    let src_b = TempDir::new().unwrap();
    write_skill(src_a.path(), "shared", "shared", "Shared skill from A");
    write_skill(src_a.path(), "only-a", "only-a", "Only A");
    write_skill(src_b.path(), "shared", "shared", "Shared skill from B");
    write_skill(src_b.path(), "only-b", "only-b", "Only B");

    let cfg = cfg_with(vec![
        dir_source("first", src_a.path()),
        dir_source("second", src_b.path()),
    ]);
    let opts = SyncOptions::new(repo.path().to_path_buf());

    let plan = plan_sync(&cfg, &opts).unwrap();
    assert_eq!(plan.conflicts.len(), 1);
    let conflict = &plan.conflicts[0];
    assert_eq!(conflict.name, "shared");
    assert_eq!(conflict.recommended.as_deref(), Some("first"));
    assert_eq!(conflict.entries.len(), 2);

    let stats = apply_sync(&cfg, &plan, &opts).unwrap();
    assert_eq!(stats.conflicts, 1);

    let catalog_md = fs::read_to_string(repo.path().join("catalog/shared/SKILL.md")).unwrap();
    assert!(catalog_md.contains("from A"));
    let variant = repo.path().join("catalog/_variants/second--shared");
    assert!(variant.join("SKILL.md").is_file());
    assert!(fs::read_to_string(variant.join("SKILL.md"))
        .unwrap()
        .contains("from B"));

    let conflicts = load_conflicts(repo.path()).unwrap();
    assert_eq!(conflicts.conflicts.len(), 1);
    let variant_paths = conflicts.conflicts[0].variant_paths.as_ref().unwrap();
    assert!(!variant_paths.is_empty());
    assert!(repo.path().join(&variant_paths[0]).is_dir());

    let manifest = load_manifest(repo.path()).unwrap();
    assert_eq!(manifest.entries.len(), 4);
    let shared = manifest
        .entries
        .iter()
        .find(|e| e.name == "shared")
        .unwrap();
    assert_eq!(shared.source, "first");
    assert_eq!(shared.path, "catalog/shared");
    assert_eq!(shared.tier.as_deref(), Some("team"));
    let shared_variant = manifest
        .entries
        .iter()
        .find(|e| e.name == "shared--second")
        .unwrap();
    assert_eq!(shared_variant.source, "second");
    assert_eq!(shared_variant.path, "catalog/_variants/second--shared");
    assert_eq!(shared_variant.tier.as_deref(), Some("team"));
    assert_eq!(shared_variant.visibility, "org");
    assert!(repo.path().join("catalog/only-a/meta.json").is_file());
    assert!(repo.path().join("catalog/only-b/meta.json").is_file());

    let plan2 = plan_sync(&cfg, &opts).unwrap();
    assert!(
        plan2.changes.iter().all(|c| c.kind == "unchanged"),
        "expected idempotent plan after conflict sync, got: {:?}",
        plan2.changes
    );
}

#[test]
fn github_offline_skip_and_pr_body() {
    let repo = TempDir::new().unwrap();
    let index = repo.path().join("catalog/_index");
    fs::create_dir_all(&index).unwrap();
    fs::write(
        index.join("sources_state.json"),
        r#"{"gh": {"last_commit": "abc", "synced_at": 1}}"#,
    )
    .unwrap();

    let gh = SourceEntry {
        name: "gh".to_string(),
        kind: "github".to_string(),
        location: "o/r".to_string(),
        subpath: None,
        branch: "main".to_string(),
        visibility: "org".to_string(),
        team: None,
        tier: Some("corp".to_string()),
        on_change: "commit".to_string(),
    };
    let cfg = cfg_with(vec![gh]);
    let mut opts = SyncOptions::new(repo.path().to_path_buf());
    opts.offline = true;

    let state = load_sources_state(repo.path()).unwrap();
    assert_eq!(
        state.get("gh").and_then(|s| s.last_commit.as_deref()),
        Some("abc")
    );

    let plan = plan_sync(&cfg, &opts).unwrap();
    assert!(plan.skipped_sources.contains(&"gh".to_string()));
    assert!(plan.changes.is_empty());

    let body = render_pr_body(&plan);
    assert!(body.contains("| Kind | Source | Skill | Commit | Hash | Diff |"));

    let plan_with_changes = SyncPlan {
        generated_at: 1,
        changes: vec![SkillChange {
            name: "alpha-skill".to_string(),
            source: "gh".to_string(),
            kind: "added".to_string(),
            old_commit: None,
            new_commit: Some("abcdef1234567".to_string()),
            old_hash: None,
            new_hash: Some("sha256:0123456789abcdef".to_string()),
            files_changed: 1,
            lines_added: 5,
            lines_removed: 0,
            renamed_from: None,
            lint_errors: 0,
            lint_warnings: 0,
            diff_summary: "SKILL.md +5/-0".to_string(),
        }],
        skipped_sources: vec!["other".to_string()],
        conflicts: vec![],
    };
    let body2 = render_pr_body(&plan_with_changes);
    assert!(body2.contains("| Kind | Source | Skill | Commit | Hash | Diff |"));
    assert!(body2.contains("alpha-skill"));
    assert!(body2.contains("added"));
    assert!(body2.contains("SKILL.md +5/-0"));
    assert!(body2.contains("other"));
}

#[test]
fn init_central_repo_scaffold() {
    let tmp = TempDir::new().unwrap();
    let target = tmp.path().join("central");

    let created = init_central_repo(&target, false).unwrap();
    let expected = [
        "sources.yaml",
        "catalog/_index/.gitkeep",
        "overrides.yaml",
        "scenarios.yaml",
        ".github/workflows/sync.yml",
        ".github/workflows/pages.yml",
        ".github/ISSUE_TEMPLATE/skill-gap.yml",
        "README.md",
        ".gitignore",
    ];
    for rel in expected {
        assert!(target.join(rel).is_file(), "missing {rel}");
        assert!(created.iter().any(|c| c == rel), "not reported: {rel}");
    }

    let cfg = load_sources(&target.join("sources.yaml")).unwrap();
    assert!(cfg.sources.is_empty());
    assert!(load_overrides(&target).unwrap().is_empty());

    let issue = fs::read_to_string(target.join(".github/ISSUE_TEMPLATE/skill-gap.yml")).unwrap();
    assert!(issue.contains("[skill-gap] "));
    let scenarios = fs::read_to_string(target.join("scenarios.yaml")).unwrap();
    for name in [
        "Docs & Reports",
        "Slides & Design",
        "Data & Spreadsheets",
        "Code Review & Debug",
        "Planning & MCP",
    ] {
        assert!(scenarios.contains(name), "scenario missing: {name}");
    }
    let readme = fs::read_to_string(target.join("README.md")).unwrap();
    assert!(readme.contains("do not edit catalog/ by hand"));
    let sync_yml = fs::read_to_string(target.join(".github/workflows/sync.yml")).unwrap();
    assert!(sync_yml.contains("schedule"));
    assert!(sync_yml.contains("harbor sync --apply"));
    let pages_yml = fs::read_to_string(target.join(".github/workflows/pages.yml")).unwrap();
    assert!(pages_yml.contains("deploy-pages"));

    assert!(matches!(
        init_central_repo(&target, false),
        Err(CatalogError::Invalid(_))
    ));
    let again = init_central_repo(&target, true).unwrap();
    assert_eq!(again, created);
}

#[test]
fn restricted_source_writes_pointer_only() {
    let repo = TempDir::new().unwrap();
    let src = TempDir::new().unwrap();
    write_body_skill(
        src.path(),
        "secret-skill",
        "secret-skill",
        "Secret skill",
        "SECRET BODY TEXT marker",
    );

    let cfg = cfg_with(vec![restricted_source("secret-team", src.path())]);
    let opts = SyncOptions::new(repo.path().to_path_buf());

    let plan = plan_sync(&cfg, &opts).unwrap();
    assert_eq!(plan.changes.iter().filter(|c| c.kind == "added").count(), 1);
    let stats = apply_sync(&cfg, &plan, &opts).unwrap();
    assert_eq!(stats.added, 1);

    let catalog_skill = repo.path().join("catalog/secret-skill");
    assert!(
        !catalog_skill.exists(),
        "restricted skill must not be copied into catalog/"
    );
    assert!(!catalog_skill.join("SKILL.md").exists());
    assert!(!catalog_skill.join("meta.json").exists());

    let pointer_path = repo.path().join("catalog/_restricted/secret-skill.json");
    assert!(pointer_path.is_file(), "missing restricted pointer file");
    let pointer_text = fs::read_to_string(&pointer_path).unwrap();
    assert!(
        !pointer_text.contains("SECRET BODY TEXT"),
        "pointer must not contain skill body: {pointer_text}"
    );
    let pointer = read_json(&pointer_path);
    assert_eq!(pointer["name"], "secret-skill");
    assert_eq!(pointer["visibility"], "restricted");
    assert_eq!(pointer["pointer"], true);
    assert_eq!(pointer["source"], "secret-team");
    assert_eq!(pointer["source_path"], "secret-skill");
    assert_eq!(pointer["schema"], 1);
    assert!(pointer["content_hash"]
        .as_str()
        .unwrap()
        .starts_with("sha256:"));

    let manifest = load_manifest(repo.path()).unwrap();
    assert_eq!(manifest.entries.len(), 1);
    let entry = &manifest.entries[0];
    assert_eq!(entry.name, "secret-skill");
    assert_eq!(entry.visibility, "restricted");
    assert_eq!(entry.path, "catalog/_restricted/secret-skill.json");
    assert_eq!(
        entry.content_hash,
        pointer["content_hash"].as_str().unwrap()
    );
    assert_eq!(entry.source, "secret-team");
    assert_eq!(entry.source_path.as_deref(), Some("secret-skill"));
}

#[test]
fn restricted_change_and_remove() {
    let repo = TempDir::new().unwrap();
    let src = TempDir::new().unwrap();
    write_body_skill(
        src.path(),
        "secret-skill",
        "secret-skill",
        "Secret skill",
        "SECRET BODY TEXT v1",
    );

    let cfg = cfg_with(vec![restricted_source("secret-team", src.path())]);
    let opts = SyncOptions::new(repo.path().to_path_buf());

    let plan = plan_sync(&cfg, &opts).unwrap();
    apply_sync(&cfg, &plan, &opts).unwrap();
    let pointer_path = repo.path().join("catalog/_restricted/secret-skill.json");
    let hash1 = read_json(&pointer_path)["content_hash"]
        .as_str()
        .unwrap()
        .to_string();

    write_body_skill(
        src.path(),
        "secret-skill",
        "secret-skill",
        "Secret skill",
        "SECRET BODY TEXT v2 changed",
    );
    let plan2 = plan_sync(&cfg, &opts).unwrap();
    assert_eq!(
        plan2
            .changes
            .iter()
            .filter(|c| c.kind == "changed" && c.name == "secret-skill")
            .count(),
        1
    );
    let stats2 = apply_sync(&cfg, &plan2, &opts).unwrap();
    assert_eq!(stats2.changed, 1);
    assert!(!repo.path().join("catalog/secret-skill").exists());
    assert!(pointer_path.is_file());
    let pointer2_text = fs::read_to_string(&pointer_path).unwrap();
    assert!(!pointer2_text.contains("SECRET BODY TEXT"));
    let pointer2 = read_json(&pointer_path);
    let hash2 = pointer2["content_hash"].as_str().unwrap().to_string();
    assert_ne!(hash1, hash2);
    let manifest2 = load_manifest(repo.path()).unwrap();
    assert_eq!(manifest2.entries.len(), 1);
    assert_eq!(manifest2.entries[0].content_hash, hash2);
    assert_eq!(
        manifest2.entries[0].path,
        "catalog/_restricted/secret-skill.json"
    );

    fs::remove_dir_all(src.path().join("secret-skill")).unwrap();
    let plan3 = plan_sync(&cfg, &opts).unwrap();
    assert_eq!(
        plan3
            .changes
            .iter()
            .filter(|c| c.kind == "removed" && c.name == "secret-skill")
            .count(),
        1
    );
    let stats3 = apply_sync(&cfg, &plan3, &opts).unwrap();
    assert_eq!(stats3.removed, 1);
    assert!(!pointer_path.exists(), "pointer should be removed");
    let manifest3 = load_manifest(repo.path()).unwrap();
    assert!(manifest3.entries.iter().all(|e| e.name != "secret-skill"));
    let deprecated = load_deprecated(repo.path()).unwrap();
    assert!(deprecated
        .deprecated
        .iter()
        .any(|d| d.name == "secret-skill"));
}

#[test]
fn mixed_sources_visibility() {
    let repo = TempDir::new().unwrap();
    let open_src = TempDir::new().unwrap();
    let secret_src = TempDir::new().unwrap();
    write_body_skill(
        open_src.path(),
        "shared-name",
        "shared-name",
        "Open skill",
        "Open body text",
    );
    write_body_skill(
        secret_src.path(),
        "secret-skill",
        "secret-skill",
        "Secret skill",
        "SECRET BODY TEXT",
    );

    let cfg = cfg_with(vec![
        dir_source("open", open_src.path()),
        restricted_source("secret-team", secret_src.path()),
    ]);
    let opts = SyncOptions::new(repo.path().to_path_buf());
    let plan = plan_sync(&cfg, &opts).unwrap();
    let stats = apply_sync(&cfg, &plan, &opts).unwrap();
    assert_eq!(stats.added, 2);
    assert_eq!(stats.manifest_entries, 2);

    let open_md = fs::read_to_string(repo.path().join("catalog/shared-name/SKILL.md")).unwrap();
    assert!(open_md.contains("Open body text"));
    assert!(repo.path().join("catalog/shared-name/meta.json").is_file());

    assert!(!repo.path().join("catalog/secret-skill").exists());
    let pointer_path = repo.path().join("catalog/_restricted/secret-skill.json");
    assert!(pointer_path.is_file());

    let manifest = load_manifest(repo.path()).unwrap();
    let shared = manifest
        .entries
        .iter()
        .find(|e| e.name == "shared-name")
        .unwrap();
    assert_eq!(shared.path, "catalog/shared-name");
    assert_ne!(shared.visibility, "restricted");
    let secret = manifest
        .entries
        .iter()
        .find(|e| e.name == "secret-skill")
        .unwrap();
    assert_eq!(secret.path, "catalog/_restricted/secret-skill.json");
    assert_eq!(secret.visibility, "restricted");
}

#[test]
fn nonrestricted_then_restricted_cleans_directory() {
    let repo = TempDir::new().unwrap();
    let src = TempDir::new().unwrap();
    write_body_skill(
        src.path(),
        "flipper",
        "flipper",
        "Flipper skill",
        "SECRET BODY TEXT v1",
    );

    let mut entry = dir_source("team-a", src.path());
    let cfg_org = cfg_with(vec![entry.clone()]);
    let cfg_restricted = cfg_with(vec![{
        entry.visibility = "restricted".to_string();
        entry.clone()
    }]);
    let cfg_org_again = cfg_with(vec![{
        entry.visibility = "org".to_string();
        entry.clone()
    }]);
    let opts = SyncOptions::new(repo.path().to_path_buf());

    let plan = plan_sync(&cfg_org, &opts).unwrap();
    apply_sync(&cfg_org, &plan, &opts).unwrap();
    assert!(repo.path().join("catalog/flipper/SKILL.md").is_file());
    assert!(!repo
        .path()
        .join("catalog/_restricted/flipper.json")
        .exists());

    // Flip source visibility to restricted with changed content.
    write_body_skill(
        src.path(),
        "flipper",
        "flipper",
        "Flipper skill",
        "SECRET BODY TEXT v2",
    );
    let plan2 = plan_sync(&cfg_restricted, &opts).unwrap();
    assert!(plan2
        .changes
        .iter()
        .any(|c| c.name == "flipper" && c.kind == "changed"));
    apply_sync(&cfg_restricted, &plan2, &opts).unwrap();
    assert!(
        !repo.path().join("catalog/flipper").exists(),
        "old catalog dir must be removed when skill becomes restricted"
    );
    let pointer_path = repo.path().join("catalog/_restricted/flipper.json");
    assert!(pointer_path.is_file());
    assert!(!fs::read_to_string(&pointer_path)
        .unwrap()
        .contains("SECRET BODY TEXT"));
    let manifest = load_manifest(repo.path()).unwrap();
    assert_eq!(manifest.entries.len(), 1);
    assert_eq!(manifest.entries[0].path, "catalog/_restricted/flipper.json");
    assert_eq!(manifest.entries[0].visibility, "restricted");

    // Flip back to org with changed content.
    write_body_skill(
        src.path(),
        "flipper",
        "flipper",
        "Flipper skill",
        "Open body text v3",
    );
    let plan3 = plan_sync(&cfg_org_again, &opts).unwrap();
    assert!(plan3
        .changes
        .iter()
        .any(|c| c.name == "flipper" && c.kind == "changed"));
    apply_sync(&cfg_org_again, &plan3, &opts).unwrap();
    assert!(repo.path().join("catalog/flipper/SKILL.md").is_file());
    assert!(!pointer_path.exists());
    let manifest3 = load_manifest(repo.path()).unwrap();
    assert_eq!(manifest3.entries.len(), 1);
    assert_eq!(manifest3.entries[0].path, "catalog/flipper");
    assert_eq!(manifest3.entries[0].visibility, "org");
}

#[test]
fn restricted_conflict_winner_and_variant() {
    let repo = TempDir::new().unwrap();
    let open_src = TempDir::new().unwrap();
    let secret_src = TempDir::new().unwrap();
    write_body_skill(
        open_src.path(),
        "shared",
        "shared",
        "Shared from open",
        "Open variant body",
    );
    write_body_skill(
        secret_src.path(),
        "shared",
        "shared",
        "Shared from secret",
        "SECRET CONFLICT BODY",
    );
    fs::write(
        repo.path().join("overrides.yaml"),
        "recommend:\n  shared: secret-team\n",
    )
    .unwrap();

    let cfg = cfg_with(vec![
        dir_source("open", open_src.path()),
        restricted_source("secret-team", secret_src.path()),
    ]);
    let opts = SyncOptions::new(repo.path().to_path_buf());
    let plan = plan_sync(&cfg, &opts).unwrap();
    assert_eq!(plan.conflicts.len(), 1);
    assert_eq!(
        plan.conflicts[0].recommended.as_deref(),
        Some("secret-team")
    );

    let stats = apply_sync(&cfg, &plan, &opts).unwrap();
    assert_eq!(stats.conflicts, 1);
    assert!(
        !repo.path().join("catalog/shared").exists(),
        "restricted winner must not be copied into catalog/"
    );
    let pointer_path = repo.path().join("catalog/_restricted/shared.json");
    assert!(pointer_path.is_file());
    assert!(!fs::read_to_string(&pointer_path)
        .unwrap()
        .contains("SECRET CONFLICT BODY"));
    let variant_dir = repo.path().join("catalog/_variants/open--shared");
    assert!(variant_dir.join("SKILL.md").is_file());
    assert!(fs::read_to_string(variant_dir.join("SKILL.md"))
        .unwrap()
        .contains("Open variant body"));

    let conflicts = load_conflicts(repo.path()).unwrap();
    let variant_paths = conflicts.conflicts[0].variant_paths.as_ref().unwrap();
    assert_eq!(
        variant_paths,
        &vec!["catalog/_variants/open--shared".to_string()]
    );
    let manifest = load_manifest(repo.path()).unwrap();
    assert_eq!(manifest.entries.len(), 2);
    let winner = manifest
        .entries
        .iter()
        .find(|e| e.name == "shared")
        .unwrap();
    assert_eq!(winner.source, "secret-team");
    assert_eq!(winner.path, "catalog/_restricted/shared.json");
    assert_eq!(winner.visibility, "restricted");
    assert_eq!(winner.tier.as_deref(), Some("team"));
    let open_variant = manifest
        .entries
        .iter()
        .find(|e| e.name == "shared--open")
        .unwrap();
    assert_eq!(open_variant.source, "open");
    assert_eq!(open_variant.path, "catalog/_variants/open--shared");
    assert_eq!(open_variant.visibility, "org");
    assert_eq!(open_variant.tier.as_deref(), Some("team"));

    let plan2 = plan_sync(&cfg, &opts).unwrap();
    assert!(
        plan2.changes.iter().all(|c| c.kind == "unchanged"),
        "expected idempotent plan after restricted conflict sync, got: {:?}",
        plan2.changes
    );
}

#[test]
fn restricted_variant_is_pointer_only() {
    let repo = TempDir::new().unwrap();
    let open_src = TempDir::new().unwrap();
    let secret_src = TempDir::new().unwrap();
    write_body_skill(
        open_src.path(),
        "shared",
        "shared",
        "Shared from open",
        "Open body text",
    );
    write_body_skill(
        secret_src.path(),
        "shared",
        "shared",
        "Shared from secret",
        "SECRET VARIANT BODY",
    );

    let cfg = cfg_with(vec![
        dir_source("open", open_src.path()),
        restricted_source("secret-team", secret_src.path()),
    ]);
    let opts = SyncOptions::new(repo.path().to_path_buf());
    let plan = plan_sync(&cfg, &opts).unwrap();
    assert_eq!(plan.conflicts.len(), 1);
    assert_eq!(plan.conflicts[0].recommended.as_deref(), Some("open"));
    apply_sync(&cfg, &plan, &opts).unwrap();

    assert!(repo.path().join("catalog/shared/SKILL.md").is_file());
    let variant_dir = repo.path().join("catalog/_variants/secret-team--shared");
    assert!(
        !variant_dir.exists(),
        "restricted variant must not be copied"
    );
    let variant_ptr = repo
        .path()
        .join("catalog/_variants/secret-team--shared.json");
    assert!(variant_ptr.is_file());
    assert!(!fs::read_to_string(&variant_ptr)
        .unwrap()
        .contains("SECRET VARIANT BODY"));
    let ptr = read_json(&variant_ptr);
    assert_eq!(ptr["visibility"], "restricted");
    assert_eq!(ptr["name"], "shared");
    assert_eq!(ptr["source"], "secret-team");

    let conflicts = load_conflicts(repo.path()).unwrap();
    let variant_paths = conflicts.conflicts[0].variant_paths.as_ref().unwrap();
    assert_eq!(
        variant_paths,
        &vec!["catalog/_variants/secret-team--shared.json".to_string()]
    );

    let manifest = load_manifest(repo.path()).unwrap();
    assert_eq!(manifest.entries.len(), 2);
    let open_entry = manifest
        .entries
        .iter()
        .find(|e| e.name == "shared")
        .unwrap();
    assert_eq!(open_entry.source, "open");
    assert_eq!(open_entry.path, "catalog/shared");
    assert_eq!(open_entry.visibility, "org");
    let secret_variant = manifest
        .entries
        .iter()
        .find(|e| e.name == "shared--secret-team")
        .unwrap();
    assert_eq!(secret_variant.source, "secret-team");
    assert_eq!(
        secret_variant.path,
        "catalog/_variants/secret-team--shared.json"
    );
    assert_eq!(secret_variant.visibility, "restricted");

    let plan2 = plan_sync(&cfg, &opts).unwrap();
    assert!(
        plan2.changes.iter().all(|c| c.kind == "unchanged"),
        "expected idempotent plan after restricted variant sync, got: {:?}",
        plan2.changes
    );
}

#[test]
fn overrides_change_recommended_source() {
    let repo = TempDir::new().unwrap();
    let src_a = TempDir::new().unwrap();
    let src_b = TempDir::new().unwrap();
    write_skill(src_a.path(), "shared", "shared", "Shared from first");
    write_skill(src_b.path(), "shared", "shared", "Shared from second");
    fs::write(
        repo.path().join("overrides.yaml"),
        "recommend:\n  shared: second\n",
    )
    .unwrap();

    let overrides = load_overrides(repo.path()).unwrap();
    assert_eq!(overrides.get("shared").map(String::as_str), Some("second"));

    let cfg = cfg_with(vec![
        dir_source("first", src_a.path()),
        dir_source("second", src_b.path()),
    ]);
    let opts = SyncOptions::new(repo.path().to_path_buf());
    let plan = plan_sync(&cfg, &opts).unwrap();
    assert_eq!(plan.conflicts.len(), 1);
    assert_eq!(plan.conflicts[0].recommended.as_deref(), Some("second"));

    apply_sync(&cfg, &plan, &opts).unwrap();
    let catalog_md = fs::read_to_string(repo.path().join("catalog/shared/SKILL.md")).unwrap();
    assert!(catalog_md.contains("from second"));
    assert!(repo
        .path()
        .join("catalog/_variants/first--shared/SKILL.md")
        .is_file());
}

#[test]
fn multitier_same_name_skills_coexist_in_manifest_and_static_index() {
    let repo = TempDir::new().unwrap();
    let corp_src = TempDir::new().unwrap();
    let team_src = TempDir::new().unwrap();
    let secret_dept_src = TempDir::new().unwrap();

    write_body_skill(
        corp_src.path(),
        "weekly-report",
        "weekly-report",
        "Company-wide weekly report template",
        "CORP BODY MARKER",
    );
    write_body_skill(
        team_src.path(),
        "weekly-report",
        "weekly-report",
        "Team alpha weekly report workflow",
        "TEAM ALPHA BODY MARKER",
    );
    write_body_skill(
        secret_dept_src.path(),
        "weekly-report",
        "weekly-report",
        "Confidential dept weekly report",
        "TOP SECRET BODY MARKER",
    );

    let cfg = cfg_with(vec![
        SourceEntry {
            tier: Some("corp".to_string()),
            ..dir_source("corp-base", corp_src.path())
        },
        SourceEntry {
            tier: Some("team".to_string()),
            ..dir_source("team-alpha", team_src.path())
        },
        SourceEntry {
            tier: Some("dept".to_string()),
            ..restricted_source("secret-dept", secret_dept_src.path())
        },
    ]);
    let opts = SyncOptions::new(repo.path().to_path_buf());

    let plan = plan_sync(&cfg, &opts).unwrap();
    assert_eq!(plan.conflicts.len(), 1);
    assert_eq!(plan.conflicts[0].name, "weekly-report");
    assert_eq!(plan.conflicts[0].recommended.as_deref(), Some("corp-base"));
    apply_sync(&cfg, &plan, &opts).unwrap();

    let manifest = load_manifest(repo.path()).unwrap();
    assert_eq!(manifest.entries.len(), 3);

    let corp = manifest
        .entries
        .iter()
        .find(|e| e.name == "weekly-report")
        .unwrap();
    assert_eq!(corp.source, "corp-base");
    assert_eq!(corp.tier.as_deref(), Some("corp"));
    assert_eq!(corp.path, "catalog/weekly-report");
    assert_eq!(corp.visibility, "org");
    assert!(!corp.revoked);

    let team = manifest
        .entries
        .iter()
        .find(|e| e.name == "weekly-report--team-alpha")
        .unwrap();
    assert_eq!(team.source, "team-alpha");
    assert_eq!(team.tier.as_deref(), Some("team"));
    assert_eq!(team.path, "catalog/_variants/team-alpha--weekly-report");
    assert_eq!(team.visibility, "org");
    assert!(!team.revoked);
    let team_md = fs::read_to_string(repo.path().join(&team.path).join("SKILL.md")).unwrap();
    assert!(team_md.contains("TEAM ALPHA BODY MARKER"));

    let secret = manifest
        .entries
        .iter()
        .find(|e| e.name == "weekly-report--secret-dept")
        .unwrap();
    assert_eq!(secret.source, "secret-dept");
    assert_eq!(secret.tier.as_deref(), Some("dept"));
    assert_eq!(
        secret.path,
        "catalog/_variants/secret-dept--weekly-report.json"
    );
    assert_eq!(secret.visibility, "restricted");
    assert!(!repo
        .path()
        .join("catalog/_variants/secret-dept--weekly-report")
        .exists());
    let ptr_text = fs::read_to_string(repo.path().join(&secret.path)).unwrap();
    assert!(!ptr_text.contains("TOP SECRET BODY MARKER"));

    // Second plan_sync must be completely idempotent.
    let plan2 = plan_sync(&cfg, &opts).unwrap();
    assert!(
        plan2.changes.iter().all(|c| c.kind == "unchanged"),
        "expected idempotent plan, got: {:?}",
        plan2.changes
    );

    // Source-scoped revocation targets only team-alpha variant.
    save_revoked(
        repo.path(),
        &RevokedFile {
            revoked: vec![RevokedEntry {
                name: "weekly-report".to_string(),
                reason: Some("team bug".to_string()),
                revoked_at: 1,
                source: Some("team-alpha".to_string()),
            }],
        },
    )
    .unwrap();
    apply_sync(&cfg, &plan2, &opts).unwrap();
    let m1 = load_manifest(repo.path()).unwrap();
    assert!(
        !m1.entries
            .iter()
            .find(|e| e.name == "weekly-report")
            .unwrap()
            .revoked
    );
    let team_rev1 = m1
        .entries
        .iter()
        .find(|e| e.name == "weekly-report--team-alpha")
        .unwrap();
    assert!(team_rev1.revoked);
    assert_eq!(team_rev1.revoked_reason.as_deref(), Some("team bug"));

    // Variant-name revocation targets only weekly-report--team-alpha.
    save_revoked(
        repo.path(),
        &RevokedFile {
            revoked: vec![RevokedEntry {
                name: "weekly-report--team-alpha".to_string(),
                reason: Some("variant revoked".to_string()),
                revoked_at: 2,
                source: None,
            }],
        },
    )
    .unwrap();
    apply_sync(&cfg, &plan2, &opts).unwrap();
    let m2 = load_manifest(repo.path()).unwrap();
    assert!(
        !m2.entries
            .iter()
            .find(|e| e.name == "weekly-report")
            .unwrap()
            .revoked
    );
    let team_rev2 = m2
        .entries
        .iter()
        .find(|e| e.name == "weekly-report--team-alpha")
        .unwrap();
    assert!(team_rev2.revoked);
    assert_eq!(team_rev2.revoked_reason.as_deref(), Some("variant revoked"));

    // Unscoped revocation on original skill name revokes primary and all variants.
    save_revoked(
        repo.path(),
        &RevokedFile {
            revoked: vec![RevokedEntry {
                name: "weekly-report".to_string(),
                reason: Some("global recall".to_string()),
                revoked_at: 3,
                source: None,
            }],
        },
    )
    .unwrap();
    apply_sync(&cfg, &plan2, &opts).unwrap();
    let m3 = load_manifest(repo.path()).unwrap();
    assert_eq!(m3.entries.len(), 3);
    for entry in &m3.entries {
        assert!(entry.revoked, "expected {} to be revoked", entry.name);
        assert_eq!(entry.revoked_reason.as_deref(), Some("global recall"));
    }
}

#[test]
fn catalog_hash_populated_for_materialized_entries_none_for_restricted_and_idempotent() {
    let repo = TempDir::new().unwrap();
    let corp_src = TempDir::new().unwrap();
    let team_src = TempDir::new().unwrap();
    let secret_src = TempDir::new().unwrap();

    write_body_skill(
        corp_src.path(),
        "shared",
        "shared",
        "Shared corp skill",
        "CORP SHARED BODY",
    );
    write_body_skill(
        team_src.path(),
        "shared",
        "shared",
        "Shared team skill",
        "TEAM SHARED BODY",
    );
    write_body_skill(
        secret_src.path(),
        "shared",
        "shared",
        "Shared secret skill",
        "SECRET SHARED BODY",
    );
    write_body_skill(
        secret_src.path(),
        "vault-only",
        "vault-only",
        "Restricted primary skill",
        "VAULT SECRET BODY",
    );

    let cfg = cfg_with(vec![
        SourceEntry {
            tier: Some("corp".to_string()),
            ..dir_source("corp-base", corp_src.path())
        },
        SourceEntry {
            tier: Some("team".to_string()),
            ..dir_source("team-beta", team_src.path())
        },
        SourceEntry {
            tier: Some("dept".to_string()),
            ..restricted_source("secret-dept", secret_src.path())
        },
    ]);
    let opts = SyncOptions::new(repo.path().to_path_buf());

    let plan = plan_sync(&cfg, &opts).unwrap();
    apply_sync(&cfg, &plan, &opts).unwrap();

    let manifest = load_manifest(repo.path()).unwrap();

    let primary = manifest
        .entries
        .iter()
        .find(|e| e.name == "shared")
        .unwrap();
    let expected_primary_dir_hash =
        skillharbor_core::hash::hash_directory(&repo.path().join("catalog/shared")).unwrap();
    assert_eq!(
        primary.catalog_hash.as_deref(),
        Some(expected_primary_dir_hash.as_str())
    );
    assert_eq!(
        primary.expected_installed_hash(),
        expected_primary_dir_hash.as_str()
    );
    assert_ne!(
        primary.content_hash, expected_primary_dir_hash,
        "content_hash preserves upstream source hash while catalog_hash hashes materialized dir"
    );

    let open_variant = manifest
        .entries
        .iter()
        .find(|e| e.name == "shared--team-beta")
        .unwrap();
    let expected_variant_dir_hash = skillharbor_core::hash::hash_directory(
        &repo.path().join("catalog/_variants/team-beta--shared"),
    )
    .unwrap();
    assert_eq!(
        open_variant.catalog_hash.as_deref(),
        Some(expected_variant_dir_hash.as_str())
    );
    assert_eq!(
        open_variant.expected_installed_hash(),
        expected_variant_dir_hash.as_str()
    );

    let restricted_variant = manifest
        .entries
        .iter()
        .find(|e| e.name == "shared--secret-dept")
        .unwrap();
    assert_eq!(restricted_variant.catalog_hash, None);
    assert_eq!(
        restricted_variant.expected_installed_hash(),
        restricted_variant.content_hash.as_str()
    );

    let restricted_primary = manifest
        .entries
        .iter()
        .find(|e| e.name == "vault-only")
        .unwrap();
    assert_eq!(restricted_primary.catalog_hash, None);
    assert_eq!(
        restricted_primary.expected_installed_hash(),
        restricted_primary.content_hash.as_str()
    );

    // Repeat sync must remain completely idempotent (0 changes).
    let plan2 = plan_sync(&cfg, &opts).unwrap();
    assert!(
        plan2.changes.iter().all(|c| c.kind == "unchanged"),
        "expected idempotent plan, got: {:?}",
        plan2.changes
    );
    let stats2 = apply_sync(&cfg, &plan2, &opts).unwrap();
    assert_eq!(
        stats2.added + stats2.changed + stats2.renamed + stats2.removed,
        0
    );
}

#[test]
fn build_git_command_sets_non_interactive_ca_and_bearer_auth() {
    let ca = Path::new("/etc/ssl/certs/corp-root.pem");
    let cmd = build_git_command(Some("ghp_test_token_123"), Some(ca));

    let envs: Vec<(String, Option<String>)> = cmd
        .get_envs()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.map(|val| val.to_string_lossy().into_owned()),
            )
        })
        .collect();
    assert!(
        envs.iter()
            .any(|(k, v)| k == "GIT_TERMINAL_PROMPT" && v.as_deref() == Some("0")),
        "missing GIT_TERMINAL_PROMPT=0 in {envs:?}"
    );
    assert!(
        envs.iter()
            .any(|(k, v)| k == "GCM_INTERACTIVE" && v.as_deref() == Some("never")),
        "missing GCM_INTERACTIVE=never in {envs:?}"
    );

    let args: Vec<String> = cmd
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        args,
        vec![
            "-c".to_string(),
            format!("http.sslCAInfo={}", ca.display()),
            "-c".to_string(),
            "http.extraHeader=Authorization: Bearer ghp_test_token_123".to_string(),
        ]
    );

    let minimal = build_git_command(Some("   "), None);
    let minimal_args: Vec<String> = minimal
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert!(
        minimal_args.is_empty(),
        "empty token and no CA should emit no -c flags, got: {minimal_args:?}"
    );
    let minimal_envs: Vec<(String, Option<String>)> = minimal
        .get_envs()
        .map(|(k, v)| {
            (
                k.to_string_lossy().into_owned(),
                v.map(|val| val.to_string_lossy().into_owned()),
            )
        })
        .collect();
    assert!(minimal_envs
        .iter()
        .any(|(k, v)| k == "GIT_TERMINAL_PROMPT" && v.as_deref() == Some("0")));
    assert!(minimal_envs
        .iter()
        .any(|(k, v)| k == "GCM_INTERACTIVE" && v.as_deref() == Some("never")));
}
