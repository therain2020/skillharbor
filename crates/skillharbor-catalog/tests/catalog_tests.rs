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
        on_change: "commit".to_string(),
    }
}

fn cfg_with(sources: Vec<SourceEntry>) -> SourceConfig {
    SourceConfig { sources }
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
    assert_eq!(manifest.entries.len(), 3);
    let shared = manifest
        .entries
        .iter()
        .find(|e| e.name == "shared")
        .unwrap();
    assert_eq!(shared.source, "first");
    assert!(repo.path().join("catalog/only-a/meta.json").is_file());
    assert!(repo.path().join("catalog/only-b/meta.json").is_file());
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
    for name in ["写周报", "做PPT", "查数据", "代码评审", "会议纪要"] {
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
